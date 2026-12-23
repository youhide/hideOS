//! Assembling an image from stage-2 outputs.
//!
//! For now an image is an initramfs: the whole root in one cpio archive, with
//! the kernel next to it. H2 replaces this with a composefs image on a disk.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use hideforge_recipe::{InputHash, RecipeSet, Stage};

use crate::layout::Layout;
use crate::output;

/// Merges the run closure of `name` into a scratch root, archives it as
/// `output/initramfs.cpio`, and copies `kernel`'s image to `output/vmlinuz`.
/// What `assemble` writes, besides the image root.
pub struct Outputs<'a> {
    pub dir: &'a Path,
    /// The kernel recipe, whose vmlinuz is copied next to the image.
    pub kernel: Option<&'a str>,
    /// The root as an initramfs, for booting from RAM.
    pub initramfs: bool,
    /// The root as what `hide install` installs.
    pub payload: Option<PayloadParts<'a>>,
    /// The image's version, an integer that only goes up: written to
    /// os-release as IMAGE_VERSION, and into the UKI's name, which is how
    /// the boot manager puts the newest deployment first.
    pub version: u64,
}

pub fn assemble(
    set: &RecipeSet,
    layout: &Layout,
    hashes: &BTreeMap<String, InputHash>,
    name: &str,
    outputs: &Outputs,
) -> Result<()> {
    let output = outputs.dir;
    let mut layers = Vec::new();
    for member in set.with_run_closure(&[name])? {
        let recipe = &set.get(&member)?.recipe;
        // Earlier stages exist to build stage 2. Nothing they made may ship.
        if recipe.stage() != Stage::Two {
            bail!(
                "{member} is stage {} and is in {name}'s run closure; an image is stage 2 only",
                recipe.stage()
            );
        }
        let hash = hashes
            .get(&member)
            .ok_or_else(|| anyhow!("no hash for {member}"))?;
        layers.push(output::Layer {
            name: member,
            path: layout.output(hash, recipe),
            stage: 2,
        });
    }
    let conflicts = output::conflicts(&layers)?;
    if !conflicts.is_empty() {
        for c in &conflicts {
            eprintln!(
                "  /{} is provided by both {} and {}",
                c.path.display(),
                c.first,
                c.second
            );
        }
        bail!("{name}: {} path(s) provided twice", conflicts.len());
    }

    let _lock = layout.lock(&format!("image-{name}"))?;
    let root = layout.image_root(name);
    if root.exists() {
        fs::remove_dir_all(&root)?;
    }
    fs::create_dir_all(&root)?;
    fs::create_dir_all(output)?;
    for layer in &layers {
        // cp -a, because it keeps symlinks, modes and timestamps exactly as
        // the store has them, and the store is what was verified.
        run(Command::new("cp")
            .arg("-a")
            .arg(format!("{}/.", layer.path.display()))
            .arg(&root))
        .with_context(|| format!("copying {}", layer.name))?;
    }

    for (dir, mode) in ROOT_DIRECTORIES {
        let path = root.join(dir);
        if !path.exists() {
            fs::create_dir(&path)?;
            fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(*mode))?;
        }
    }

    // The image's identity, in the os-release the system and the UKI read.
    let os_release = root.join("usr/lib/os-release");
    let mut release = fs::read_to_string(&os_release)
        .with_context(|| format!("{name} has no /usr/lib/os-release"))?;
    release.push_str(&format!(
        "IMAGE_ID=hideos-{name}\nIMAGE_VERSION={}\n",
        outputs.version
    ));
    fs::write(&os_release, release)?;

    let image = &set.get(name)?.recipe.image;
    let excluded = exclude(&root, image)?;
    let stripped = strip(&root)?;
    let missing = missing_libraries(&root)?;
    if !missing.is_empty() {
        for (file, library) in &missing {
            eprintln!("  /{file} needs {library}, which is not in the image");
        }
        bail!(
            "{name}: {} unresolved shared library dependencies",
            missing.len()
        );
    }
    println!(
        "  root    {excluded} paths excluded, {stripped} ELF files stripped, every DT_NEEDED found"
    );

    // Sorted names, fixed owner, reproducible mode: the same closure gives
    // the same archive, byte for byte. Without the kernel's modules and the
    // firmware: what runs from memory — the installer, the recovery system
    // — runs on the drivers built into the kernel, and the two would more
    // than double the memory it needs.
    if outputs.initramfs {
        let archive = output.join("initramfs.cpio");
        let file = fs::File::create(&archive)?;
        run(Command::new("sh")
            .arg("-c")
            .arg("find . \\( -path ./usr/lib/modules -o -path ./usr/lib/firmware \\) -prune -o -print0 | LC_ALL=C sort -z | cpio --null --create --format=newc --reproducible --owner=0:0 --quiet")
            .current_dir(&root)
            .stdout(file))
        .context("writing the initramfs")?;
        println!("  image   {} ({} layers)", archive.display(), layers.len());
    }

    if let Some(parts) = &outputs.payload {
        write_payload(set, layout, hashes, name, &root, outputs, parts)?;
    }

    if let Some(kernel) = outputs.kernel {
        let recipe = &set.get(kernel)?.recipe;
        let hash = hashes
            .get(kernel)
            .ok_or_else(|| anyhow!("no hash for {kernel}"))?;
        let modules = layout.output(hash, recipe).join("usr/lib/modules");
        let release = fs::read_dir(&modules)
            .with_context(|| format!("{kernel} installed no {}", modules.display()))?
            .next()
            .ok_or_else(|| anyhow!("{kernel} installed no kernel"))??;
        let vmlinuz = release.path().join("vmlinuz");
        fs::copy(&vmlinuz, output.join("vmlinuz"))
            .with_context(|| format!("copying {}", vmlinuz.display()))?;
        println!(
            "  kernel  {} ({})",
            output.join("vmlinuz").display(),
            release.file_name().to_string_lossy()
        );
    }
    Ok(())
}

/// The top-level directories of a hideOS root, made here because no recipe
/// can: a build's sandbox already has every one of them — as a mount point,
/// or from the build root below it — so a recipe's `mkdir` changes nothing
/// and its output never has them. On a read-only root, a missing mount point
/// is a boot that cannot mount /dev.
const ROOT_DIRECTORIES: &[(&str, u32)] = &[
    ("dev", 0o755),
    ("proc", 0o555),
    ("sys", 0o555),
    ("run", 0o755),
    ("tmp", 0o1777),
    ("etc", 0o755),
    ("var", 0o755),
    ("home", 0o755),
    ("root", 0o700),
    ("mnt", 0o755),
    ("hideos", 0o755),
    ("swap", 0o755),
    // Empty in every boot image: composefs-boot clears both, and requires
    // them. /boot carries the UKI inside the OCI image (see payload.rs);
    // /sysroot is a convention of the tools hideOS shares that format with.
    ("boot", 0o755),
    ("sysroot", 0o755),
];

/// Removes everything the image recipe excludes. Returns how many paths
/// went; a directory counts once, however much was in it.
fn exclude(root: &Path, image: &hideforge_recipe::Image) -> Result<usize> {
    let mut removed = 0;
    for (relative, meta) in output::walk(root)? {
        let path = root.join(&relative);
        // Already gone with a directory removed earlier in this walk.
        if fs::symlink_metadata(&path).is_err() {
            continue;
        }
        if image.excludes(&relative.to_string_lossy()) {
            if meta.is_dir() {
                fs::remove_dir_all(&path)?;
            } else {
                fs::remove_file(&path)?;
            }
            removed += 1;
        }
    }
    Ok(removed)
}

/// Every regular file under `root` that starts with the ELF magic.
pub fn elf_files(root: &Path) -> Result<Vec<String>> {
    use std::io::Read;
    let mut files = Vec::new();
    for (relative, meta) in output::walk(root)? {
        if !meta.is_file() {
            continue;
        }
        let mut magic = [0u8; 4];
        let is_elf = fs::File::open(root.join(&relative))
            .and_then(|mut f| f.read_exact(&mut magic))
            .is_ok()
            && magic == *b"\x7fELF";
        if is_elf {
            files.push(relative.to_string_lossy().into_owned());
        }
    }
    Ok(files)
}

/// Strips debug information from every ELF file in the image. The store keeps
/// it: an output is what was built, with everything needed to debug it, and
/// an image is what ships. llvm-strip, because one binary handles every
/// architecture hideOS builds for.
fn strip(root: &Path) -> Result<usize> {
    let files = elf_files(root)?;
    for chunk in files.chunks(200) {
        run(Command::new("llvm-strip")
            .arg("--strip-debug")
            .args(chunk)
            .current_dir(root))
        .context("stripping")?;
    }
    Ok(files.len())
}

/// Every (file, library) where an ELF file in the image names a shared
/// library in DT_NEEDED that the image does not contain.
fn missing_libraries(root: &Path) -> Result<Vec<(String, String)>> {
    unresolved_libraries(root, &[root.to_path_buf()], &[])
}

/// Where a recipe puts a library that exists only to be linked against —
/// a stand-in with the real one's soname and symbols, the real one a run
/// dependency. A build's check of what its output links looks here too;
/// an image's never does, so the real library must be in the image.
pub const LINK_ONLY: &str = "/usr/lib/link-only";

/// Every (file, library) where an ELF file under `scan` names a shared
/// library in DT_NEEDED that none of `roots` contains. Each root is a tree
/// laid out from `/`. Libraries are looked for where the dynamic linker looks:
/// the file's own RUNPATH or RPATH, with `$ORIGIN` as its directory, then
/// /usr/lib, which /lib and /lib64 point to, then `extra`.
pub fn unresolved_libraries(
    scan: &Path,
    roots: &[std::path::PathBuf],
    extra: &[&str],
) -> Result<Vec<(String, String)>> {
    let mut missing = Vec::new();
    for file in elf_files(scan)? {
        let out = Command::new("readelf")
            .args(["--dynamic", "--wide"])
            .arg(&file)
            .current_dir(scan)
            .output()
            .context("running readelf")?;
        let text = String::from_utf8_lossy(&out.stdout);
        let bracketed = |line: &str| {
            line.split('[')
                .nth(1)
                .and_then(|s| s.split(']').next())
                .map(str::to_owned)
        };
        let origin = Path::new(&file)
            .parent()
            .map(|p| format!("/{}", p.display()))
            .unwrap_or_else(|| "/".to_owned());
        let mut search: Vec<String> = text
            .lines()
            .filter(|l| l.contains("(RUNPATH)") || l.contains("(RPATH)"))
            .filter_map(bracketed)
            .flat_map(|paths| {
                paths
                    .split(':')
                    .map(|p| p.replace("$ORIGIN", &origin).replace("${ORIGIN}", &origin))
                    .collect::<Vec<_>>()
            })
            .collect();
        search.push("/usr/lib".to_owned());
        search.extend(extra.iter().map(|dir| (*dir).to_owned()));
        for library in text
            .lines()
            .filter(|l| l.contains("(NEEDED)"))
            .filter_map(bracketed)
        {
            let found = roots.iter().any(|root| {
                search.iter().any(|dir| {
                    let path = root.join(dir.trim_start_matches('/')).join(&library);
                    // A symlink may point into another layer: an absolute
                    // target is resolved against each root, not against /.
                    fs::symlink_metadata(&path).is_ok()
                })
            });
            if !found {
                missing.push((file.clone(), library));
            }
        }
    }
    Ok(missing)
}

/// What a payload needs beyond the root: the kernel to boot it with, and the
/// recipe whose output holds hidestage.
pub struct PayloadParts<'a> {
    pub kernel: &'a str,
    pub initrd: &'a str,
    pub arch: hideforge_recipe::Arch,
    /// A directory with `db.key` and `db.crt`: the key the firmware's db
    /// trusts. Every EFI binary on the ESP is signed with it. `None`
    /// leaves them unsigned, for firmware without Secure Boot.
    pub sign: Option<&'a Path>,
    /// Appended to the UKI's command line: for test images, which shorten
    /// what production keeps long, like hideos.watchdog.
    pub cmdline: Option<&'a str>,
    /// The recipe whose output has the boot manager, hideBoot's layout;
    /// systemd-boot from the builder when none.
    pub boot_manager: Option<&'a str>,
    /// Also the installer's UKI: this image's initramfs, booting into
    /// `hide installer`. For Minimal, which installs every edition.
    pub installer: bool,
    /// The recipe with CPU microcode for the early initrd, x86_64: its
    /// `usr/lib/hideos/microcode/<vendor>.bin` go in an uncompressed cpio
    /// at the front of every UKI's initrd, where the kernel looks for them
    /// before it unpacks anything else.
    pub microcode: Option<&'a str>,
}

/// The system as `hide install` takes it, archived as `payload.tar`:
///
/// ```text
/// repo/          the root as a composefs repository: objects and the EROFS image
/// etc/           the image's /etc, the factory state of the writable /etc
/// esp/           systemd-boot, and the UKI that boots this image
/// image.digest   sha256:<the image's fs-verity digest>
/// ```
///
/// The UKI's command line carries the digest, so it boots this image and no
/// other. Staged in the work directory; only the archive, the digest and the
/// UKI go to `output`.
#[cfg(target_os = "linux")]
fn write_payload(
    set: &RecipeSet,
    layout: &Layout,
    hashes: &BTreeMap<String, InputHash>,
    name: &str,
    root: &Path,
    outputs: &Outputs,
    parts: &PayloadParts,
) -> Result<()> {
    let output = outputs.dir;
    let version = outputs.version;
    let output_of = |recipe: &str| -> Result<std::path::PathBuf> {
        let hash = hashes
            .get(recipe)
            .ok_or_else(|| anyhow!("no hash for {recipe}"))?;
        Ok(layout.output(hash, &set.get(recipe)?.recipe))
    };

    let stage = layout.image_root(&format!("{name}.payload"));
    if stage.exists() {
        fs::remove_dir_all(&stage)?;
    }
    fs::create_dir_all(&stage)?;

    let oci = stage.join("oci");
    let repo = stage.join("repo");
    let (image, digest) = crate::payload::write_root(root, &oci, &repo, name, parts.arch)?;
    fs::write(stage.join("image.digest"), format!("sha256:{digest}\n"))?;
    fs::write(output.join("image.digest"), format!("sha256:{digest}\n"))?;
    run(Command::new("cp")
        .arg("-a")
        .arg(root.join("etc"))
        .arg(stage.join("etc")))
    .context("copying the factory /etc")?;

    // The initrd: hidestage as /init, and /dev/console, without which the
    // kernel gives init no stdout and hidestage's messages go nowhere. The
    // node is written into the archive and not made here: only the
    // computer's root makes one, and a builder need not run as that.
    let initrd_root = stage.join("initrd");
    fs::create_dir_all(initrd_root.join("dev"))?;
    fs::copy(
        output_of(parts.initrd)?.join("usr/lib/hideos/hidestage"),
        initrd_root.join("init"),
    )
    .with_context(|| format!("{} installs no usr/lib/hideos/hidestage", parts.initrd))?;
    let initrd = stage.join("initrd.cpio");
    let early = match parts.microcode {
        Some(recipe) => Some(early_microcode(&output_of(recipe)?, &stage)?),
        None => None,
    };
    {
        let mut file = fs::File::create(&initrd)?;
        if let Some(early) = &early {
            std::io::copy(&mut fs::File::open(early)?, &mut file)?;
        }
        run(Command::new("sh")
            .arg("-c")
            .arg("find . -print0 | LC_ALL=C sort -z | cpio --null --create --format=newc --reproducible --owner=0:0 --quiet")
            .current_dir(&initrd_root)
            .stdout(file.try_clone()?))
        .context("writing the initrd")?;
        // The kernel unpacks one archive after the other.
        file.write_all(&character_device("dev/console", 0o600, 5, 1))
            .context("adding dev/console to the initrd")?;
    }

    // The kernel, from the kernel recipe's output.
    let modules = output_of(parts.kernel)?.join("usr/lib/modules");
    let release = fs::read_dir(&modules)?
        .next()
        .ok_or_else(|| anyhow!("{} installed no kernel", parts.kernel))??;
    let vmlinuz = release.path().join("vmlinuz");

    // The screen last: it becomes /dev/console, where hidestage asks for
    // the disk's passphrase and oxinit puts the login shell. The kernel
    // writes to the serial port too. Test images append the serial console
    // with --cmdline, which makes it the last, so the tests can read.
    let (stub_name, console, boot_efi) = match parts.arch {
        hideforge_recipe::Arch::X86_64 => (
            "linuxx64.efi.stub",
            "console=ttyS0 console=tty0",
            "BOOTX64.EFI",
        ),
        hideforge_recipe::Arch::Aarch64 => (
            "linuxaa64.efi.stub",
            "console=ttyAMA0 console=tty0",
            "BOOTAA64.EFI",
        ),
    };
    // panic=10: a kernel that panics reboots, and the boot manager counts
    // the attempt against this deployment, rather than the machine sitting
    // on a panic screen with no way back.
    let mut cmdline = format!("{console} hideos.image=sha256:{digest} panic=10");
    if let Some(extra) = parts.cmdline {
        cmdline.push(' ');
        cmdline.push_str(extra);
    }
    // hide's deployment names; see hide::deployment.
    let uki_name = format!(
        "hideos-{name}-{version}-{}.efi",
        digest.get(..12).unwrap_or(&digest)
    );
    let esp = stage.join("esp");
    fs::create_dir_all(esp.join("EFI/Linux"))?;
    crate::uki::build(
        &Path::new(BOOT_EFI_DIR).join(stub_name),
        &root.join("usr/lib/os-release"),
        &cmdline,
        &initrd,
        &vmlinuz,
        &esp.join("EFI/Linux").join(&uki_name),
    )?;

    // The boot manager, as the firmware's default: hideBoot when the
    // image names it, systemd-boot otherwise. Both find UKIs in EFI/Linux
    // by themselves and count attempts the same way.
    fs::create_dir_all(esp.join("EFI/BOOT"))?;
    let mut to_sign = vec![
        esp.join("EFI/Linux").join(&uki_name),
        esp.join("EFI/BOOT").join(boot_efi),
    ];
    match parts.boot_manager {
        Some(recipe) => {
            let manager = output_of(recipe)?.join("usr/lib/hideboot/hideboot.efi");
            fs::copy(&manager, esp.join("EFI/BOOT").join(boot_efi))
                .with_context(|| format!("copying {}", manager.display()))?;
        }
        None => {
            let loader = Path::new(BOOT_EFI_DIR).join(format!(
                "systemd-boot{}.efi",
                if parts.arch == hideforge_recipe::Arch::X86_64 {
                    "x64"
                } else {
                    "aa64"
                }
            ));
            fs::create_dir_all(esp.join("EFI/systemd"))?;
            fs::create_dir_all(esp.join("loader"))?;
            fs::copy(&loader, esp.join("EFI/BOOT").join(boot_efi))
                .with_context(|| format!("copying {}", loader.display()))?;
            let copy = esp
                .join("EFI/systemd")
                .join(loader.file_name().unwrap_or_default());
            fs::copy(&loader, &copy)?;
            to_sign.push(copy);
            fs::write(esp.join("loader/loader.conf"), "timeout 3\n")?;
        }
    }

    // Signed last, once nothing on the ESP will change. The UKI is the one
    // that matters: its command line carries the image's digest, so the
    // signature is what makes the seal reach the firmware. The boot
    // manager is signed because the firmware will not start it otherwise.
    match parts.sign {
        Some(keys) => {
            for file in &to_sign {
                sign_efi(keys, file)?;
            }
            println!("  signed  with {}", keys.join("db.crt").display());
            // The keys themselves, for the firmware to trust, where the
            // signing key comes with them: PK, KEK and db as signed EFI
            // signature lists, which `hide secureboot enroll` writes into
            // a firmware in setup mode. See ARCHITECTURE.md, "Security".
            let enroll = keys.join("enroll");
            if enroll.is_dir() {
                let dir = esp.join("EFI/hideos/keys");
                fs::create_dir_all(&dir)?;
                for name in ["PK.auth", "KEK.auth", "db.auth"] {
                    fs::copy(enroll.join(name), dir.join(name))
                        .with_context(|| format!("copying {name}"))?;
                }
                println!("  keys    {} for enrollment", dir.display());
            }
        }
        None => println!("  signed  no: EFI binaries left unsigned"),
    }
    if parts.installer {
        write_installer(
            &root.join("usr/lib/os-release"),
            &vmlinuz,
            stub_name,
            console,
            &esp.join("EFI/BOOT").join(boot_efi),
            outputs,
            parts,
        )?;
    }
    image.add_uki(
        root,
        &esp.join("EFI/Linux").join(&uki_name),
        &oci,
        &repo,
        &digest,
    )?;
    fs::copy(
        esp.join("EFI/Linux").join(&uki_name),
        output.join(&uki_name),
    )?;

    let tar = fs::File::create(output.join("payload.tar"))?;
    run(Command::new("tar")
        .args([
            "--create",
            "--sort=name",
            "--owner=0",
            "--group=0",
            "--numeric-owner",
        ])
        .args(["--mtime=@0", "--directory"])
        .arg(&stage)
        .args(["repo", "etc", "esp", "image.digest"])
        .stdout(tar))
    .context("archiving the payload")?;
    println!(
        "  payload {} (sha256:{digest})",
        output.join("payload.tar").display()
    );
    // The update: the OCI image, as an oci-archive — what `hide update
    // --image oci-archive:PATH` takes, and what a registry would serve.
    let archive = fs::File::create(output.join("image.oci.tar"))?;
    run(Command::new("tar")
        .args([
            "--create",
            "--sort=name",
            "--owner=0",
            "--group=0",
            "--numeric-owner",
        ])
        .args(["--mtime=@0", "--directory"])
        .arg(&oci)
        .args(["oci-layout", "index.json", "blobs"])
        .stdout(archive))
    .context("archiving the OCI image")?;
    println!("  oci     {}", output.join("image.oci.tar").display());
    println!("  uki     {}", output.join(&uki_name).display());
    Ok(())
}

/// The installer's UKI: the kernel, this image's initramfs — the whole
/// system, in memory — and a command line that starts `hide installer` as
/// its init. With the boot manager beside it, signed: what `cargo xtask
/// installer` puts on an installer medium with a payload.
#[cfg(target_os = "linux")]
fn write_installer(
    os_release: &Path,
    vmlinuz: &Path,
    stub_name: &str,
    console: &str,
    boot_manager: &Path,
    outputs: &Outputs,
    parts: &PayloadParts,
) -> Result<()> {
    let output = outputs.dir;
    let initramfs = output.join("initramfs.cpio");
    if !initramfs.is_file() {
        bail!("an installer needs the initramfs: build it without --no-initramfs");
    }
    // Compressed: these images live on ESPs and USB sticks, and the root
    // in them is a few hundred megabytes. The kernel reads zstd itself.
    let compressed = output.join("initramfs.cpio.zst");
    run(Command::new("zstd")
        .args(["-q", "-f", "-19", "-T0", "-o"])
        .arg(&compressed)
        .arg(&initramfs))
    .context("compressing the initramfs")?;
    // The installer, and the recovery system: the same image, started as
    // `hide installer` or `hide recovery`. Everything after `--` is the
    // init's argv, so additions go before it.
    let mut written = Vec::new();
    for role in ["installer", "recovery"] {
        let mut cmdline = format!("{console} rdinit=/usr/bin/hide panic=10");
        if let Some(extra) = parts.cmdline {
            cmdline.push(' ');
            cmdline.push_str(extra);
        }
        cmdline.push_str(&format!(" -- {role}"));
        let uki = output.join(format!("{role}.efi"));
        crate::uki::build(
            &Path::new(BOOT_EFI_DIR).join(stub_name),
            os_release,
            &cmdline,
            &compressed,
            vmlinuz,
            &uki,
        )?;
        if let Some(keys) = parts.sign {
            sign_efi(keys, &uki)?;
        }
        written.push(uki);
    }
    fs::remove_file(&compressed)?;
    let manager = output.join("bootmanager.efi");
    fs::copy(boot_manager, &manager)?;
    let uki = written.first().cloned().unwrap_or_default();
    println!(
        "  installer {} and recovery.efi (with {})",
        uki.display(),
        manager.display()
    );
    Ok(())
}

/// Signs an EFI binary in place with `keys`/db.key, then checks the
/// signature against `keys`/db.crt, so that a key and certificate that do
/// not belong together fail here rather than at the firmware.
#[cfg(target_os = "linux")]
fn sign_efi(keys: &Path, file: &Path) -> Result<()> {
    let signed = file.with_extension("signed");
    run(Command::new("sbsign")
        .arg("--key")
        .arg(keys.join("db.key"))
        .arg("--cert")
        .arg(keys.join("db.crt"))
        .arg("--output")
        .arg(&signed)
        .arg(file))
    .with_context(|| format!("signing {}", file.display()))?;
    fs::rename(&signed, file)?;
    run(Command::new("sbverify")
        .arg("--cert")
        .arg(keys.join("db.crt"))
        .arg(file)
        .stdout(std::process::Stdio::null()))
    .with_context(|| format!("verifying the signature of {}", file.display()))
}

/// Where the builder's systemd-boot package puts its EFI binaries. The stub
/// and the boot manager come from the builder until hideBoot (H7) replaces
/// the boot manager; see ARCHITECTURE.md, "Boot chain".
#[cfg(target_os = "linux")]
const BOOT_EFI_DIR: &str = "/usr/lib/systemd/boot/efi";

#[cfg(not(target_os = "linux"))]
fn write_payload(
    _: &RecipeSet,
    _: &Layout,
    _: &BTreeMap<String, InputHash>,
    _: &str,
    _: &Path,
    _: &Outputs,
    _: &PayloadParts,
) -> Result<()> {
    bail!("payloads are written on Linux, in the builder")
}

fn run(command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("running {command:?}"))?;
    if !status.success() {
        bail!("{command:?} failed: {status}");
    }
    Ok(())
}

/// A system extension from recipe `name`'s output, for the system image
/// `image` (its digest in hex): `NAME.sysext.oci.tar` in `output`, signed
/// with `sign`/db.key. The recipe must install under /usr and nowhere else
/// — an extension is merged over /usr, and anything beside it would be
/// silently dropped. See ARCHITECTURE.md, "System extensions".
pub struct Sysext<'a> {
    pub name: &'a str,
    /// The system image's digest, in hex.
    pub image: &'a str,
    pub output: &'a Path,
    pub arch: hideforge_recipe::Arch,
    pub sign: Option<&'a Path>,
}

#[cfg(not(target_os = "linux"))]
pub fn sysext(
    _: &RecipeSet,
    _: &Layout,
    _: &BTreeMap<String, InputHash>,
    _: &Sysext,
) -> Result<()> {
    bail!("building needs Linux; run it in the builder: cargo xtask forge -- sysext NAME")
}

#[cfg(target_os = "linux")]
pub fn sysext(
    set: &RecipeSet,
    layout: &Layout,
    hashes: &BTreeMap<String, InputHash>,
    extension: &Sysext,
) -> Result<()> {
    let Sysext {
        name,
        image,
        output,
        arch,
        sign,
    } = *extension;
    if image.len() != 64 || !image.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("--image takes the system image's sha256 digest, 64 hex digits");
    }
    let hash = hashes
        .get(name)
        .ok_or_else(|| anyhow!("no hash for {name}"))?;
    let built = layout.output(hash, &set.get(name)?.recipe);
    let _lock = layout.lock(&format!("image-{name}.sysext"))?;
    let stage = layout.image_root(&format!("{name}.sysext"));
    if stage.exists() {
        fs::remove_dir_all(&stage)?;
    }
    let root = stage.join("root");
    fs::create_dir_all(&root)?;
    run(Command::new("cp")
        .arg("-a")
        .arg(format!("{}/.", built.display()))
        .arg(&root))
    .with_context(|| format!("copying {name}"))?;
    for entry in fs::read_dir(&root)? {
        let entry = entry?.file_name();
        if entry != "usr" {
            bail!(
                "{name} installs /{}: an extension is /usr only",
                entry.to_string_lossy()
            );
        }
    }
    // What the extension says it was built for: hidestage merges it over
    // that system image and no other.
    let release = root.join("usr/lib/extension-release.d");
    fs::create_dir_all(&release)?;
    fs::write(
        release.join(format!("extension-release.{name}")),
        format!("ID=hideos\nHIDEOS_IMAGE=sha256:{image}\n"),
    )?;

    let oci = stage.join("oci");
    let digest =
        crate::payload::write_extension(&root, &oci, &stage.join("repo"), name, image, arch, sign)?;
    fs::create_dir_all(output)?;
    let archive = output.join(format!("{name}.sysext.oci.tar"));
    run(Command::new("tar")
        .args([
            "--create",
            "--sort=name",
            "--owner=0",
            "--group=0",
            "--numeric-owner",
            "--mtime=@0",
            "--directory",
        ])
        .arg(&oci)
        .args(["oci-layout", "index.json", "blobs"])
        .stdout(fs::File::create(&archive)?))
    .context("archiving the extension")?;
    println!(
        "  sysext  {} (sha256:{digest}, for sha256:{image}, {})",
        archive.display(),
        if sign.is_some() { "signed" } else { "unsigned" }
    );
    Ok(())
}

/// The early initrd: `kernel/x86/microcode/<vendor>.bin`, from the microcode
/// recipe's output, in an uncompressed cpio. The kernel reads it before it
/// unpacks the rest of the initrd, which follows it.
fn early_microcode(microcode: &Path, stage: &Path) -> Result<PathBuf> {
    let source = microcode.join("usr/lib/hideos/microcode");
    let root = stage.join("early");
    let dir = root.join("kernel/x86/microcode");
    fs::create_dir_all(&dir)?;
    let mut found = 0;
    for vendor in ["GenuineIntel.bin", "AuthenticAMD.bin"] {
        let file = source.join(vendor);
        if file.is_file() {
            fs::copy(&file, dir.join(vendor))?;
            found += 1;
        }
    }
    if found == 0 {
        bail!("{} has no microcode", source.display());
    }
    let archive = stage.join("early.cpio");
    run(Command::new("sh")
        .arg("-c")
        .arg("find . -print0 | LC_ALL=C sort -z | cpio --null --create --format=newc --reproducible --owner=0:0 --quiet")
        .current_dir(&root)
        .stdout(fs::File::create(&archive)?))
    .context("writing the early initrd")?;
    Ok(archive)
}

/// A cpio archive (newc) that holds one character device, root's.
fn character_device(name: &str, mode: u32, major: u32, minor: u32) -> Vec<u8> {
    const S_IFCHR: u32 = 0o020_000;
    let mut archive = Vec::new();
    for (name, inode, mode, major, minor) in [
        (name, 1, S_IFCHR | mode, major, minor),
        ("TRAILER!!!", 0, 0, 0, 0),
    ] {
        // Inode, mode, owner, group, links, time, size, the device it is on
        // (two), the device it is (two), the name's length with its NUL, and
        // a checksum that newc does not use.
        let length = u32::try_from(name.len() + 1).unwrap_or(u32::MAX);
        archive.extend_from_slice(b"070701");
        for field in [inode, mode, 0, 0, 1, 0, 0, 0, 0, major, minor, length, 0] {
            archive.extend_from_slice(format!("{field:08X}").as_bytes());
        }
        archive.extend_from_slice(name.as_bytes());
        archive.push(0);
        archive.resize(archive.len().next_multiple_of(4), 0);
    }
    archive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_archive_is_what_cpio_reads() {
        let archive = character_device("dev/console", 0o600, 5, 1);
        assert_eq!(archive.len() % 4, 0);
        let text = String::from_utf8(archive).unwrap();
        // Inode 1, S_IFCHR | 0600, root's, one link, device 5:1, and twelve
        // bytes of name.
        assert!(text.starts_with(concat!(
            "070701",
            "00000001",
            "00002180",
            "00000000",
            "00000000",
            "00000001",
            "00000000",
            "00000000",
            "00000000",
            "00000000",
            "00000005",
            "00000001",
            "0000000C",
            "00000000",
            "dev/console\0"
        )));
        assert!(text.trim_end_matches('\0').ends_with("TRAILER!!!"));
    }
}
