//! Finished outputs, kept in a container registry: what a machine that has
//! hours and a small disk, and forgets both, builds hideOS with. A recipe
//! built there is published as soon as it is done, and the next run takes it
//! instead of building it.
//!
//! `HIDEFORGE_REMOTE` names the place, as skopeo does without the tag:
//! `docker://ghcr.io/OWNER/NAME`, or `oci:DIR` to try it. Unset, which is
//! every ordinary build, nothing here runs. `HIDEFORGE_REMOTE_PUSH=1`
//! publishes too, and `REGISTRY_AUTH_FILE` is skopeo's own.
//!
//! An output's tag is its store name, which starts with its input hash. The
//! registry's digests say that what arrives is what was published, not that
//! it was built from that hash: whoever can write there is trusted as the
//! builder is.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use hideforge_recipe::{Arch, RecipeSet};

/// What a run does about one recipe. One that is in no plan is needed by
/// nothing that is built, and is not even downloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// In the store already.
    Local,
    /// Published: taken from there.
    Pull,
    /// Neither.
    Build,
}

/// What is needed for `targets`, going from them to their inputs: only what
/// is built needs its inputs here. `order` has every input before what needs
/// it, as `RecipeSet::build_order` gives it.
pub fn plan(
    set: &RecipeSet,
    order: &[String],
    targets: &[&str],
    local: impl Fn(&str) -> bool,
    mut published: impl FnMut(&str) -> bool,
) -> Result<BTreeMap<String, Step>> {
    let mut wanted: BTreeSet<String> = targets.iter().map(|t| (*t).to_owned()).collect();
    let mut steps = BTreeMap::new();
    for name in order.iter().rev() {
        if !wanted.contains(name) {
            continue;
        }
        let step = if local(name) {
            Step::Local
        } else if published(name) {
            Step::Pull
        } else {
            wanted.extend(set.sandbox_inputs(name)?);
            Step::Build
        };
        steps.insert(name.clone(), step);
    }
    Ok(steps)
}

pub struct Remote {
    place: String,
    push: bool,
}

impl Remote {
    pub fn from_env() -> Option<Remote> {
        let place = std::env::var("HIDEFORGE_REMOTE")
            .ok()
            .filter(|p| !p.is_empty())?;
        let push = std::env::var("HIDEFORGE_REMOTE_PUSH").is_ok_and(|v| v == "1");
        Some(Remote { place, push })
    }

    pub fn pushes(&self) -> bool {
        self.push
    }

    /// Whether `store_name` is published. A registry that cannot be asked is
    /// an error and not a no: a no builds the compiler again.
    pub fn has(&self, store_name: &str) -> Result<bool> {
        let output = Command::new("skopeo")
            .args(["inspect", "--raw", "--retry-times", "5"])
            .arg(self.reference(store_name))
            .stdin(Stdio::null())
            .output()
            .context("running skopeo")?;
        if output.status.success() {
            return Ok(true);
        }
        let error = String::from_utf8_lossy(&output.stderr);
        if is_absent(&error) {
            return Ok(false);
        }
        bail!("asking {} for {store_name}: {}", self.place, error.trim());
    }

    /// Downloads `store_name` into the empty directory `into`. `scratch` is
    /// this call's own, and is gone afterwards.
    pub fn pull(&self, store_name: &str, scratch: &Path, into: &Path) -> Result<()> {
        self.with_scratch(scratch, |oci| {
            copy(
                Command::new("skopeo")
                    .args(["copy", "--quiet", "--retry-times", "5"])
                    .arg(self.reference(store_name))
                    .arg(format!("oci:{}:{TAG}", oci.display())),
            )?;
            crate::payload::unpack_output(oci, TAG, into)
        })
        .with_context(|| format!("taking {store_name} from {}", self.place))
    }

    /// Publishes the output directory `output` as `store_name`.
    pub fn push(&self, store_name: &str, output: &Path, scratch: &Path, arch: Arch) -> Result<()> {
        self.with_scratch(scratch, |oci| {
            crate::payload::pack_output(output, oci, TAG, arch)?;
            copy(
                Command::new("skopeo")
                    .args(["copy", "--quiet", "--retry-times", "5"])
                    .args(["--dest-compress-format", "zstd"])
                    .arg(format!("oci:{}:{TAG}", oci.display()))
                    .arg(self.reference(store_name)),
            )
        })
        .with_context(|| format!("publishing {store_name} to {}", self.place))
    }

    fn with_scratch(&self, scratch: &Path, work: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        if scratch.exists() {
            fs::remove_dir_all(scratch)?;
        }
        fs::create_dir_all(scratch)?;
        let result = work(scratch);
        fs::remove_dir_all(scratch)?;
        result
    }

    fn reference(&self, store_name: &str) -> String {
        format!("{}:{}", self.place, tag(store_name))
    }
}

/// The layout's own tag, in the scratch directory.
const TAG: &str = "output";

/// A registry's tag takes letters, digits, `_`, `.` and `-`, 128 at most.
/// The input hash is in front, so what is replaced or cut names nothing.
fn tag(store_name: &str) -> String {
    store_name
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '.' | '-' => c,
            _ => '_',
        })
        .take(128)
        .collect()
}

/// Whether skopeo's complaint is that there is no such image: the registry's
/// two codes for it, and what it says of an OCI directory without the tag,
/// or that is not there yet.
fn is_absent(error: &str) -> bool {
    [
        "manifest unknown",
        "name unknown",
        "no descriptor found for reference",
        "no image found in",
        "index.json: no such file or directory",
    ]
    .iter()
    .any(|text| error.contains(text))
}

fn copy(command: &mut Command) -> Result<()> {
    let status = command
        .stdin(Stdio::null())
        .status()
        .context("running skopeo")?;
    if !status.success() {
        bail!("skopeo exited with {status}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_what_a_registry_takes() {
        assert_eq!(tag("0123abcd-gcc-16.1.0"), "0123abcd-gcc-16.1.0");
        assert_eq!(tag("0123abcd-hide-0+git~1"), "0123abcd-hide-0_git_1");
        assert_eq!(tag(&"a".repeat(200)).len(), 128);
    }

    #[test]
    fn only_an_absent_image_is_a_no() {
        assert!(is_absent(
            "reading manifest x in ghcr.io/a/b: manifest unknown"
        ));
        assert!(is_absent(
            "name unknown: repository name not known to registry"
        ));
        assert!(!is_absent("dial tcp: lookup ghcr.io: no such host"));
        assert!(!is_absent("unauthorized: authentication required"));
        assert!(!is_absent(
            "received unexpected HTTP status: 502 Bad Gateway"
        ));
    }

    fn set() -> (tempdir::Dir, RecipeSet) {
        let dir = tempdir::Dir::new();
        for (name, build, run) in [
            ("stage0-tool", "", ""),
            ("stage0-libc", "\"stage0-tool\"", ""),
            ("stage0-cc", "\"stage0-tool\"", "\"stage0-libc\""),
            ("stage0-app", "\"stage0-cc\"", ""),
        ] {
            fs::write(
                dir.path().join(format!("{name}.toml")),
                format!(
                    "[package]\nname = \"{name}\"\nversion = \"1\"\ndescription = \"d\"\n\
                     license = \"MIT\"\nstage = 0\n\
                     [depends]\nbuild = [{build}]\nrun = [{run}]\n\
                     [build]\nenvironment = \"host\"\nscript = \"true\"\n"
                ),
            )
            .unwrap();
        }
        let set = RecipeSet::load(dir.path()).unwrap();
        (dir, set)
    }

    fn planned(local: &[&str], published: &[&str]) -> Vec<(String, Step)> {
        let (_dir, set) = set();
        let order = set.build_order(&["stage0-app"]).unwrap();
        plan(
            &set,
            &order,
            &["stage0-app"],
            |n| local.contains(&n),
            |n| published.contains(&n),
        )
        .unwrap()
        .into_iter()
        .collect()
    }

    #[test]
    fn what_is_published_needs_none_of_its_inputs() {
        assert_eq!(
            planned(
                &[],
                &["stage0-app", "stage0-cc", "stage0-libc", "stage0-tool"]
            ),
            [("stage0-app".to_owned(), Step::Pull)]
        );
    }

    #[test]
    fn what_is_built_needs_its_inputs_and_only_those() {
        // cc runs with libc, so both are in app's sandbox; the tool that
        // built them is not.
        assert_eq!(
            planned(&["stage0-libc"], &["stage0-cc", "stage0-tool"]),
            [
                ("stage0-app".to_owned(), Step::Build),
                ("stage0-cc".to_owned(), Step::Pull),
                ("stage0-libc".to_owned(), Step::Local),
            ]
        );
    }

    #[test]
    fn with_nothing_anywhere_everything_is_built() {
        assert!(planned(&[], &[]).iter().all(|(_, s)| *s == Step::Build));
        assert_eq!(planned(&[], &[]).len(), 4);
    }

    /// A directory of its own, gone at the end of the test.
    mod tempdir {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicU32, Ordering};

        static NEXT: AtomicU32 = AtomicU32::new(0);

        pub struct Dir(PathBuf);

        impl Dir {
            pub fn new() -> Dir {
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir()
                    .join(format!("hideforge-remote-{}-{n}", std::process::id()));
                std::fs::create_dir_all(&path).unwrap();
                Dir(path)
            }
            pub fn path(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}
