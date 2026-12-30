//! Registry references for `hide update` and `hide ext add`: an image in an
//! OCI registry — `ghcr.io/youhide/hideos:workstation-stable` — fetched into
//! an OCI layout under `/var/cache/hide`, from where it is pulled as any
//! local image is. See ARCHITECTURE.md, "Updates".
//!
//! Nothing here decides whether the image is trusted: the client checks
//! every blob against the digest the manifest names, and the update then
//! checks the image it built against the digest in the signed UKI, as for
//! an image from a file. A reference starting with `http://` is fetched
//! without TLS: for a registry on the test machine's host, written out in
//! the reference so that it cannot happen by default.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use futures_util::StreamExt;
use oci_client::client::{BlobResponse, ClientConfig, ClientProtocol, SizedStream};
use oci_client::errors::{DigestError, OciDistributionError};
use oci_client::manifest::{OCI_IMAGE_MEDIA_TYPE, OciDescriptor, OciImageManifest};
use oci_client::secrets::RegistryAuth;
use oci_client::{Client, Reference};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

const CACHE: &str = "/var/cache/hide/oci";
/// The tag the fetched image has in the cache's layout.
const TAG: &str = "fetched";
/// How long a connection may deliver nothing. It limits silence, never the
/// whole transfer: a slow line may take hours.
const SILENCE: Duration = Duration::from_secs(60);
/// How often an interrupted blob is tried again.
const RETRIES: u32 = 3;

/// Whether `image` names a registry rather than a local OCI image.
pub fn is_registry(image: &str) -> bool {
    !(image.starts_with("oci-archive:") || image.starts_with("oci:"))
}

/// The repository `image` names, without its tag or digest: where an
/// image's extensions are published beside it.
pub fn repository(image: &str) -> String {
    let image = image.split_once('@').map_or(image, |(name, _)| name);
    match image.rsplit_once(':') {
        Some((name, tag)) if !tag.contains('/') => name.to_owned(),
        _ => image.to_owned(),
    }
}

/// The manifest's word for the system the image holds, which hideforge
/// writes there. Good enough to not fetch an image, never to trust one.
const SYSTEM: &str = "os.hide.image.system";

/// Fetches `image` into the cache and returns the `oci:` reference that
/// pulls it from there. `wanted` is asked first, with the digest of the
/// system in it where the manifest gives one, and its error ends the fetch.
pub fn fetch(image: &str, wanted: impl Fn(&str) -> Result<()>) -> Result<String> {
    let (plain, name) = match image.strip_prefix("http://") {
        Some(rest) => (true, rest),
        None => (false, image),
    };
    let reference: Reference = name
        .parse()
        .with_context(|| format!("`{image}` is not an image reference"))?;
    let cache = PathBuf::from(CACHE);
    // What an earlier run left is not resumed: it is fetched again, whole.
    let _ = std::fs::remove_dir_all(&cache);
    std::fs::create_dir_all(cache.join("blobs/sha256"))?;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(fetch_into(&reference, plain, &cache, wanted))?;
    say(&format!("fetched {image}"));
    Ok(format!("oci:{CACHE}:{TAG}"))
}

async fn fetch_into(
    reference: &Reference,
    plain: bool,
    cache: &Path,
    wanted: impl Fn(&str) -> Result<()>,
) -> Result<()> {
    let client = client(reference, plain, SILENCE);
    // Public images: anonymous, with the token the registry hands out.
    let auth = RegistryAuth::Anonymous;
    let (raw, digest) = client
        .pull_manifest_raw(reference, &auth, &[OCI_IMAGE_MEDIA_TYPE])
        .await
        .with_context(|| format!("fetching the manifest of {reference}"))?;
    let manifest: OciImageManifest =
        serde_json::from_slice(&raw).context("the manifest is not an OCI image manifest")?;
    if let Some(system) = manifest.annotations.as_ref().and_then(|a| a.get(SYSTEM)) {
        wanted(system.trim_start_matches("sha256:"))?;
    }
    write_blob(cache, &digest, &raw).await?;

    let mut descriptors = vec![manifest.config.clone()];
    descriptors.extend(manifest.layers.iter().cloned());
    for descriptor in &descriptors {
        let path = blob_path(cache, &descriptor.digest)?;
        say(&format!(
            "fetching {} ({} MiB)",
            descriptor.digest,
            descriptor.size / (1 << 20)
        ));
        fetch_blob(&client, reference, descriptor, &path, SILENCE).await?;
        // The configuration comes first, a few kilobytes: whose processor
        // the image is for, before the gigabytes.
        if descriptor.digest == manifest.config.digest {
            let config = tokio::fs::read_to_string(&path).await.unwrap_or_default();
            hide::architecture::check_config(&config, hide::architecture::THIS)?;
        }
    }

    let index = serde_json::json!({
        "schemaVersion": 2,
        "manifests": [{
            "mediaType": OCI_IMAGE_MEDIA_TYPE,
            "digest": digest,
            "size": raw.len(),
            "annotations": { "org.opencontainers.image.ref.name": TAG },
        }],
    });
    tokio::fs::write(cache.join("index.json"), serde_json::to_vec(&index)?).await?;
    tokio::fs::write(
        cache.join("oci-layout"),
        br#"{"imageLayoutVersion":"1.0.0"}"#,
    )
    .await?;
    Ok(())
}

/// A client whose every wait, for a connection, an answer or the next bytes
/// of one, ends after `silence`: manifests, tokens and blobs alike.
fn client(reference: &Reference, plain: bool, silence: Duration) -> Client {
    // rustls's cryptography: ring, chosen once for the process.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let protocol = if plain {
        ClientProtocol::HttpsExcept(vec![reference.registry().to_owned()])
    } else {
        ClientProtocol::Https
    };
    Client::new(ClientConfig {
        protocol,
        connect_timeout: Some(silence),
        // reqwest starts this one anew with every read.
        read_timeout: Some(silence),
        ..Default::default()
    })
}

/// A blob as far as it has arrived: the file, and the hash of what is in it.
struct Blob {
    file: tokio::fs::File,
    hasher: Sha256,
    length: u64,
}

impl Blob {
    async fn start_over(&mut self) -> std::io::Result<()> {
        self.file.set_len(0).await?;
        self.file.rewind().await?;
        self.hasher = Sha256::new();
        self.length = 0;
        Ok(())
    }
}

/// Why a try at a blob ended.
enum Broken {
    /// The connection fell silent or broke.
    Transport(anyhow::Error),
    /// The registry said no.
    Refused(anyhow::Error),
    /// Wrong content, or the disk: another try would not help.
    Fatal(anyhow::Error),
}

impl From<std::io::Error> for Broken {
    fn from(error: std::io::Error) -> Self {
        Broken::Fatal(error.into())
    }
}

impl From<OciDistributionError> for Broken {
    fn from(error: OciDistributionError) -> Self {
        match error {
            OciDistributionError::RequestError(e) => Broken::Transport(e.into()),
            other => Broken::Refused(other.into()),
        }
    }
}

/// Fetches one blob into `path`, which is left there only if all of it has
/// the descriptor's digest. An interrupted try is followed by another, from
/// the byte reached where the registry serves ranges.
async fn fetch_blob(
    client: &Client,
    reference: &Reference,
    descriptor: &OciDescriptor,
    path: &Path,
    silence: Duration,
) -> Result<()> {
    let mut blob = Blob {
        file: tokio::fs::File::create(path)
            .await
            .with_context(|| format!("creating {}", path.display()))?,
        hasher: Sha256::new(),
        length: 0,
    };
    let mut tries = 0;
    let error = loop {
        let error = match receive(client, reference, descriptor, &mut blob).await {
            Ok(()) => return Ok(()),
            Err(Broken::Fatal(error)) => break error,
            // A first "no" is an answer. After an interruption it may be the
            // network still: a token that could not be had shows as one.
            Err(Broken::Refused(error)) if tries == 0 => break error,
            Err(Broken::Transport(error) | Broken::Refused(error)) => error,
        };
        if tries == RETRIES {
            break error.context(format!("gave up after {} tries", tries + 1));
        }
        tries += 1;
        say(&format!(
            "{} stopped at {} of {} MiB ({}); trying again ({tries} of {RETRIES})",
            descriptor.digest,
            blob.length / (1 << 20),
            descriptor.size / (1 << 20),
            error.root_cause()
        ));
        // A network that is away refuses at once: give it a moment.
        tokio::time::sleep(silence / 12).await;
    };
    let _ = tokio::fs::remove_file(path).await;
    Err(error.context(format!("fetching {}", descriptor.digest)))
}

/// One try: what is still missing of the blob, or all of it.
async fn receive(
    client: &Client,
    reference: &Reference,
    descriptor: &OciDescriptor,
    blob: &mut Blob,
) -> Result<(), Broken> {
    let size = u64::try_from(descriptor.size).unwrap_or_default();
    let resumed: Option<SizedStream> = if blob.length > 0 && blob.length < size {
        match client
            .pull_blob_stream_partial(reference, descriptor, blob.length, None)
            .await?
        {
            // A rest with a digest header of its own is not taken: the
            // client checks that header only on a whole answer.
            BlobResponse::Partial(rest) if rest.digest_header_value.is_none() => Some(rest),
            BlobResponse::Partial(_) => None,
            // No ranges here: the whole blob again.
            BlobResponse::Full(whole) => {
                blob.start_over().await?;
                Some(whole)
            }
        }
    } else {
        None
    };
    let mut stream = match resumed {
        Some(stream) => stream,
        None => {
            blob.start_over().await?;
            client.pull_blob_stream(reference, descriptor).await?
        }
    };
    while let Some(bytes) = stream.next().await {
        let bytes = bytes.map_err(|e| {
            let wrong = e.get_ref().is_some_and(|inner| inner.is::<DigestError>());
            if wrong {
                Broken::Fatal(e.into())
            } else {
                Broken::Transport(e.into())
            }
        })?;
        blob.file.write_all(&bytes).await?;
        blob.hasher.update(&bytes);
        blob.length += bytes.len() as u64;
    }
    blob.file.flush().await?;
    // The client checks a whole answer only: this is over every byte kept.
    let actual = sha256(blob.hasher.clone());
    if actual != descriptor.digest {
        return Err(Broken::Fatal(anyhow!(
            "what arrived is {actual}, not {}",
            descriptor.digest
        )));
    }
    Ok(())
}

fn sha256(hasher: Sha256) -> String {
    let hex: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256:{hex}")
}

fn blob_path(cache: &Path, digest: &str) -> Result<PathBuf> {
    let Some(hex) = digest.strip_prefix("sha256:") else {
        bail!("{digest} is not a sha256 digest");
    };
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("{digest} is not a sha256 digest");
    }
    Ok(cache.join("blobs/sha256").join(hex))
}

async fn write_blob(cache: &Path, digest: &str, data: &[u8]) -> Result<()> {
    if sha256(Sha256::new_with_prefix(data)) != digest {
        bail!("the manifest does not match its digest {digest}");
    }
    tokio::fs::write(blob_path(cache, digest)?, data).await?;
    Ok(())
}

/// Removes what a fetch left, once the image is in the store.
pub fn clean() {
    let _ = std::fs::remove_dir_all(CACHE);
}

fn say(line: &str) {
    eprintln!("hide update: {line}");
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    #[test]
    fn the_repository_is_the_image_without_its_tag() {
        assert_eq!(
            repository("ghcr.io/youhide/hideos:workstation-edge"),
            "ghcr.io/youhide/hideos"
        );
        assert_eq!(
            repository("http://localhost:5000/hideos:minimal-edge"),
            "http://localhost:5000/hideos"
        );
        assert_eq!(repository("localhost:5000/hideos"), "localhost:5000/hideos");
        assert_eq!(repository("ghcr.io/x/y@sha256:ab"), "ghcr.io/x/y");
    }

    const BODY: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    const QUIET: Duration = Duration::from_millis(100);

    /// What the test registry does with one request.
    #[derive(Clone, Copy)]
    enum Answer {
        /// This much of what was asked for, then silence.
        Stall(usize),
        /// All that was asked for.
        Good,
        /// All of the blob, whatever was asked for.
        Whole,
    }

    /// What each request's Range header said, and the connections, which
    /// stay open for as long as this is held: silence, not an end.
    type Served = (Vec<Option<String>>, Vec<std::net::TcpStream>);

    /// Serves `body`, one answer per connection.
    fn registry(body: &'static [u8], answers: Vec<Answer>) -> (String, thread::JoinHandle<Served>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let served = thread::spawn(move || {
            let mut ranges = Vec::new();
            let mut open = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut range = None;
                for line in BufReader::new(&stream).lines() {
                    let line = line.unwrap().to_ascii_lowercase();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("range: ") {
                        range = Some(value.to_owned());
                    }
                }
                let from = match (&range, answer) {
                    (_, Answer::Whole) | (None, _) => 0,
                    (Some(range), _) => range
                        .trim_start_matches("bytes=")
                        .trim_end_matches('-')
                        .parse()
                        .unwrap(),
                };
                let status = if from > 0 {
                    "206 Partial Content"
                } else {
                    "200 OK"
                };
                let rest = &body[from..];
                let sent = match answer {
                    Answer::Stall(n) => &rest[..n],
                    _ => rest,
                };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    rest.len()
                )
                .unwrap();
                stream.write_all(sent).unwrap();
                ranges.push(range);
                open.push(stream);
            }
            (ranges, open)
        });
        (address, served)
    }

    /// Fetches the blob `expected` from a registry giving `answers`; the
    /// file's content if it was kept, and the ranges asked for.
    fn get(expected: &[u8], answers: Vec<Answer>) -> (Result<Vec<u8>>, Vec<Option<String>>) {
        let (address, served) = registry(BODY, answers);
        let reference: Reference = format!("{address}/hideos:test").parse().unwrap();
        let descriptor = OciDescriptor {
            digest: sha256(Sha256::new_with_prefix(expected)),
            size: BODY.len() as i64,
            ..Default::default()
        };
        let path = std::env::temp_dir().join(format!(
            "hide-blob-{}-{}",
            std::process::id(),
            address.replace(':', "-")
        ));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let fetched = runtime.block_on(async {
            let client = client(&reference, true, QUIET);
            fetch_blob(&client, &reference, &descriptor, &path, QUIET).await
        });
        let fetched = fetched.map(|()| std::fs::read(&path).unwrap());
        assert_eq!(path.exists(), fetched.is_ok());
        let _ = std::fs::remove_file(&path);
        (fetched, served.join().unwrap().0)
    }

    #[test]
    fn a_stalled_blob_is_continued_where_it_stopped() {
        let (fetched, ranges) = get(BODY, vec![Answer::Stall(10), Answer::Good]);
        assert_eq!(fetched.unwrap(), BODY);
        assert_eq!(ranges, [None, Some("bytes=10-".to_owned())]);
    }

    #[test]
    fn a_registry_without_ranges_sends_it_from_the_start() {
        let (fetched, _) = get(BODY, vec![Answer::Stall(10), Answer::Whole]);
        assert_eq!(fetched.unwrap(), BODY);
    }

    #[test]
    fn a_blob_that_always_stalls_is_given_up() {
        let (fetched, ranges) = get(BODY, vec![Answer::Stall(5); 4]);
        let error = format!("{:#}", fetched.unwrap_err());
        assert!(error.contains("gave up after 4 tries"), "{error}");
        assert!(error.contains("timed out"), "{error}");
        assert_eq!(ranges.last(), Some(&Some("bytes=15-".to_owned())));
    }

    #[test]
    fn a_wrong_digest_is_refused() {
        for answers in [
            vec![Answer::Good],
            vec![Answer::Stall(10), Answer::Good],
            vec![Answer::Stall(10), Answer::Whole],
        ] {
            let (fetched, _) = get(b"something else", answers);
            assert!(fetched.is_err());
        }
    }
}
