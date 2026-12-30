//! Development automation for hideOS.
//!
//! ```text
//! cargo xtask doctor                  what this machine can and cannot do yet
//! cargo xtask builder build           build the Linux builder image
//! cargo xtask builder shell           a shell inside it
//! cargo xtask builder run -- CMD...   one command inside it
//! cargo xtask forge -- ARG...        hideforge, in the builder
//! cargo xtask forge-selftest          check the sandbox's guarantees
//! cargo xtask image [--arch ARCH]     build hideOS Minimal into target/images
//! cargo xtask boot [--arch] [--test]  boot it in QEMU
//! cargo xtask screenshot [--arch]     boot it, type commands, save a PNG
//! cargo xtask publish-site            push site/ to the gh-pages branch
//! cargo xtask firmware-smoke [--arch x86_64|aarch64]
//!                                     boot UEFI firmware in QEMU and check it
//!                                     reaches boot device selection
//! ```
//!
//! This runs on the developer's machine, not on the boot path. The rules for
//! boot-path crates do not apply here.

#![forbid(unsafe_code)]

mod wiki;

use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Err(message) = check_inside() {
        eprintln!("error: {message}");
        return ExitCode::FAILURE;
    }
    let result = match args.first().map(String::as_str) {
        Some("doctor") => doctor(),
        Some("builder") => builder(args.get(1..).unwrap_or_default()),
        Some("firmware-smoke") => firmware_smoke(args.get(1..).unwrap_or_default()),
        Some("forge") => forge(args.get(1..).unwrap_or_default()),
        Some("forge-selftest") => forge_selftest(),
        Some("image") => image(args.get(1..).unwrap_or_default()),
        Some("install") => install(args.get(1..).unwrap_or_default()),
        Some("boot") => boot(args.get(1..).unwrap_or_default()),
        Some("seal-test") => seal_test(args.get(1..).unwrap_or_default()),
        Some("update-test") => update_test(args.get(1..).unwrap_or_default()),
        Some("net-test") => net_test(args.get(1..).unwrap_or_default()),
        Some("console-test") => console_test(args.get(1..).unwrap_or_default()),
        Some("power-test") => power_test(args.get(1..).unwrap_or_default()),
        Some("crypt-test") => crypt_test(args.get(1..).unwrap_or_default()),
        Some("sysext-test") => sysext_test(args.get(1..).unwrap_or_default()),
        Some("nvidia-test") => nvidia_test(args.get(1..).unwrap_or_default()),
        Some("desktop-test") => desktop_test(args.get(1..).unwrap_or_default()),
        Some("desktop-shell") => desktop_shell(args.get(1..).unwrap_or_default()),
        Some("setup-test") => setup_test(args.get(1..).unwrap_or_default()),
        Some("hw-test") => hw_test(args.get(1..).unwrap_or_default()),
        Some("registry-test") => registry_test(args.get(1..).unwrap_or_default()),
        Some("secureboot-keys") => secureboot_keys().map(|_| ()),
        Some("secureboot-test") => secureboot_test(args.get(1..).unwrap_or_default()),
        Some("installer") => installer(args.get(1..).unwrap_or_default()).map(|_| ()),
        Some("installer-test") => installer_test(args.get(1..).unwrap_or_default()),
        Some("host-install-test") => host_install_test(args.get(1..).unwrap_or_default()),
        Some("beside-test") => beside_test(args.get(1..).unwrap_or_default()),
        Some("screenshot") => screenshot(args.get(1..).unwrap_or_default()),
        Some("hideboot-screenshot") => hideboot_screenshot(args.get(1..).unwrap_or_default()),
        Some("publish-site") => publish_site(),
        Some("round") => round(args.get(1..).unwrap_or_default()),
        Some("publish") => publish(args.get(1..).unwrap_or_default()),
        Some("promote") => promote(args.get(1..).unwrap_or_default()),
        Some("wiki") => wiki::run(),
        Some("help" | "--help" | "-h") | None => {
            print!("{}", usage());
            Ok(())
        }
        Some(other) => Err(format!("unknown command `{other}`\n\n{}", usage())),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> &'static str {
    "usage: cargo xtask <command>

    doctor                        check this machine's tools and firmware
    builder build                 build the Linux builder image
    builder shell                 open a shell in the builder
    builder run -- CMD [ARG...]   run one command in the builder
    firmware-smoke [--arch ARCH]  boot UEFI firmware in QEMU (x86_64, aarch64)
    forge -- ARG...               run hideforge in the builder
    forge-selftest                check the sandbox's guarantees
    image [--arch ARCH] [--edition E] [--image-version N]
                                  build an edition (minimal, workstation)
                                  into target/images; the version defaults
                                  to the number of commits on HEAD
    install [--arch ARCH] [--edition E]
                                  install it on target/images/.../disk.raw
    boot [--arch ARCH] [--edition E] [--test] [--disk] [--secure-boot]
                                  boot it in QEMU; --test waits for the
                                  banner; --disk boots disk.raw through UEFI
                                  (Workstation always does); --secure-boot
                                  with firmware that enforces signatures
    seal-test [--arch ARCH]       install Minimal on a scratch disk and try to
                                  break the seal, under Secure Boot: write
                                  /usr, tamper with an object, swap the
                                  image, change the kernel image
    update-test [--arch ARCH]     update Minimal N to N+1 on scratch disks: a
                                  good update, a bad one that has to roll
                                  back by itself, and a power cut after each
                                  step of an update
    net-test [--arch ARCH]        install Minimal and check that its network
                                  comes up: DHCP, DNS, iwd, logs
    console-test [--arch ARCH]    boot Minimal on a machine without the serial
                                  port its command line names: the screen has
                                  to be the console
    power-test [--arch ARCH]      install Minimal, suspend it and wake it,
                                  hibernate it and resume it
    installer [--arch ARCH] [--edition E]
                                  an installer medium: a disk image with the
                                  installer and E's payload, for a USB stick
                                  --no-extensions: without NVIDIA's driver,
                                  for a virtual machine
    installer-test [--arch ARCH] [--edition E]
                                  boot the installer beside an empty disk,
                                  answer it, and boot what it installed; the
                                  Workstation's asks only about the disk and
                                  starts first-boot setup
    host-install-test             install a Workstation as the program that runs
                                  the virtual machine does, over a virtio
                                  port, with nothing typed
    nvidia-test [--arch ARCH]     the nvidia extension on a Workstation:
                                  installed with it, as the installer does
                                  from its medium, merged, its modules
                                  built for the kernel and indexed, its
                                  userspace linked, and the desktop still
                                  drawn by Mesa with no NVIDIA GPU
    beside-test [--arch ARCH]     a disk laid out as Windows lays out its own,
                                  with free space after it: the installer says
                                  it holds Windows, installs beside it without
                                  touching it, and puts hideOS first in the
                                  firmware's boot order
    sysext-test [--arch ARCH]     system extensions: refused unsigned, left out
                                  when built for another image, merged over
                                  /usr when signed for this one
    crypt-test [--arch ARCH]      install Minimal encrypted, and open it by
                                  passphrase, by TPM, and by passphrase again
                                  when the boot chain changes (needs swtpm)
    secureboot-keys               make hideOS's development Secure Boot keys and
                                  the signed lists the installer enrolls
    secureboot-test [--arch ARCH] from a firmware with no keys: enroll hideOS's,
                                  then boot under them and refuse a changed UKI
    registry-test [--arch ARCH]   update Minimal N to N+1 from a registry, by
                                  channel alone: plain `hide update`
    hw-test [--arch ARCH]         install Minimal and check what real hardware
                                  needs: udev loads drivers as modules, the
                                  firmware is there, microcode leads the initrd
    desktop-test [--arch ARCH] [--keep]
                                  install the Workstation and check what it adds:
                                  hideupd on the bus, polkit's actions, Flathub
                                  reached and verified, a sandbox as a user;
                                  --keep leaves its disk for desktop-shell also
                                  when nothing failed
    setup-test [--arch ARCH]      install the Workstation encrypted and with no
                                  account, as the installer does: first-boot
                                  setup comes up, takes each choice as the
                                  greeter, makes the account, gives the disk
                                  its passphrase and a recovery key, then the
                                  login screen lets the person in
    desktop-shell [--arch ARCH]   boot the disk desktop-test installed, log in at the
                                  greeter, then run each file put in the image
                                  directory's desktop-shell/in as a command on
                                  the serial console, its output to .../out;
                                  `screenshot` saves the screen, `monitor CMD`
                                  sends CMD to QEMU's monitor, `quit` ends,
                                  `poweroff` lets the machine go down first;
                                  a file named NAME.person is a script for sh,
                                  run as the person logged in
    screenshot [--arch ARCH] [--edition E] [--login] [--then STEPS]
                                  boot it and save a PNG of the screen;
                                  --login logs in at the greeter first;
                                  --then key:meta_l-t;type:TEXT;wait:5;mouse:640 400
    hideboot-screenshot [--arch ARCH] [--no-build] [--manager FILE] [--display WxH]
                                  install Minimal, give its ESP an entry in
                                  each state and the recovery system, and
                                  save PNGs of hideBoot's menu
    round [--lanes N] [TEST...]   run tests side by side, each lane in its own
                                  copy of the checkout under target/lanes;
                                  every test when none is named, a log per
                                  test and one line each in target/logs/round.log
    publish --edition E --channel C [--arch ARCH] [--prepare]
                                  push the built image to
                                  ghcr.io/youhide/hideos:E-C, with gh's token;
                                  --prepare only builds its extensions, for a
                                  push from another machine
    promote --edition E --to beta|stable
                                  move E's beta tag to edge's image, or its
                                  stable tag to beta's, once the image's
                                  extensions are published
    publish-site                  push site/ and the wiki to gh-pages
    wiki                          render docs/wiki into site/wiki
"
}

// ---------------------------------------------------------------------------
// Architectures and firmware

/// A target hideOS is built and booted for.
#[derive(Clone, Copy)]
struct Arch {
    name: &'static str,
    qemu: &'static str,
    /// Machine and CPU. `virt` is the board QEMU invented for aarch64 guests;
    /// `q35` is the x86 chipset with PCIe, which is what real UEFI machines
    /// look like. `max` gives every feature the accelerator can offer, and is
    /// accepted by KVM, HVF and TCG alike, so one argument list works
    /// everywhere.
    machine: &'static [&'static str],
    /// Places firmware is installed, as (code, variable store template)
    /// pairs, in the order they are tried.
    firmware: &'static [(&'static str, &'static str)],
    /// How long the firmware smoke test waits. A foreign architecture runs
    /// through QEMU's JIT with nothing to accelerate it.
    timeout: Duration,
    /// The serial port the kernel is told to use. Wrong, and a boot prints
    /// nothing at all, with nothing to say why.
    console: &'static str,
}

const ARCHES: &[Arch] = &[
    Arch {
        name: "x86_64",
        qemu: "qemu-system-x86_64",
        machine: &["-machine", "q35", "-cpu", "max"],
        firmware: &[
            // Debian and Ubuntu, `ovmf`.
            (
                "/usr/share/OVMF/OVMF_CODE_4M.fd",
                "/usr/share/OVMF/OVMF_VARS_4M.fd",
            ),
            // Fedora, `edk2-ovmf`.
            (
                "/usr/share/edk2/ovmf/OVMF_CODE.fd",
                "/usr/share/edk2/ovmf/OVMF_VARS.fd",
            ),
            // Arch, `edk2-ovmf`.
            (
                "/usr/share/edk2/x64/OVMF_CODE.4m.fd",
                "/usr/share/edk2/x64/OVMF_VARS.4m.fd",
            ),
            // Homebrew's `qemu` ships its own. The x86_64 build shares the
            // i386 variable store, as QEMU's own firmware descriptors say.
            (
                "/opt/homebrew/share/qemu/edk2-x86_64-code.fd",
                "/opt/homebrew/share/qemu/edk2-i386-vars.fd",
            ),
            (
                "/usr/local/share/qemu/edk2-x86_64-code.fd",
                "/usr/local/share/qemu/edk2-i386-vars.fd",
            ),
        ],
        timeout: Duration::from_secs(90),
        console: "ttyS0",
    },
    Arch {
        name: "aarch64",
        qemu: "qemu-system-aarch64",
        machine: &["-machine", "virt", "-cpu", "max"],
        firmware: &[
            // Debian and Ubuntu, `qemu-efi-aarch64`.
            (
                "/usr/share/AAVMF/AAVMF_CODE.fd",
                "/usr/share/AAVMF/AAVMF_VARS.fd",
            ),
            // Fedora, `edk2-aarch64`.
            (
                "/usr/share/edk2/aarch64/QEMU_EFI-pflash.raw",
                "/usr/share/edk2/aarch64/vars-template-pflash.raw",
            ),
            // Arch, `edk2-aarch64`.
            (
                "/usr/share/edk2/aarch64/QEMU_CODE.fd",
                "/usr/share/edk2/aarch64/QEMU_VARS.fd",
            ),
            (
                "/opt/homebrew/share/qemu/edk2-aarch64-code.fd",
                "/opt/homebrew/share/qemu/edk2-arm-vars.fd",
            ),
            (
                "/usr/local/share/qemu/edk2-aarch64-code.fd",
                "/usr/local/share/qemu/edk2-arm-vars.fd",
            ),
        ],
        timeout: Duration::from_secs(300),
        console: "ttyAMA0",
    },
];

/// `--arch NAME`, then `$HIDEOS_ARCH`, then the host's own.
fn find_arch(args: &[String]) -> Result<Arch, String> {
    let wanted = match flag(args, "--arch")? {
        Some(name) => name.to_owned(),
        None => env::var("HIDEOS_ARCH").unwrap_or_else(|_| env::consts::ARCH.to_owned()),
    };
    ARCHES
        .iter()
        .find(|arch| arch.name == wanted)
        .copied()
        .ok_or_else(|| {
            let known: Vec<&str> = ARCHES.iter().map(|arch| arch.name).collect();
            format!("unknown --arch `{wanted}`; known: {}", known.join(", "))
        })
}

fn find_firmware(arch: Arch) -> Option<(PathBuf, PathBuf)> {
    arch.firmware
        .iter()
        .map(|(code, vars)| (PathBuf::from(code), PathBuf::from(vars)))
        .find(|(code, vars)| code.is_file() && vars.is_file())
}

/// The accelerators worth trying, best first. QEMU takes `-accel` more than
/// once and uses the first that initialises, so asking for one this host does
/// not have is a warning on stderr and a fallback to TCG, not a failure.
fn accelerators(arch: Arch) -> Vec<&'static str> {
    let mut accels = Vec::new();
    if arch.name == env::consts::ARCH {
        match env::consts::OS {
            "linux" if Path::new("/dev/kvm").exists() => accels.push("kvm"),
            "macos" => accels.push("hvf"),
            _ => {}
        }
    }
    accels.push("tcg");
    accels
}

// ---------------------------------------------------------------------------
// doctor

/// One line of `doctor` output.
enum Check {
    Ok(String),
    /// Missing, and something cannot be done without it.
    Missing(String),
    /// Worth knowing, not a failure.
    Note(String),
}

fn doctor() -> Result<(), String> {
    let mut checks = Vec::new();

    for arch in ARCHES {
        checks.push(if on_path(arch.qemu) {
            Check::Ok(format!("{} found", arch.qemu))
        } else {
            Check::Missing(format!("{} not on PATH", arch.qemu))
        });
        checks.push(match find_firmware(*arch) {
            Some((code, _)) => {
                Check::Ok(format!("{} UEFI firmware: {}", arch.name, code.display()))
            }
            None => Check::Missing(format!(
                "{} UEFI firmware not found in any of the usual places; install `ovmf` / \
                 `qemu-efi-aarch64` (Debian), `edk2-ovmf` / `edk2-aarch64` (Fedora, Arch), or \
                 Homebrew's `qemu`",
                arch.name
            )),
        });
    }

    // The TPM the encryption and power tests give their guests.
    checks.push(if on_path("swtpm") {
        Check::Ok("swtpm found".to_owned())
    } else {
        Check::Missing(
            "swtpm not on PATH; crypt-test needs it: `swtpm` and `swtpm-tools` (Debian), \
             or Homebrew's `swtpm`"
                .to_owned(),
        )
    });

    let runtime = container_runtime();
    checks.push(match &runtime {
        Some(runtime) if runtime == INSIDE => Check::Ok("this is the builder".to_owned()),
        Some(runtime) if daemon_reachable(runtime) => {
            Check::Ok(format!("{runtime} is installed and its daemon answers"))
        }
        Some(runtime) => Check::Missing(format!(
            "{runtime} is installed but its daemon does not answer; start it \
             (`hidecore start`, or Docker Desktop) before `cargo xtask builder`"
        )),
        None => Check::Missing("neither docker nor podman is on PATH".to_owned()),
    });

    checks.push(match case_insensitive_here() {
        Ok(true) => Check::Note(
            "this checkout is on a case-insensitive filesystem. Fine for the repository, \
             fatal for building Linux, whose source has files differing only in case. \
             Builds therefore run in the builder's `hideos-work` volume, never in the \
             checkout."
                .to_owned(),
        ),
        Ok(false) => Check::Ok("this checkout is on a case-sensitive filesystem".to_owned()),
        Err(error) => Check::Note(format!(
            "could not probe filesystem case sensitivity: {error}"
        )),
    });

    let mut missing = 0;
    for check in &checks {
        match check {
            Check::Ok(line) => println!("  ok    {line}"),
            Check::Missing(line) => {
                missing += 1;
                println!("  MISS  {line}");
            }
            Check::Note(line) => println!("  note  {line}"),
        }
    }

    if missing == 0 {
        println!("\nEverything H0 needs is here.");
        Ok(())
    } else {
        Err(format!("{missing} thing(s) missing; see above"))
    }
}

fn on_path(program: &str) -> bool {
    env::var_os("PATH")
        .map(|path| env::split_paths(&path).any(|dir| dir.join(program).is_file()))
        .unwrap_or(false)
}

/// Writes two names that differ only in case and asks whether the second one
/// landed on the first. Asking the filesystem is the only reliable test:
/// APFS, HFS+, NTFS and ext4 with `casefold` all answer differently, and none
/// advertise it anywhere portable.
fn case_insensitive_here() -> Result<bool, String> {
    let dir = workspace_root()?.join("target").join("case-probe");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let lower = dir.join("probe");
    let upper = dir.join("PROBE");
    let _ = fs::remove_file(&upper);
    fs::write(&lower, b"").map_err(|e| format!("{}: {e}", lower.display()))?;
    let insensitive = upper.exists();
    let _ = fs::remove_dir_all(&dir);
    Ok(insensitive)
}

// ---------------------------------------------------------------------------
// builder

/// The builder image. One tag, rebuilt in place: the Containerfile is the
/// version, and `builder build` is cheap when nothing in it changed.
const BUILDER_IMAGE: &str = "hideos-builder:dev";

/// Where builds happen. A named volume lives on the container runtime's own
/// Linux filesystem, which is case-sensitive and fast, unlike a bind mount of
/// a macOS checkout, which is neither.
const WORK_VOLUME: &str = "hideos-work";

/// Crates downloaded by cargo inside the builder, kept across runs.
const REGISTRY_VOLUME: &str = "hideos-cargo-registry";

fn builder(args: &[String]) -> Result<(), String> {
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    let root = workspace_root()?;

    match args.first().map(String::as_str) {
        Some("build") if runtime == INSIDE => {
            Err("the builder is built from outside of it".to_owned())
        }
        Some("build") => {
            let context = root.join("tools").join("builder");
            run(Command::new(&runtime)
                .arg("build")
                .args(["--tag", BUILDER_IMAGE])
                .arg("--file")
                .arg(context.join("Containerfile"))
                .arg(&context))
        }
        Some("shell") => run(builder_command(&runtime, &root, true).arg("bash")),
        Some("run") => {
            let command = match args.get(1).map(String::as_str) {
                Some("--") => args.get(2..).unwrap_or_default(),
                _ => args.get(1..).unwrap_or_default(),
            };
            if command.is_empty() {
                return Err("usage: cargo xtask builder run -- CMD [ARG...]".to_owned());
            }
            run(builder_command(&runtime, &root, false).args(command))
        }
        _ => Err("usage: cargo xtask builder build|shell|run -- CMD [ARG...]".to_owned()),
    }
}

/// `HIDEOS_CONTAINER=none`: this is the builder already, and what would run
/// in one runs here. For a host xtask does not run on, Windows: the builder
/// is started there by hand, with the mounts `builder_command` gives it, and
/// has QEMU for the tests.
const INSIDE: &str = "none";

/// With `HIDEOS_CONTAINER=none`, that this looks like the builder. Its paths
/// are written into what xtask runs, and hideforge would otherwise hash the
/// `host` recipes without a builder and build all of them again.
fn check_inside() -> Result<(), String> {
    if env::var("HIDEOS_CONTAINER").as_deref() != Ok(INSIDE) {
        return Ok(());
    }
    if workspace_root()? != Path::new("/src") || !Path::new("/work").is_dir() {
        return Err(
            "HIDEOS_CONTAINER=none is for inside the builder: the checkout at /src and the \
             work volume at /work"
                .to_owned(),
        );
    }
    if env::var("HIDEFORGE_HOST_ID").map_or(true, |id| id.is_empty()) {
        return Err(
            "HIDEOS_CONTAINER=none needs HIDEFORGE_HOST_ID, the ID of the builder's image: \
             `docker image inspect --format {{.Id}} hideos-builder:dev`"
                .to_owned(),
        );
    }
    Ok(())
}

/// Runs its arguments, then gives `target/` the checkout's owner.
const HAND_BACK: &str = "\"$@\"; status=$?; \
    chown -R \"$(stat -c %u:%g /src)\" /src/target 2>/dev/null; exit $status";

fn builder_command(runtime: &str, root: &Path, interactive: bool) -> Command {
    if runtime == INSIDE {
        let mut command = Command::new("env");
        command
            .args(["CARGO_TARGET_DIR=/work/target", "HIDEFORGE_WORK=/work"])
            .current_dir(root);
        return command;
    }
    let mut command = Command::new(runtime);
    command.args(["run", "--rm"]);
    if interactive {
        command.arg("-it");
    }
    command
        .arg("--volume")
        .arg(format!("{}:/src", root.display()))
        .args(["--volume", &format!("{WORK_VOLUME}:/work")])
        .args([
            "--volume",
            &format!("{REGISTRY_VOLUME}:/usr/local/cargo/registry"),
        ])
        // Build output goes to the volume, not into the checkout's `target/`,
        // which on macOS is a case-insensitive bind mount and much slower.
        .args(["--env", "CARGO_TARGET_DIR=/work/target"])
        .args(["--env", "HIDEFORGE_WORK=/work"])
        .args(["--workdir", "/src"])
        // hideforge's sandbox creates namespaces and mounts overlays. The
        // builder is the isolation boundary from the host; inside it,
        // namespaces are for hermeticity, and they need the privilege.
        .arg("--privileged");
    // Host-environment recipes hash the builder they ran in.
    // HIDEFORGE_HOST_ID from the environment wins: the same builder image
    // has another ID on a Docker that stores images another way —
    // containerd's store names an image by its manifest, which `docker
    // save` and `docker load` rewrite — so a machine given a copy of
    // another's build cache, and its builder image, names the ID that cache
    // was built with. Only for that image: a rebuilt builder is a new ID.
    if let Some(id) = env::var("HIDEFORGE_HOST_ID")
        .ok()
        .filter(|id| !id.is_empty())
        .or_else(|| builder_image_id(runtime))
    {
        command.args(["--env", &format!("HIDEFORGE_HOST_ID={id}")]);
    }
    // Where hideforge keeps finished outputs, when it is told to: see its
    // `remote`. The registry's credentials are a path inside the builder.
    for name in [
        "HIDEFORGE_REMOTE",
        "HIDEFORGE_REMOTE_PUSH",
        "REGISTRY_AUTH_FILE",
    ] {
        if env::var_os(name).is_some() {
            command.args(["--env", name]);
        }
    }
    // KVM, where the host has it. Docker Desktop on macOS never does: QEMU
    // inside the builder runs on TCG there, and `firmware-smoke` on the host
    // is the faster path.
    if Path::new("/dev/kvm").exists() {
        command.args(["--device", "/dev/kvm"]);
    }
    // On a Linux host the bind mount keeps the builder's root as the owner
    // of what it writes, and the tests then cannot add their disks beside
    // an image they did not create. Docker Desktop maps ownership itself.
    // So the command runs under a shell that, whatever it exits with, hands
    // `target/` back to whoever owns the checkout — asked inside, where a
    // runtime without root, hideCore or rootless Docker, has the person as
    // root: their own ID there is somebody else's outside.
    let hand_back = cfg!(target_os = "linux");
    if hand_back {
        command.args(["--entrypoint", "sh"]);
    }
    command.arg(BUILDER_IMAGE);
    if hand_back {
        command.args(["-c", HAND_BACK, "sh"]);
    }
    command
}

fn builder_image_id(runtime: &str) -> Option<String> {
    let output = Command::new(runtime)
        .args(["image", "inspect", "--format", "{{.Id}}", BUILDER_IMAGE])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let id = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !id.is_empty()).then_some(id)
}

/// `$HIDEOS_CONTAINER`, then docker, then podman. `none` is `INSIDE`.
fn container_runtime() -> Option<String> {
    if let Ok(runtime) = env::var("HIDEOS_CONTAINER") {
        return Some(runtime);
    }
    ["docker", "podman"]
        .into_iter()
        .find(|runtime| on_path(runtime))
        .map(str::to_owned)
}

fn daemon_reachable(runtime: &str) -> bool {
    Command::new(runtime)
        .arg("info")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// `cargo xtask forge -- build NAME`: hideforge, built in release mode inside
/// the builder and run there. Release because it hashes and walks trees of
/// tens of thousands of files, and a debug build makes that the slow part.
fn forge(args: &[String]) -> Result<(), String> {
    let args = match args.first().map(String::as_str) {
        Some("--") => args.get(1..).unwrap_or_default(),
        _ => args,
    };
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    let root = workspace_root()?;
    run(builder_command(&runtime, &root, false)
        .args([
            "cargo",
            "run",
            "--quiet",
            "--release",
            "--package",
            "hideforge",
            "--",
        ])
        .args(args))
}

/// Builds the fixtures in `crates/hideforge/tests/recipes` in a scratch work
/// directory and checks each guarantee the sandbox makes. The fixtures check
/// isolation from the inside, and fail their own build if any check fails;
/// this checks the outcomes from the outside.
fn forge_selftest() -> Result<(), String> {
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    let root = workspace_root()?;
    let script = r#"
set -u
W=/work/selftest
rm -rf "$W"
# Its own target directory, so a self-test never rebuilds the hideforge a
# real build in another container is running.
export CARGO_TARGET_DIR=/work/target-selftest
F="cargo run --quiet --release --package hideforge -- --recipes crates/hideforge/tests/recipes --work $W"
fail() { echo "FAIL: $*"; exit 1; }

$F build stage1-target || fail "the host and target fixtures should build"
out=$(ls -d $W/store/*-stage1-target-1)
# usr/bin is there, empty: overlay copied the directory up when ls was
# deleted from it, and the whiteout recording that is dropped.
listing=$(cd "$out" && find . -mindepth 1 | sort | tr '\n' ' ')
[ "$listing" = "./usr ./usr/bin ./usr/lib ./usr/lib/marker ./usr/lib/replaced ./usr/lib/replaced/new ./usr/share ./usr/share/selftest ./usr/share/selftest/result " ] \
    || fail "stage1-target's output should be exactly what it made: $listing"
[ "$(cat "$out/usr/lib/marker")" = "replaced in stage 1" ] || fail "stage 1 should replace stage 0's file"
echo "ok    host build: no network, read-only builder, hidden /work and /src"
echo "ok    target build: pivoted root, inputs visible, builder gone"
echo "ok    output is exactly what the build created"
echo "ok    a later stage replaces and deletes an earlier stage's files"

$F build stage1-target | grep cached >/dev/null || fail "a second build should be cached"
echo "ok    unchanged inputs are not rebuilt"

$F build stage1-replaces 2>&1 | grep -q "replaced inherited /usr/lib/stage1-marker" \
    || fail "replacing a same-stage file should be refused, naming it"
echo "ok    replacing a file from the same stage is refused"

$F build stage1-fails 2>&1 | grep -q "exit status: 3" || fail "the script's exit status should be reported"
ls -d $W/store/*-stage1-fails-1 >/dev/null 2>&1 && fail "a failed build should leave no store path"
echo "ok    a failed build reports its status and leaves no store path"

export HIDEFORGE_REMOTE=oci:$W/published
other="$F --work $W/other"
rm -rf $W/store
HIDEFORGE_REMOTE_PUSH=1 $F build stage1-target >/dev/null || fail "building and publishing should work"
$other build stage1-target | grep "0 to build, 1 to download" >/dev/null \
    || fail "a published output should be downloaded, and nothing it was built from"
tree() { (cd $1/store/*-stage1-target-1 && find . -printf '%p %m %U %G %T@ %l\n' | sort && find . -type f | sort | xargs sha256sum); }
[ "$(tree $W)" = "$(tree $W/other)" ] || fail "a downloaded output should be the published one"
echo "ok    a published output is taken instead of built, without its inputs"
HIDEFORGE_REMOTE=docker://localhost:1/none $F --work $W/third build stage1-target >/dev/null 2>&1 \
    && fail "a registry that does not answer should stop the build"
[ -z "$(ls -A $W/third/store 2>/dev/null)" ] || fail "nothing should be built without the registry's answer"
echo "ok    a registry that does not answer stops the build"
unset HIDEFORGE_REMOTE

[ -z "$(ls -A $W/build 2>/dev/null)" ] || fail "build directories left behind: $(ls $W/build)"
echo "ok    no build directories left behind"
"#;
    run(builder_command(&runtime, &root, false).args(["bash", "-c", script]))
}

// ---------------------------------------------------------------------------
// image and boot

/// An edition of hideOS. See ARCHITECTURE.md, "Editions".
#[derive(Clone, Copy, PartialEq, Eq)]
struct Edition {
    /// The image recipe, and the name of its directory in target/images.
    name: &'static str,
    /// Whether it also boots from RAM. Minimal does, and has to: it is what
    /// `install` boots to run the installer. Workstation is too big to be
    /// worth it; it boots from its disk.
    ram: bool,
    /// Guest memory.
    memory: &'static str,
}

const MINIMAL: Edition = Edition {
    name: "minimal",
    ram: true,
    memory: "2048",
};

const EDITIONS: &[Edition] = &[
    MINIMAL,
    Edition {
        name: "workstation",
        ram: false,
        memory: "4096",
    },
];

fn find_edition(args: &[String]) -> Result<Edition, String> {
    let wanted = flag(args, "--edition")?.unwrap_or(MINIMAL.name);
    EDITIONS
        .iter()
        .find(|e| e.name == wanted)
        .copied()
        .ok_or_else(|| {
            let known: Vec<&str> = EDITIONS.iter().map(|e| e.name).collect();
            format!("unknown --edition `{wanted}`; known: {}", known.join(", "))
        })
}

/// Where `image` puts an edition's files for an architecture: in the
/// checkout, so QEMU on the host can read them. A few large files, so the
/// case-insensitivity that rules out building here does not matter.
fn image_dir(edition: Edition, arch: Arch) -> Result<PathBuf, String> {
    Ok(workspace_root()?
        .join("target")
        .join("images")
        .join(format!("{}-{}", edition.name, arch.name)))
}

fn image(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let edition = find_edition(args)?;
    let version = match flag(args, "--image-version")? {
        Some(v) => v
            .parse()
            .map_err(|_| format!("--image-version `{v}` is not a whole number"))?,
        None => image_version()?,
    };
    build_image(arch, edition, version, "", None)
}

/// The version an image built from this checkout gets: the number of
/// commits behind it, which only goes up along main. Not a build counter:
/// two builds of the same commit are the same version, and, being the same
/// inputs, the same image.
fn image_version() -> Result<u64, String> {
    let out = Command::new("git")
        .args(["rev-list", "--count", "HEAD"])
        .current_dir(workspace_root()?)
        .output()
        .map_err(|e| format!("running git: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .map_err(|_| "git rev-list --count HEAD gave no number".to_owned())
}

/// Builds `edition` with `version` into target/images/EDITION-ARCH, or a
/// subdirectory of it named `sub`.
fn build_image(
    arch: Arch,
    edition: Edition,
    version: u64,
    sub: &str,
    cmdline: Option<&str>,
) -> Result<(), String> {
    build_image_signed(arch, edition, version, sub, cmdline, DEV_KEYS)
}

/// `build_image`, signed with the keys in `keys`, a directory in the
/// builder: hideOS's own development keys for `secureboot-test`.
fn build_image_signed(
    arch: Arch,
    edition: Edition,
    version: u64,
    sub: &str,
    cmdline: Option<&str>,
    keys: &str,
) -> Result<(), String> {
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    let root = workspace_root()?;
    let mut output = format!("/src/target/images/{}-{}", edition.name, arch.name);
    if !sub.is_empty() {
        output = format!("{output}/{sub}");
    }
    let version = version.to_string();
    // The serial console last, so that it is /dev/console and the tests
    // can read and type: production images keep the screen there.
    let cmdline = match cmdline {
        Some(extra) => format!("console={} {extra}", arch.console),
        None => format!("console={}", arch.console),
    };
    run(builder_command(&runtime, &root, false).args(["sh", "-c", DEV_KEYS_SCRIPT]))?;
    run(builder_command(&runtime, &root, false)
        .args([
            "cargo",
            "run",
            "--quiet",
            "--release",
            "--package",
            "hideforge",
            "--",
        ])
        .args([
            "--arch",
            arch.name,
            "image",
            edition.name,
            "--kernel",
            "linux",
        ])
        .args(["--payload", "--initrd", "hidestage", "--sign", keys])
        .args(["--boot-manager", "hideboot"])
        // Early microcode: x86 only, where the kernel reads it.
        .args(if arch.name == "x86_64" {
            &["--microcode", "microcode"][..]
        } else {
            &[][..]
        })
        .args(["--image-version", &version])
        .args(["--cmdline", &cmdline])
        // Minimal, which runs from memory, is also the installer.
        .args(if edition.ram {
            &["--installer"][..]
        } else {
            &["--no-initramfs"][..]
        })
        .args(["--output", &output]))
}

/// What the hideOS banner unit prints once oxinit has started it: proof that
/// the kernel booted, oxinit is PID 1, read its units, and ran a program on
/// the glibc userspace.
const BOOT_MARKER: &str = "hideOS: booted on";

/// The QEMU every boot starts from: the architecture's machine, the best
/// accelerator, no network, and `-no-reboot`, so that a guest rebooting —
/// after a panic, or hidestage giving up — ends the run instead of looping.
fn qemu(arch: Arch, edition: Edition) -> Command {
    qemu_with(arch, edition, false)
}

/// `qemu`, without macOS's hypervisor when `no_hvf`: for firmware that
/// needs System Management Mode — x86 Secure Boot keeps its variable store
/// there, and hvf has none — and for a machine with an emulated TPM, whose
/// firmware stalls under hvf before it prints a line. The guest then runs
/// on QEMU's own CPU emulation, slower; KVM has neither problem.
fn qemu_with(arch: Arch, edition: Edition, no_hvf: bool) -> Command {
    let mut command = Command::new(arch.qemu);
    // A watchdog, which hidestage arms: a guest that hangs resets, and
    // -no-reboot turns the reset into QEMU exiting, as for a panic.
    command.args(["-device", "i6300esb"]);
    if arch.name == "x86_64" {
        // Suspend to RAM, which q35 hides by default.
        command.args(["-global", "ICH9-LPC.disable_s3=0"]);
    }
    let accels: Vec<&str> = accelerators(arch)
        .into_iter()
        .filter(|a| !(no_hvf && *a == "hvf"))
        .collect();
    for accel in &accels {
        command.args(["-accel", accel]);
    }
    command.args(arch.machine);
    // An emulated aarch64 CPU signs pointers with the architecture's own
    // cipher unless told not to, and the kernel does it in every function:
    // a boot in 4.9 s instead of 8.6 s. QEMU's emulation alone has the
    // property, and refuses it with KVM or hvf.
    if arch.name == "aarch64" && accels == ["tcg"] {
        command.args(["-cpu", "max,pauth-impdef=on"]);
    }
    command.args([
        "-m",
        edition.memory,
        "-smp",
        "2",
        "-no-reboot",
        // QEMU's user-mode network: DHCP and DNS from QEMU itself, and
        // the host's connection behind them. What NetworkManager meets on
        // a wired port.
        "-nic",
        "user,model=virtio-net-pci",
    ]);
    command
}

/// The image's kernel and initramfs, checked to exist.
fn ram_image(arch: Arch, dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let kernel = dir.join("vmlinuz");
    let initrd = dir.join("initramfs.cpio");
    if !kernel.is_file() || !initrd.is_file() {
        return Err(format!(
            "no image in {}; run `cargo xtask image --arch {}` first",
            dir.display(),
            arch.name
        ));
    }
    Ok((kernel, initrd))
}

/// The account on disks `install` makes, with itself as the password. A
/// development disk, for QEMU: the greeter needs someone to log in as, and
/// a test needs to know the password. An installed machine gets the
/// account its owner chooses.
const DEV_USER: &str = "hide";

/// How big `install` makes the disk. Sparse, so it costs what is written.
const DISK_SIZE: u64 = 16 << 30;
/// What `hide install` prints when it is done.
const INSTALL_MARKER: &str = "hide install: installed";
const INSTALL_FAILED: &str = "hide install: FAILED";

/// Makes `disk.raw` the way hideOS is installed on a machine: boots the
/// Minimal image from RAM with `hide install` as PID 1, the payload as one
/// virtio disk and the empty disk as the other. See ARCHITECTURE.md, "Disk
/// images are installed, not assembled": the builder's kernel cannot enable
/// fs-verity, a hideOS kernel can.
fn install(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let edition = find_edition(args)?;
    let disk = image_dir(edition, arch)?.join("disk.raw");
    install_disk(arch, edition, &disk)
}

/// Installs `edition` on a new disk image at `disk`.
fn install_disk(arch: Arch, edition: Edition, disk: &Path) -> Result<(), String> {
    install_disk_with(arch, edition, disk, "")
}

/// A new disk is a new machine: its firmware starts with the template's
/// variables, not with what the last test's boots left.
fn fresh_firmware_variables(dir: &Path) {
    for name in ["efivars.fd", "efivars-secure.fd"] {
        let _ = fs::remove_file(dir.join(name));
    }
}

/// `install_disk`, with more arguments for `hide install`.
fn install_disk_with(arch: Arch, edition: Edition, disk: &Path, extra: &str) -> Result<(), String> {
    let dir = image_dir(edition, arch)?;
    install_payload(arch, edition, &dir, disk, extra)
}

/// `install_disk_with`, from the payload in `dir`.
fn install_payload(
    arch: Arch,
    edition: Edition,
    dir: &Path,
    disk: &Path,
    extra: &str,
) -> Result<(), String> {
    let user = format!("--user {DEV_USER} --password {DEV_USER} {extra}");
    install_payload_as(arch, edition, dir, disk, &user)
}

/// `install_payload` with every argument for `hide install` given: with
/// no `--user`, the disk is one first-boot setup has yet to set up.
fn install_payload_as(
    arch: Arch,
    edition: Edition,
    dir: &Path,
    disk: &Path,
    arguments: &str,
) -> Result<(), String> {
    install_payload_with(arch, edition, dir, disk, arguments, None)
}

/// `install_payload_as`, with `third` as the installing machine's third
/// disk, vdc: what the installer medium's other partitions are to it.
fn install_payload_with(
    arch: Arch,
    edition: Edition,
    dir: &Path,
    disk: &Path,
    arguments: &str,
    third: Option<&Path>,
) -> Result<(), String> {
    let dir = dir.to_path_buf();
    // Every edition is installed by Minimal, as on a real machine.
    let (kernel, initrd) = ram_image(arch, &image_dir(MINIMAL, arch)?)?;
    let payload = dir.join("payload.tar");
    if !payload.is_file() {
        return Err(format!(
            "no payload in {}; run `cargo xtask image --arch {} --edition {}` first",
            dir.display(),
            arch.name,
            edition.name
        ));
    }
    let _ = fs::remove_file(disk);
    fs::File::create(disk)
        .and_then(|f| f.set_len(DISK_SIZE))
        .map_err(|e| format!("creating {}: {e}", disk.display()))?;
    fresh_firmware_variables(&image_dir(MINIMAL, arch)?);
    if edition.name != MINIMAL.name {
        fresh_firmware_variables(&dir);
    }

    let log = dir.join("install.log");
    let _ = fs::remove_file(&log);
    let mut command = qemu(arch, MINIMAL);
    command
        .arg("-kernel")
        .arg(&kernel)
        .arg("-initrd")
        .arg(&initrd)
        // Everything after `--` is the init's argv. Drives are numbered in
        // the order they are given: the disk is vda, the payload vdb.
        .arg("-append")
        .arg(format!(
            "console={} rdinit=/usr/bin/hide panic=-1 -- \
             install --payload /dev/vdb --disk /dev/vda --poweroff {arguments}",
            arch.console
        ))
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .arg("-drive")
        .arg(format!(
            "if=virtio,format=raw,readonly=on,file={}",
            payload.display()
        ));
    if let Some(third) = third {
        command.arg("-drive").arg(format!(
            "if=virtio,format=raw,readonly=on,file={}",
            third.display()
        ));
    }
    println!(
        "installing hideOS {} {} on {}",
        edition.name,
        arch.name,
        disk.display()
    );
    let serial = run_headless(
        command,
        &log,
        Duration::from_secs(900),
        &[INSTALL_MARKER, INSTALL_FAILED],
    )?;
    for line in serial.lines().filter(|l| l.contains("hide install:")) {
        println!("  {}", line.trim());
    }
    if serial.contains(INSTALL_MARKER) {
        Ok(())
    } else {
        Err(format!(
            "the install failed; serial log in {}",
            log.display()
        ))
    }
}

/// Runs QEMU with no display and the serial console in `log`, until the
/// guest exits, a line containing one of `stop_at` appears, or `timeout`.
/// Returns what the serial console printed.
fn run_headless(
    mut command: Command,
    log: &Path,
    timeout: Duration,
    stop_at: &[&str],
) -> Result<String, String> {
    command
        .args(["-display", "none", "-monitor", "none"])
        .arg("-serial")
        .arg(format!("file:{}", log.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let started = Instant::now();
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start QEMU: {e}"))?;
    let read = || {
        fs::read(log)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
    };
    let outcome = loop {
        let serial = without_kernel_messages(&read());
        if stop_at.iter().any(|m| serial.contains(m)) {
            // Give a powering-off guest a moment to finish on its own.
            thread::sleep(Duration::from_secs(2));
            break Ok(());
        }
        if let Ok(Some(_)) = child.try_wait() {
            break Ok(());
        }
        if started.elapsed() > timeout {
            break Err(format!(
                "nothing after {}s; serial log in {}",
                timeout.as_secs(),
                log.display()
            ));
        }
        thread::sleep(Duration::from_millis(200));
    };
    let _ = child.kill();
    let _ = child.wait();
    outcome.map(|()| without_kernel_messages(&read()))
}

/// The serial console without the kernel's own messages. They are written
/// whenever the kernel has something to say, including into the middle of a
/// line a program is printing, which would hide that line from a search.
fn without_kernel_messages(serial: &str) -> String {
    let mut out = String::with_capacity(serial.len());
    let mut rest = serial;
    while let Some(start) = rest.find('[') {
        let (before, from) = rest.split_at(start);
        out.push_str(before);
        // "[   12.345678] ...\n"
        let stamp = from.find(']').and_then(|end| from.get(1..end)).filter(|t| {
            let t = t.trim_start();
            !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.') && t.contains('.')
        });
        match stamp {
            Some(_) => {
                rest = match from.find('\n') {
                    Some(newline) => from.get(newline + 1..).unwrap_or(""),
                    None => "",
                };
            }
            None => {
                out.push('[');
                rest = from.get(1..).unwrap_or("");
            }
        }
    }
    out.push_str(rest);
    out
}

/// A writable copy of the firmware's variable store, and the two pflash
/// drives that give QEMU the firmware.
/// QEMU with UEFI firmware, to boot a disk. With `secure_boot`, the
/// firmware enforces signatures with the development key enrolled.
fn disk_qemu(
    arch: Arch,
    edition: Edition,
    dir: &Path,
    secure_boot: bool,
) -> Result<Command, String> {
    let secure = if secure_boot {
        Some(
            secure_firmware(arch)?
                .ok_or_else(|| format!("no Secure Boot firmware for {} yet", arch.name))?,
        )
    } else {
        None
    };
    let mut command = qemu_with(arch, edition, secure.is_some());
    uefi_firmware(arch, &mut command, dir, secure)?;
    Ok(command)
}

fn uefi_firmware(
    arch: Arch,
    command: &mut Command,
    dir: &Path,
    secure: Option<(PathBuf, PathBuf)>,
) -> Result<(), String> {
    let secure_boot = secure.is_some();
    let (code, vars_template) = match secure {
        Some(firmware) => {
            // Secure Boot on x86 is enforced from SMM, where the variable
            // store is out of the OS's reach.
            command
                .args(["-machine", "smm=on"])
                .args(["-global", "driver=cfi.pflash01,property=secure,value=on"]);
            firmware
        }
        None => find_firmware(arch).ok_or_else(|| {
            format!(
                "no {} UEFI firmware found; `cargo xtask doctor` says where it was looked for",
                arch.name
            )
        })?,
    };
    // The machine's NVRAM: kept from boot to boot, as a real one keeps it —
    // hibernation and the boot loader leave variables for the next boot.
    // One per firmware, and a fresh one for each installed disk; see
    // `fresh_firmware_variables`.
    let vars = dir.join(if secure_boot {
        "efivars-secure.fd"
    } else {
        "efivars.fd"
    });
    if !vars.exists() {
        fs::copy(&vars_template, &vars).map_err(|e| format!("copying the variable store: {e}"))?;
    }
    command
        .arg("-drive")
        .arg(format!(
            "if=pflash,format=raw,unit=0,readonly=on,file={}",
            code.display()
        ))
        .arg("-drive")
        .arg(format!(
            "if=pflash,format=raw,unit=1,file={}",
            vars.display()
        ));
    Ok(())
}

/// Firmware with Secure Boot on and the development key enrolled: Debian's
/// "snakeoil" OVMF, whose key — private half included, so that anyone can
/// sign for it — is the one `image` signs with. Copied out of the builder
/// once. It proves the mechanism, not ownership: see ARCHITECTURE.md,
/// "Security". `None` where there is none yet (aarch64).
fn secure_firmware(arch: Arch) -> Result<Option<(PathBuf, PathBuf)>, String> {
    if arch.name != "x86_64" {
        return Ok(None);
    }
    let root = workspace_root()?;
    let dir = root.join("target").join("firmware");
    let code = dir.join("OVMF_CODE_4M.secboot.fd");
    let vars = dir.join("OVMF_VARS_4M.snakeoil.fd");
    if !code.is_file() || !vars.is_file() {
        let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
        run(builder_command(&runtime, &root, false).args([
            "sh",
            "-c",
            "mkdir -p /src/target/firmware && cp /usr/share/OVMF/OVMF_CODE_4M.secboot.fd \
             /usr/share/OVMF/OVMF_VARS_4M.snakeoil.fd /src/target/firmware/",
        ]))?;
    }
    Ok(Some((code, vars)))
}

/// Where the development signing key lives in the work volume, and how it
/// is made: the snakeoil key, with the passphrase Debian publishes removed
/// so sbsign can use it unattended.
const DEV_KEYS: &str = "/work/keys/dev";
const DEV_KEYS_SCRIPT: &str = "test -f /work/keys/dev/db.key || { \
    mkdir -p /work/keys/dev && \
    openssl rsa -in /usr/share/ovmf/PkKek-1-snakeoil.key -passin pass:snakeoil \
        -out /work/keys/dev/db.key 2>/dev/null && \
    cp /usr/share/ovmf/PkKek-1-snakeoil.pem /work/keys/dev/db.crt; }";

fn boot(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let edition = find_edition(args)?;
    let test = args.iter().any(|a| a == "--test");
    let secure_boot = args.iter().any(|a| a == "--secure-boot");
    let from_disk = args.iter().any(|a| a == "--disk") || !edition.ram || secure_boot;
    let dir = image_dir(edition, arch)?;

    let mut command = if from_disk {
        disk_qemu(arch, edition, &dir, secure_boot)?
    } else {
        qemu(arch, edition)
    };
    if from_disk {
        // The real chain: firmware, systemd-boot, the UKI, hidestage
        // checking the seal, oxinit.
        let disk = dir.join("disk.raw");
        if !disk.is_file() {
            return Err(format!(
                "no disk in {}; run `cargo xtask install --arch {} --edition {}` first",
                dir.display(),
                arch.name,
                edition.name
            ));
        }
        command
            .arg("-drive")
            .arg(format!("if=virtio,format=raw,file={}", disk.display()));
        if !edition.ram && !test {
            // The desktop: a GPU without 3D, which Mesa drives with
            // llvmpipe, and a tablet, so the pointer follows the host's.
            command.args(DESKTOP_DEVICES).args(["-serial", "stdio"]);
            println!(
                "booting hideOS {} {} in a window; the serial console is here",
                edition.name, arch.name
            );
            return run(&mut command);
        }
    } else {
        let (kernel, initrd) = ram_image(arch, &dir)?;
        command
            .arg("-kernel")
            .arg(&kernel)
            .arg("-initrd")
            .arg(&initrd)
            // rdinit, not init: in an initramfs the kernel runs rdinit, and
            // the default /init does not exist in a hideOS root. panic=-1:
            // reboot at once on a panic, which -no-reboot turns into QEMU
            // exiting, so a failed boot ends instead of hanging.
            .arg("-append")
            .arg(format!(
                "console={} rdinit=/usr/bin/oxinit panic=-1",
                arch.console
            ));
    }

    if !test {
        println!(
            "booting hideOS {} {} (quit QEMU with Ctrl-A X)",
            edition.name, arch.name
        );
        command.arg("-nographic");
        return run(&mut command);
    }

    let log = dir.join("serial.log");
    let _ = fs::remove_file(&log);
    let from = if from_disk { "disk" } else { "RAM" };
    println!(
        "booting hideOS {} from {from} (timeout {}s)",
        arch.name,
        arch.timeout.as_secs()
    );
    let started = Instant::now();
    let serial = run_headless(command, &log, arch.timeout, &[BOOT_MARKER])?;
    match serial.lines().find(|l| l.contains(BOOT_MARKER)) {
        Some(line) => {
            println!(
                "{}: {} in {:.1}s",
                arch.name,
                line.trim(),
                started.elapsed().as_secs_f64()
            );
            Ok(())
        }
        None => Err(format!(
            "{}: no banner; serial log in {}",
            arch.name,
            log.display()
        )),
    }
}

// ---------------------------------------------------------------------------
// seal-test

/// A guest whose serial console is this process's to read and type at.
struct Guest {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    output: std::sync::Arc<std::sync::Mutex<String>>,
    /// The software TPM this guest has, stopped with it.
    tpm: Option<Swtpm>,
}

/// A software TPM for one boot, its state in a directory, so that the next
/// boot with the same directory meets the same TPM: the same seeds, so the
/// same storage key. swtpm runs on the host — QEMU takes the TPM's data
/// channel as a descriptor over a Unix socket.
struct Swtpm {
    child: std::process::Child,
    socket: PathBuf,
}

impl Swtpm {
    fn start(state: &Path) -> Result<Swtpm, String> {
        fs::create_dir_all(state).map_err(|e| format!("creating {}: {e}", state.display()))?;
        // macOS limits a socket's path to 104 bytes; the image directory
        // may be longer, and may have spaces.
        let socket = env::temp_dir().join(format!("hideos-swtpm-{}.sock", std::process::id()));
        let _ = fs::remove_file(&socket);
        let child = Command::new("swtpm")
            .args(["socket", "--tpm2", "--flags", "startup-clear", "--tpmstate"])
            .arg(format!("dir={}", state.display()))
            .arg("--ctrl")
            .arg(format!("type=unixio,path={}", socket.display()))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not start swtpm (brew install swtpm): {e}"))?;
        let started = Instant::now();
        while !socket.exists() {
            if started.elapsed() > Duration::from_secs(10) {
                return Err("swtpm did not open its socket".into());
            }
            thread::sleep(Duration::from_millis(50));
        }
        Ok(Swtpm { child, socket })
    }

    fn attach(&self, arch: Arch, command: &mut Command) {
        // On x86 the TPM is on the ISA bus; `virt` has it on its own.
        let device = match arch.name {
            "aarch64" => "tpm-tis-device,tpmdev=tpm0",
            _ => "tpm-tis,tpmdev=tpm0",
        };
        command
            .arg("-chardev")
            .arg(format!("socket,id=chrtpm,path={}", self.socket.display()))
            .args(["-tpmdev", "emulator,id=tpm0,chardev=chrtpm"])
            .args(["-device", device]);
    }
}

impl Drop for Swtpm {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(&self.socket);
    }
}

impl Guest {
    /// The disk, through firmware that enforces Secure Boot.
    fn boot(arch: Arch, dir: &Path, disk: &Path) -> Result<Guest, String> {
        Guest::boot_with(arch, dir, disk, true, None)
    }

    /// The disk, with a software TPM whose state is in `tpm` when given.
    fn boot_tpm(
        arch: Arch,
        dir: &Path,
        disk: &Path,
        secure_boot: bool,
        tpm: Option<&Path>,
    ) -> Result<Guest, String> {
        let mut command = if tpm.is_some() && !secure_boot {
            let mut command = qemu_with(arch, MINIMAL, true);
            uefi_firmware(arch, &mut command, dir, None)?;
            command
        } else {
            disk_qemu(arch, MINIMAL, dir, secure_boot)?
        };
        command
            .arg("-drive")
            .arg(format!("if=virtio,format=raw,file={}", disk.display()));
        let swtpm = tpm.map(Swtpm::start).transpose()?;
        if let Some(swtpm) = &swtpm {
            swtpm.attach(arch, &mut command);
        }
        let mut guest = Guest::spawn(arch, command)?;
        guest.tpm = swtpm;
        Ok(guest)
    }

    /// The disk, with or without Secure Boot, and optionally a second disk,
    /// read-only, as /dev/vdb.
    fn boot_with(
        arch: Arch,
        dir: &Path,
        disk: &Path,
        secure_boot: bool,
        second: Option<&Path>,
    ) -> Result<Guest, String> {
        let mut command = disk_qemu(arch, MINIMAL, dir, secure_boot)?;
        command
            .arg("-drive")
            .arg(format!("if=virtio,format=raw,file={}", disk.display()));
        if let Some(second) = second {
            command.arg("-drive").arg(format!(
                "if=virtio,format=raw,readonly=on,file={}",
                second.display()
            ));
        }
        Guest::spawn(arch, command)
    }

    /// Whether QEMU has exited: the guest powered off, or rebooted, which
    /// `-no-reboot` turns into an exit.
    fn exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    /// Minimal from RAM, with the disk attached as /dev/vda and nothing on
    /// it running: what an attacker with the disk in another machine has.
    fn boot_beside(arch: Arch, disk: &Path) -> Result<Guest, String> {
        let (kernel, initrd) = ram_image(arch, &image_dir(MINIMAL, arch)?)?;
        let mut command = qemu(arch, MINIMAL);
        command
            .arg("-kernel")
            .arg(kernel)
            .arg("-initrd")
            .arg(initrd)
            .arg("-append")
            .arg(format!(
                "console={} rdinit=/usr/bin/oxinit panic=-1",
                arch.console
            ))
            .arg("-drive")
            .arg(format!("if=virtio,format=raw,file={}", disk.display()));
        Guest::spawn(arch, command)
    }

    fn spawn(arch: Arch, mut command: Command) -> Result<Guest, String> {
        command
            .args(["-display", "none", "-monitor", "none", "-serial", "stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|e| format!("could not start {}: {e}", arch.qemu))?;
        let stdin = child.stdin.take().ok_or("QEMU's stdin")?;
        let mut stdout = child.stdout.take().ok_or("QEMU's stdout")?;
        let output = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let sink = std::sync::Arc::clone(&output);
        // The console as it comes, also in a file: a test waiting for a
        // line that never comes says nothing until it gives up, and this is
        // where to look meanwhile. Every guest of one run in one file.
        let mut tee = workspace_root().ok().and_then(|root| {
            let logs = root.join("target").join("logs");
            fs::create_dir_all(&logs).ok()?;
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs.join(format!("console-{}.log", process::id())))
                .ok()
        });
        thread::spawn(move || {
            use std::io::{Read, Write};
            let mut buffer = [0u8; 4096];
            while let Ok(n) = stdout.read(&mut buffer) {
                if n == 0 {
                    break;
                }
                if let Some(bytes) = buffer.get(..n) {
                    if let Some(file) = tee.as_mut() {
                        let _ = file.write_all(bytes);
                    }
                    if let Ok(mut text) = sink.lock() {
                        text.push_str(&String::from_utf8_lossy(bytes));
                    }
                }
            }
        });
        Ok(Guest {
            child,
            stdin,
            output,
            tpm: None,
        })
    }

    fn output(&self) -> String {
        self.output.lock().map(|t| t.clone()).unwrap_or_default()
    }

    /// Waits for `text` on the console, kernel messages aside.
    fn wait_for(&self, text: &str, timeout: Duration) -> bool {
        let started = Instant::now();
        while started.elapsed() < timeout {
            if without_kernel_messages(&self.output()).contains(text) {
                return true;
            }
            thread::sleep(Duration::from_millis(200));
        }
        false
    }

    /// Keys without Enter: for menus, where Enter chooses.
    fn type_keys(&mut self, keys: &str) -> Result<(), String> {
        use std::io::Write;
        self.stdin
            .write_all(keys.as_bytes())
            .and_then(|()| self.stdin.flush())
            .map_err(|e| format!("typing at the guest: {e}"))
    }

    fn type_line(&mut self, line: &str) -> Result<(), String> {
        use std::io::Write;
        self.stdin
            .write_all(format!("{line}\n").as_bytes())
            .and_then(|()| self.stdin.flush())
            .map_err(|e| format!("typing at the guest: {e}"))
    }

    /// Waits for the shell to read what is typed, which it does only once
    /// it has started; until then, typed lines may be lost.
    fn shell(&mut self) -> Result<(), String> {
        for _ in 0..10 {
            self.type_line("unsetopt zle; PS1=''")?;
            if self.run("print ready", Duration::from_secs(5)).is_ok() {
                return Ok(());
            }
        }
        Err(format!("the shell never answered:\n{}", self.output()))
    }

    /// Runs `command` at the shell and returns what it printed between two
    /// markers. The markers are built by the shell from pieces, so the
    /// echo of the typed line never matches them, and numbered, so the late
    /// answer to a command that timed out — `shell` asks again when a slow
    /// guest has not answered yet — is never taken for this one's.
    fn run(&mut self, command: &str, timeout: Duration) -> Result<String, String> {
        static RUNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (begin, end) = (format!("@@BEGIN{n}@@"), format!("@@END{n}@@"));
        let before = self.output().len();
        self.type_line(&format!(
            "a=@@; print \"${{a}}BEGIN{n}${{a}}\"; {{ {command} ; }} 2>&1; print \"${{a}}END{n}${{a}}\""
        ))?;
        if !self.wait_for_after(before, &end, timeout) {
            let output = self.output();
            let tail = output.get(output.len().saturating_sub(800)..).unwrap_or("");
            return Err(format!(
                "no answer to `{command}`; the console ends:\n{tail:?}"
            ));
        }
        let text = without_kernel_messages(self.output().get(before..).unwrap_or(""));
        let start = text.find(&begin).map(|i| i + begin.len()).unwrap_or(0);
        let stop = text.find(&end).unwrap_or(text.len());
        Ok(text.get(start..stop).unwrap_or("").trim().to_owned())
    }

    fn wait_for_after(&self, from: usize, text: &str, timeout: Duration) -> bool {
        let started = Instant::now();
        while started.elapsed() < timeout {
            if without_kernel_messages(self.output().get(from..).unwrap_or("")).contains(text) {
                return true;
            }
            thread::sleep(Duration::from_millis(200));
        }
        false
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The attacks H2's seal has to stop, on a disk of their own: see ROADMAP,
/// "H2 — The seal". Each one is something root on the running system can
/// do; the seal is what makes the next read, or the next boot, notice.
/// Networking on an installed Minimal: NetworkManager brings the wired
/// port up by itself, with DHCP and DNS, and the daemons log to oxlogd.
/// What real hardware needs that QEMU can show: a driver that is a module,
/// loaded by udev for a device it finds — an Intel e1000e network card,
/// which the virtio machine has no other driver for — the firmware the
/// drivers ask for, and CPU microcode at the front of the UKI's initrd.
fn hw_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    build_image(arch, MINIMAL, image_version()?, "", None)?;
    let disk = dir.join("hw-test.raw");
    fresh_firmware_variables(&dir);
    install_disk(arch, MINIMAL, &disk)?;
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);

    let mut command = disk_qemu(arch, MINIMAL, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .args(["-device", "e1000e,netdev=hw0", "-netdev", "user,id=hw0"]);
    let mut guest = Guest::spawn(arch, command)?;
    if !guest.wait_for("reached target default", arch.timeout) {
        return Err(format!("the disk did not boot:\n{}", guest.output()));
    }
    guest.shell()?;
    let out = guest.run(
        "for i in {1..30}; do grep -q '^e1000e ' /proc/modules && break; sleep 1; done; \
         grep '^e1000e ' /proc/modules; for n in /sys/class/net/*; do \
         print \"${n##*/} $(basename $(readlink $n/device/driver) 2>/dev/null)\"; done",
        minute,
    )?;
    check(
        "udev loads the e1000e module for the card, and its interface appears",
        out.contains("e1000e ") && out.lines().any(|l| l.trim().ends_with(" e1000e")),
        &out,
    );
    let out = guest.run(
        "ls /usr/lib/firmware | wc -l; ls /usr/lib/firmware/iwlwifi-* | head -n 1; \
         uname -r; ls /usr/lib/modules/$(uname -r)/modules.dep",
        minute,
    )?;
    check(
        "the firmware and the modules of the running kernel are in the image",
        out.contains("iwlwifi-") && out.contains("modules.dep") && !out.contains("No such file"),
        &out,
    );
    let out = guest.run("modprobe -n -v btusb && print can-load", minute)?;
    check(
        "modprobe resolves a module's dependencies",
        out.contains("can-load"),
        &out,
    );
    guest.type_line("poweroff")?;
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    drop(guest);
    let _ = fs::remove_file(&disk);

    // The UKI's initrd, read back in the builder: the microcode's cpio
    // comes first, where the kernel looks for it.
    if arch.name == "x86_64" {
        let uki = fs::read_dir(&dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| x == "efi")
                    && p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("hideos-minimal-"))
            })
            .max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
            .ok_or("no UKI in the image directory")?;
        let root = workspace_root()?;
        let relative = uki
            .strip_prefix(&root)
            .map_err(|_| "the UKI is outside the workspace".to_owned())?;
        let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
        let output = builder_command(&runtime, &root, false)
            .args(["sh", "-c"])
            .arg(
                "objcopy -O binary --only-section=.initrd \"/src/$1\" /tmp/initrd && \
                 cpio -it < /tmp/initrd 2>/dev/null | head -n 6",
            )
            .arg("sh")
            .arg(relative)
            .output()
            .map_err(|e| e.to_string())?;
        let listing = String::from_utf8_lossy(&output.stdout).into_owned();
        check(
            "the UKI's initrd starts with the CPU microcode",
            listing.contains("kernel/x86/microcode/GenuineIntel.bin")
                && listing.contains("kernel/x86/microcode/AuthenticAMD.bin"),
            &listing,
        );
    }

    if failures.is_empty() {
        println!("{}: what real hardware needs is there", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// The Workstation, installed and booted, and checked at its console:
/// what it adds to Minimal for applications and updates. The desktop
/// itself is `cargo xtask screenshot --edition workstation --login`.
/// Logs in at the greeter through QEMU's monitor, as a person types, and
/// waits for the session's display to appear. The greeter takes keys
/// before it is drawn, and loses them; so it is tried again, with the
/// field cleared first, until the session is there.
fn log_in(guest: &mut Guest, socket: &Path) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let mut monitor = UnixStream::connect(socket).map_err(|e| format!("QEMU monitor: {e}"))?;
    let mut send = |line: &str| -> Result<(), String> {
        monitor
            .write_all(format!("{line}\n").as_bytes())
            .map_err(|e| format!("QEMU monitor: {e}"))
    };
    for _ in 0..5 {
        for _ in 0..12 {
            send("sendkey backspace")?;
            thread::sleep(Duration::from_millis(50));
        }
        for c in DEV_USER.chars() {
            send(&format!("sendkey {}", qcode(c)?))?;
            thread::sleep(Duration::from_millis(100));
        }
        send("sendkey ret")?;
        let out = guest.run(
            "for i in {1..60}; do ls /run/user/1000/wayland-[0-9] >/dev/null 2>&1 && break; \
             sleep 1; done; ls /run/user/1000/wayland-[0-9] >/dev/null 2>&1 && print session-up",
            Duration::from_secs(120),
        )?;
        if out.contains("session-up") {
            return Ok(());
        }
    }
    Err("the greeter never let the person in".to_owned())
}

/// That the session `log_in` saw begin is still there a little later, or
/// what it left behind: its own log, and what the kernel saw die. Without a
/// session every check after this fails, and none says why.
fn session_stays(guest: &mut Guest) -> Result<(), String> {
    let out = guest.run(
        &format!(
            "setopt nonomatch; sleep 25; \
             for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-panel ]] && print panel-up; done 2>/dev/null; \
             ls /run/user/1000/; dmesg | tail -n 40; tail -n 5 /var/log/oxinit/greetd.log; \
             tail -n 60 /home/{DEV_USER}/.local/state/cosmic-session.log; \
             tail -n 20 /home/{DEV_USER}/.local/state/cosmic-comp.log"
        ),
        Duration::from_secs(90),
    )?;
    if out.contains("panel-up") {
        return Ok(());
    }
    Err(format!("the session ended by itself; what it left:\n{out}"))
}

/// The screen saved to `png` once it stops changing: under emulation a
/// desktop takes minutes to draw itself, and a picture of it half drawn
/// looks like a fault in it. After three minutes, as it is. Whether the
/// panel is there is the answer.
fn settled_picture(
    send: &mut dyn FnMut(&str) -> Result<(), String>,
    png: &Path,
) -> Result<bool, String> {
    let dump = monitor_path("screen.ppm");
    let started = Instant::now();
    let mut last = Vec::new();
    let mut calm = 0;
    let mut panel = false;
    while calm < 2 && started.elapsed() < Duration::from_secs(180) {
        send(&format!("screendump {}", dump.display()))?;
        thread::sleep(Duration::from_secs(5));
        let now = fs::read(&dump).unwrap_or_default();
        panel = has_panel(&now);
        // A cursor blinks and the clock moves on: a little may change.
        let changed = now.iter().zip(&last).filter(|(a, b)| a != b).count();
        let same = now.len() == last.len() && changed <= now.len() / 500;
        calm = if panel && same { calm + 1 } else { 0 };
        last = now;
    }
    let _ = fs::remove_file(&dump);
    let shot = monitor_path("screen.png");
    send(&format!("screendump {} -f png", shot.display()))?;
    thread::sleep(Duration::from_secs(3));
    let _ = fs::rename(&shot, png).or_else(|_| fs::copy(&shot, png).map(|_| ()));
    Ok(panel)
}

/// Whether a picture QEMU wrote, a binary PPM, has COSMIC's panel along its
/// top: one colour nearly all the way across, above the panel's icons, that
/// is not nearly the whole screen's as well, which is how a compositor with
/// nothing to show yet looks. A dark window has the panel's colour too: a
/// maximised one leaves a fifth of the screen in others.
fn has_panel(ppm: &[u8]) -> bool {
    let mut header = ppm.splitn(4, |&b| b == b'\n');
    if header.next() != Some(b"P6") {
        return false;
    }
    let width = header
        .next()
        .and_then(|l| std::str::from_utf8(l).ok())
        .and_then(|l| l.split(' ').next()?.parse::<usize>().ok())
        .unwrap_or(0);
    let _depth = header.next();
    let pixels = header.next().unwrap_or_default();
    let Some(top) = pixels.get(width * 3 * 4..width * 3 * 5) else {
        return false;
    };
    let Some(colour) = top.chunks(3).nth(width / 2) else {
        return false;
    };
    let of_colour = |part: &[u8]| part.chunks(3).filter(|&p| p == colour).count();
    of_colour(top) * 10 > width * 8 && of_colour(pixels) * 20 < pixels.len() / 3 * 19
}

/// A session on the Workstation desktop-test left, for looking at what a
/// test cannot say: one boot, logged in, and commands taken from files as
/// they appear, so that each question costs seconds rather than an install.
///
/// A file is one line for the machine's root. One named `*.person` is a
/// script of any length for `sh`, run as the person logged in and with their
/// session's environment; what it prints and its exit status come back.
fn desktop_shell(args: &[String]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let arch = find_arch(args)?;
    let edition = EDITIONS
        .iter()
        .copied()
        .find(|e| e.name == "workstation")
        .ok_or("no workstation edition")?;
    let dir = image_dir(edition, arch)?;
    let disk = dir.join("desktop-test.raw");
    if !disk.exists() {
        return Err(format!(
            "no {}: run `cargo xtask desktop-test` first",
            disk.display()
        ));
    }
    let work = dir.join("desktop-shell");
    let (inbox, outbox) = (work.join("in"), work.join("out"));
    for d in [&inbox, &outbox] {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let socket = monitor_path("desktop-shell.sock");
    let _ = fs::remove_file(&socket);
    let mut command = disk_qemu(arch, edition, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .args(DESKTOP_DEVICES)
        .arg("-monitor")
        .arg(format!("unix:{},server,nowait", socket.display()));
    let mut guest = Guest::spawn(arch, command)?;
    if !guest.wait_for("reached target default", Duration::from_secs(300)) {
        return Err(format!("the disk did not boot:\n{}", guest.output()));
    }
    guest.shell()?;
    log_in(&mut guest, &socket)?;
    let mut monitor = UnixStream::connect(&socket).map_err(|e| format!("QEMU monitor: {e}"))?;
    let mut send = |line: &str| -> Result<(), String> {
        monitor
            .write_all(format!("{line}\n").as_bytes())
            .map_err(|e| format!("QEMU monitor: {e}"))
    };
    println!(
        "desktop-shell: logged in; commands go in {}",
        inbox.display()
    );
    loop {
        let mut names: Vec<PathBuf> = fs::read_dir(&inbox)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        names.sort();
        let Some(next) = names.first() else {
            thread::sleep(Duration::from_millis(500));
            continue;
        };
        let text = fs::read_to_string(next).map_err(|e| e.to_string())?;
        let name = next
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let _ = fs::remove_file(next);
        match text.trim() {
            "quit" => break,
            // The way a person's machine goes down, for a next boot that
            // finds its disk as they would.
            "poweroff" => {
                guest.type_line("poweroff")?;
                let started = Instant::now();
                while !guest.exited() {
                    if started.elapsed() > Duration::from_secs(120) {
                        return Err("still up two minutes after `poweroff`".to_owned());
                    }
                    thread::sleep(Duration::from_millis(200));
                }
                println!("desktop-shell: powered off");
                break;
            }
            "screenshot" => {
                let shot = monitor_path("desktop-shell.png");
                send(&format!("screendump {} -f png", shot.display()))?;
                thread::sleep(Duration::from_secs(3));
                let png = outbox.join(format!("{name}.png"));
                let _ = fs::rename(&shot, &png).or_else(|_| fs::copy(&shot, &png).map(|_| ()));
                println!("desktop-shell: {name}: {}", png.display());
            }
            // A QEMU monitor command: system_powerdown presses the power
            // button, sendkey types a key the console cannot.
            command if command.starts_with("monitor ") => {
                send(command.trim_start_matches("monitor "))?;
                println!("desktop-shell: {name} sent");
            }
            script if name.ends_with(".person") => {
                let out = run_as_person(&mut guest, script)?;
                fs::write(outbox.join(format!("{name}.txt")), &out).map_err(|e| e.to_string())?;
                println!("desktop-shell: {name} done");
            }
            command => {
                let out = guest.run(command, Duration::from_secs(600))?;
                fs::write(outbox.join(format!("{name}.txt")), &out).map_err(|e| e.to_string())?;
                println!("desktop-shell: {name} done");
            }
        }
    }
    Ok(())
}

/// Runs `script` with `sh` in the guest, as the person whose session is up:
/// with the environment of its panel, from their home. The console is not its
/// input: a program that takes it for the person's terminal, and that is run
/// by `timeout`, in the background of it, is stopped by the kernel for good.
fn run_as_person(guest: &mut Guest, script: &str) -> Result<String, String> {
    let minute = Duration::from_secs(60);
    // Over a serial console, so in lines it can take, and in an alphabet
    // the shell on it does not read anything into.
    let encoded = base64_encode(format!("{script}\n").as_bytes());
    guest.run("rm -f /tmp/person.b64 /tmp/person.sh", minute)?;
    for chunk in encoded.as_bytes().chunks(1000) {
        let chunk = String::from_utf8_lossy(chunk);
        guest.run(
            &format!("print -rn -- '{chunk}' >> /tmp/person.b64"),
            minute,
        )?;
    }
    guest.run(
        &format!(
            "base64 -d /tmp/person.b64 > /tmp/person.sh; chmod 644 /tmp/person.sh; \
             setopt nonomatch; \
             for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-panel ]] && comp=${{p#/proc/}}; done 2>/dev/null; \
             envs=(\"${{(@0)$(</proc/$comp/environ)}}\"); \
             ( USERNAME={DEV_USER}; cd ~{DEV_USER}; env -i $envs sh /tmp/person.sh < /dev/null; print \"exit $?\" )"
        ),
        Duration::from_secs(900),
    )
}

fn desktop_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let edition = EDITIONS
        .iter()
        .copied()
        .find(|e| e.name == "workstation")
        .ok_or("no workstation edition")?;
    // Minimal installs it, as on a machine.
    build_image(arch, MINIMAL, image_version()?, "", None)?;
    build_image(arch, edition, image_version()?, "", None)?;
    let dir = image_dir(edition, arch)?;
    let disk = dir.join("desktop-test.raw");
    fresh_firmware_variables(&dir);
    install_disk(arch, edition, &disk)?;
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);

    // A monitor besides the serial console: the greeter is typed at
    // through it, as a person would, and the screen saved from it.
    let socket = monitor_path("desktop-test.sock");
    let _ = fs::remove_file(&socket);
    let mut command = disk_qemu(arch, edition, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .args(DESKTOP_DEVICES)
        .arg("-monitor")
        .arg(format!("unix:{},server,nowait", socket.display()));
    let mut guest = Guest::spawn(arch, command)?;
    if !guest.wait_for(
        "reached target default",
        arch.timeout.max(Duration::from_secs(300)),
    ) {
        return Err(format!("the disk did not boot:\n{}", guest.output()));
    }
    guest.shell()?;

    let out = guest.run(
        "for i in {1..30}; do grep -q serving /var/log/oxinit/hideupd.log && break; sleep 1; done; \
         dbus-send --system --print-reply --dest=os.hide.Update1 /os/hide/Update1 \
         os.hide.Update1.Deployments",
        minute,
    )?;
    check(
        "hideupd answers on the system bus, with the deployment that runs",
        out.contains("workstation") && out.contains("boolean true"),
        &out,
    );
    let out = guest.run(
        "pkaction --action-id os.hide.update.update --verbose",
        minute,
    )?;
    check(
        "polkit knows hideupd's actions",
        out.contains("Update the system"),
        &out,
    );
    let out = guest.run(
        "for i in {1..60}; do [[ $(nmcli -c no -t -f STATE general) == connected ]] && break; \
         sleep 1; done; flatpak remotes --system --columns=name; \
         flatpak remote-ls --system flathub --app --columns=application | head -n 3",
        Duration::from_secs(300),
    )?;
    check(
        "Flathub is there with no file in /etc, and its signed summary verifies",
        out.lines().any(|l| l.trim() == "flathub")
            && out.lines().filter(|l| l.trim().contains('.')).count() >= 3,
        &out,
    );
    // zsh's USERNAME, set by root, becomes that user: a sandbox as anyone.
    let out = guest.run(
        &format!(
            "( USERNAME={DEV_USER}; bwrap --ro-bind / / --dev /dev --proc /proc \
             --unshare-all --die-with-parent id -u ) && print sandboxed"
        ),
        minute,
    )?;
    check(
        "bubblewrap makes a sandbox for a user, unprivileged",
        out.contains("sandboxed"),
        &out,
    );
    let out = guest.run(
        "ls /usr/libexec/xdg-desktop-portal /usr/libexec/xdg-desktop-portal-cosmic \
         /usr/libexec/flatpak-system-helper && \
         grep -q os.hide.Update1 /usr/bin/cosmic-settings && print all-there",
        minute,
    )?;
    check(
        "the portals, Flatpak's helper, and Settings' Updates page are in the image",
        // Its own word: other services print to this console too, and theirs
        // may be about files of their own that are not there.
        out.contains("all-there"),
        &out,
    );

    // The desktop itself: logged in at the greeter, an application started
    // in the session — the terminal — kept up, and the screen saved while
    // it is.
    {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        // The kernel says which program died of what, and where: on arm64
        // only when asked.
        guest.run("print 1 > /proc/sys/debug/exception-trace", minute)?;
        log_in(&mut guest, &socket)?;
        session_stays(&mut guest)?;
        let mut monitor = UnixStream::connect(&socket).map_err(|e| format!("QEMU monitor: {e}"))?;
        let mut send = |line: &str| -> Result<(), String> {
            monitor
                .write_all(format!("{line}\n").as_bytes())
                .map_err(|e| format!("QEMU monitor: {e}"))
        };
        let out = guest.run(
            &format!(
                "setopt nonomatch; \
                 for i in {{1..120}}; do ls /run/user/1000/wayland-[0-9] >/dev/null 2>&1 && break; \
                 sleep 1; done; sleep 20; \
                 for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-panel ]] && comp=${{p#/proc/}}; done 2>/dev/null; \
                 for p in /proc/[0-9]*; do [[ $(<$p/comm) == hideterm ]] && print \"already: ${{p#/proc/}} $(tr '\\0' ' ' < $p/cmdline)\"; done 2>/dev/null; \
                 ( USERNAME={DEV_USER}; \
                 xargs -0 sh -c 'exec env -i \"$@\" dbus-send --session --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.ListNames' _ < /proc/$comp/environ | grep -i term; \
                 {{ xargs -0 sh -c 'exec env -i \"$@\" RUST_BACKTRACE=1 hideterm' _ < /proc/$comp/environ; \
                 print \"term exited $?\"; }} > /tmp/term.log 2>&1 & ); \
                 sleep 60; grep -q 'term exited' /tmp/term.log || print term-alive; \
                 grep -v -e wgpu -e naga -e calloop -e sctk /tmp/term.log | tail -n 60"
            ),
            Duration::from_secs(300),
        )?;
        check(
            "an application started in the session stays up",
            out.contains("term-alive"),
            &out,
        );
        // greetd's words when its compositor found no seat, as it did when
        // hidelogin was still starting.
        check(
            "the login screen came up at the first try",
            !guest.output().contains("greeter exited without creating"),
            "greetd was started again; see the console's log",
        );
        let drawn = settled_picture(&mut send, &dir.join("desktop-test.png"))?;
        check(
            "the desktop is drawn, with its panel along the top",
            drawn,
            "see desktop-test.png",
        );

        // Asked as an application asks: by the portal, through COSMIC's
        // backend, which file dialogs come from too. The portal gives a
        // backend 25 seconds to start and then does without it until the
        // next login, and an emulated machine can take longer: there the
        // answer is only shown.
        let out = guest.run(
            &format!(
                "setopt nonomatch; \
                 for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-panel ]] && comp=${{p#/proc/}}; done 2>/dev/null; \
                 envs=(\"${{(@0)$(</proc/$comp/environ)}}\"); \
                 ( USERNAME={DEV_USER}; env -i $envs dbus-send --session --print-reply --reply-timeout=60000 \
                 --dest=org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop \
                 org.freedesktop.portal.Settings.ReadOne \
                 string:org.freedesktop.appearance string:color-scheme ) 2>&1; \
                 grep -a 'service.*portal' /home/{DEV_USER}/.local/state/cosmic-session.log | tail -n 12"
            ),
            Duration::from_secs(90),
        )?;
        let told = out.contains("uint32 1");
        if told || accelerators(arch).len() > 1 {
            check("applications are told that the desktop is dark", told, &out);
        } else {
            println!("        applications are not told that the desktop is dark:");
            println!("        {}", out.replace('\n', "\n        "));
        }

        // The project's other two, which bring their own drawing with them
        // as hideTerm does: each opened, kept up, its window saved, and
        // closed again for what comes after.
        for (name, program) in [
            ("hidegit", "hidegit"),
            ("hidecore-ui", "/usr/lib/hidecore/bin/hidecore-ui"),
        ] {
            let out = guest.run(
                &format!(
                    "setopt nonomatch; \
                     for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-panel ]] && comp=${{p#/proc/}}; done 2>/dev/null; \
                     envs=(\"${{(@0)$(</proc/$comp/environ)}}\"); \
                     ( USERNAME={DEV_USER}; cd; {{ env -i $envs RUST_BACKTRACE=1 {program}; \
                     print \"app exited $?\"; }} > /tmp/{name}.log 2>&1 & ); \
                     sleep 25; grep -q 'app exited' /tmp/{name}.log || print app-alive; \
                     grep -v -e wgpu -e naga -e calloop -e sctk /tmp/{name}.log | tail -n 60"
                ),
                minute,
            )?;
            settled_picture(&mut send, &dir.join(format!("desktop-test-{name}.png")))?;
            check(
                &format!("{name} opens in the session and stays up"),
                out.contains("app-alive"),
                &out,
            );
            guest.run(
                &format!(
                    "for p in /proc/[0-9]*; do [[ $(<$p/comm) == {name} ]] && kill ${{p#/proc/}}; done 2>/dev/null; sleep 2"
                ),
                minute,
            )?;
        }

        // The session is hidelogin's: on seat0, its processes in a cgroup
        // of its own that its user owns, and active as polkit sees it —
        // through hidelogin's sd-login — so the person may suspend.
        let out = guest.run(
            "setopt nonomatch; \
             for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-panel ]] && comp=${p#/proc/}; done 2>/dev/null; \
             loginctl list-sessions; cg=$(sed -n 's/^0:://p' /proc/$comp/cgroup); print cgroup=$cg; \
             s=$(print $cg | grep -o '^/hidelogin.slice/session-[0-9]*'); \
             print owner=$(stat -c %U /sys/fs/cgroup$s); \
             print services=$(<$(print /sys/fs/cgroup$s/user-manager/oxinit.slice/pipewire.service/cgroup.controllers)); \
             print files=$(sed -nE 's/^Max open files +([0-9]+) +([0-9]+).*/\\1-\\2/p' /proc/$comp/limits); \
             pkcheck --action-id org.freedesktop.login1.suspend --process $comp && print pk-active",
            minute,
        )?;
        check(
            "the session is hidelogin's: on seat0, in its own cgroup with controllers \
             for its services, active for polkit, and may open many files",
            out.lines()
                .any(|l| l.contains(DEV_USER) && l.contains("seat0"))
                && out.contains("cgroup=/hidelogin.slice/session-")
                && out.contains(&format!("owner={DEV_USER}"))
                // What a limit on one of the person's services needs.
                && out.lines().any(|l| l.starts_with("services=") && l.contains("memory"))
                // A container's published port takes several for each
                // connection: with the kernel's 4096 it died at 700.
                && out.contains("files=1024-524288")
                && out.contains("pk-active"),
            &out,
        );

        // The sound card is the person's, through the ACL hidelogin sets on
        // what udev tagged uaccess, and their PipeWire plays to it.
        let out = guest.run(
            "setopt nonomatch; \
             for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-panel ]] && comp=${p#/proc/}; done 2>/dev/null; \
             envs=(\"${(@0)$(</proc/$comp/environ)}\"); \
             ( USERNAME=hide; exec 3<>/dev/snd/controlC0 && print snd-open; \
             env -i $envs wpctl status 2>&1 | sed -n '/Sinks:/,/Sources:/p' )",
            minute,
        )?;
        check(
            "the sound card is the session's, and PipeWire plays to it",
            out.contains("snd-open") && out.contains("Built-in Audio"),
            &out,
        );

        // The password store, open: pam_oo7 took the password typed at the
        // greeter to the daemon the person's oxinit runs.
        let out = guest.run(
            "setopt nonomatch; \
             for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-panel ]] && comp=${p#/proc/}; done 2>/dev/null; \
             envs=(\"${(@0)$(</proc/$comp/environ)}\"); \
             ( USERNAME=hide; env -i $envs dbus-send --session --print-reply --dest=org.freedesktop.secrets \
             /org/freedesktop/secrets/aliases/default org.freedesktop.DBus.Properties.Get \
             string:org.freedesktop.Secret.Collection string:Locked 2>&1 )",
            minute,
        )?;
        check(
            "the person's password store opened with the login",
            out.contains("boolean false"),
            &out,
        );

        // `hide shell`, as the person, from a small image the test picks:
        // a container sharing the home, entered, a command run in it.
        let out = guest.run(
            &format!(
                "mkdir -p /etc/hide && print 'image = docker.io/library/alpine:latest' \
                 > /etc/hide/shell.conf; \
                 ( USERNAME={DEV_USER}; export HOME=/home/{DEV_USER} USER={DEV_USER} \
                 XDG_RUNTIME_DIR=/run/user/1000; cd; print hello > from-the-host; \
                 print 'cat /etc/os-release | head -n 1; cat ~/from-the-host; id -un; exit' \
                 | script -qc 'hide shell' /dev/null )"
            ),
            Duration::from_secs(600),
        )?;
        check(
            "hide shell enters a container that shares the home, as the same person",
            out.contains("Alpine") && out.contains("hello") && out.contains(DEV_USER),
            &out,
        );
        println!("        screen: {}", dir.join("desktop-test.png").display());
        println!("        {}", out.replace('\n', "\n        "));

        // hideCore, up since the login as a unit of the person's oxinit, and
        // a container of theirs with the network, which takes the bridge,
        // the address translation and pasta.
        let out = guest.run(
            &format!(
                "( USERNAME={DEV_USER}; export HOME=/home/{DEV_USER} USER={DEV_USER} \
                 XDG_RUNTIME_DIR=/run/user/1000 \
                 DOCKER_HOST=unix:///home/{DEV_USER}/.hidecore/run/docker.sock; cd; \
                 docker=/usr/lib/hidecore/docker/bin/docker; \
                 for i in {{1..120}}; do $docker version >/dev/null 2>&1 && break; sleep 1; done; \
                 oxctl --user status hidecore; \
                 $docker run --rm docker.io/library/alpine:latest \
                 sh -c 'head -n 1 /etc/os-release; wget -qO /dev/null https://example.com && echo net-ok' 2>&1; \
                 tail -n 20 .hidecore/logs/* )"
            ),
            Duration::from_secs(600),
        )?;
        check(
            "hideCore came up with the session, and runs a container with the network",
            out.contains("Alpine") && out.lines().any(|l| l.trim() == "net-ok"),
            &out,
        );

        // An administrator's password, as Settings asks it through polkit:
        // pkexec from no session asks for one, on the console, and polkit's
        // helper checks it through PAM.
        let before = guest.output().len();
        guest.type_line(&format!(
            "su {DEV_USER} -c 'pkexec /usr/bin/true; a=pk; print ${{a}}exit$?'; a=pk; print ${{a}}end"
        ))?;
        let asked = guest.wait_for_after(before, "Password", minute);
        if asked {
            guest.type_line(DEV_USER)?;
        }
        guest.wait_for_after(before, "pkend", minute);
        let out = guest.output().get(before..).unwrap_or("").to_owned();
        // Both have changed the terminal's settings, and what is typed
        // while the shell takes it back can lose its beginning.
        guest.shell()?;
        check(
            "polkit asks an administrator's password, and takes it",
            asked && out.contains("pkexit0"),
            &out,
        );

        // The lock screen, after five seconds without input rather than
        // COSMIC's fifteen minutes: cosmic-idle turns the screen off and
        // runs its lock command, hidelogin tells the session, and
        // cosmic-greeter takes the screen. Its lock file says that it has.
        // The fifteen minutes are written back rather than the file only
        // removed: cosmic-idle keeps the last value it read, and a lock
        // during the power button's question below cancels the question.
        // The windows the checks above opened go first: on an empty desktop
        // nothing has the keyboard, and the lock screen has to get it still.
        let lock_file = "/run/user/1000/cosmic-greeter-*.lock(N)";
        let idle = format!("/home/{DEV_USER}/.config/cosmic/com.system76.CosmicIdle");
        let out = guest.run(
            &format!(
                "for p in /proc/[0-9]*; do [[ $(<$p/comm) == (hideterm|hidegit|hidecore-ui) ]] && kill ${{p#/proc/}}; done 2>/dev/null; sleep 2; \
                 ( USERNAME={DEV_USER}; mkdir -p {idle}/v1; print 'Some(5000)' > {idle}/v1/screen_off_time ); \
                 for i in {{1..60}}; do l=({lock_file}); (( $#l )) && break; sleep 1; done; \
                 print 'Some(900000)' > {idle}/v1/screen_off_time; sleep 1; rm {idle}/v1/screen_off_time; \
                 (( $#l )) && print is-locked; \
                 grep -a greeter /home/{DEV_USER}/.local/state/cosmic-session.log | tail -n 8"
            ),
            Duration::from_secs(90),
        )?;
        let locked = out.contains("is-locked");
        let mut answer = |password: &str| -> Result<String, String> {
            // The first key only turns the screen on.
            send("sendkey shift")?;
            thread::sleep(Duration::from_secs(3));
            for c in password.chars() {
                send(&format!("sendkey {}", qcode(c)?))?;
                thread::sleep(Duration::from_millis(100));
            }
            send("sendkey ret")?;
            guest.run(
                &format!(
                    "for i in {{1..10}}; do l=({lock_file}); (( $#l )) || break; sleep 1; done; \
                     (( $#l )) && print is-locked || print is-open"
                ),
                minute,
            )
        };
        let (wrong, right) = if locked {
            (answer("nope")?, answer(DEV_USER)?)
        } else {
            (String::new(), String::new())
        };
        check(
            "without input the screen locks, and only the person's password opens it",
            locked && wrong.contains("is-locked") && right.contains("is-open"),
            &format!("{out}\nafter a wrong password: {wrong}\nafter the right one: {right}"),
        );
        if locked && !right.contains("is-open") {
            // What comes next needs the desktop.
            guest.run("loginctl unlock-session $(loginctl list-sessions | awk '$3 == \"hide\" {print $1}')", minute)?;
        }

        // The power button, as on a Mac: COSMIC asks, and after its
        // countdown the machine goes down, through logind and oxinit, with
        // the session up.
        send("system_powerdown")?;
        thread::sleep(Duration::from_secs(15));
        let up = guest
            .run("print still-up", minute)
            .is_ok_and(|o| o.contains("still-up"));
        check(
            "the power button asks rather than turning the machine off",
            up,
            &guest.output(),
        );
        let started = Instant::now();
        while !guest.exited() && started.elapsed() < Duration::from_secs(120) {
            thread::sleep(Duration::from_millis(500));
        }
        // When it did not: what of COSMIC was there to ask, and what the
        // session said.
        let why = if guest.exited() {
            String::new()
        } else {
            guest
                .run(
                    "for p in /proc/[0-9]*; do c=$(<$p/comm); [[ $c == (cosmic-osd|cosmic-comp|hidelogin) ]] && print ${p#/proc/} $c; done 2>/dev/null; \
                     loginctl list-sessions; oxctl logs hidelogin 2>/dev/null | tail -n 40",
                    minute,
                )
                .unwrap_or_default()
        };
        check(
            "and the machine powers off by itself at the end of COSMIC's countdown",
            guest.exited(),
            &format!("still up two minutes after the power button\n{why}"),
        );
    }
    let _ = fs::remove_file(&socket);
    // With a session up — hidelogin's session cgroup beside oxinit's, the
    // person's own oxinit in it and its PipeWire — the machine still goes
    // down, and well inside oxinit's 90-second backstop: by the power
    // dialog's countdown, or, when that never came, by `poweroff`.
    if !guest.exited() {
        guest.type_line("poweroff")?;
    }
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    let off = guest.exited();
    check(
        "the Workstation powers off with a session up, within a minute",
        off,
        &guest
            .output()
            .lines()
            .rev()
            .take(30)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n"),
    );
    drop(guest);

    // Its clock is the firmware's, which has no alarm to wake a machine by.
    if arch.name == "aarch64" {
        println!("  --    suspend: not tried, nothing would wake QEMU's aarch64 machine");
    } else {
        suspend_check(arch, edition, &dir, &disk, &socket, &mut check)?;
    }
    // Kept when something failed, or when asked to, for
    // `cargo xtask desktop-shell`.
    if failures.is_empty() && !args.iter().any(|a| a == "--keep") {
        let _ = fs::remove_file(&disk);
    }

    if failures.is_empty() {
        println!("{}: the Workstation has what it adds", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// Suspend, in a boot of its own and last: after QEMU's S3 resume the
/// kernel's virtio-gpu commits stall, and a session ending after one
/// hangs in the console's return to text mode, so the power-off checks
/// come first. The machine is then stopped, not shut down.
fn suspend_check(
    arch: Arch,
    edition: Edition,
    dir: &Path,
    disk: &Path,
    socket: &Path,
    check: &mut dyn FnMut(&str, bool, &str),
) -> Result<(), String> {
    let _ = fs::remove_file(socket);
    let mut command = disk_qemu(arch, edition, dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .args(DESKTOP_DEVICES)
        .arg("-monitor")
        .arg(format!("unix:{},server,nowait", socket.display()));
    let mut guest = Guest::spawn(arch, command)?;
    if !guest.wait_for(
        "reached target default",
        arch.timeout.max(Duration::from_secs(300)),
    ) {
        return Err(format!("the disk did not boot again:\n{}", guest.output()));
    }
    guest.shell()?;
    log_in(&mut guest, socket)?;
    // Suspend as COSMIC's idle suspend and its Suspend action ask it —
    // the command hideOS's system actions name — and as the launcher's
    // script does, with the clock set to wake the machine. Not in the
    // first minute after boot: the kernel was still busy with the sound
    // card's work then, its freezer gave up after twenty seconds, and so
    // did the suspend; nobody suspends half a minute after logging in.
    let out = guest.run(
        r#"while (( ${$(</proc/uptime)%%.*} < 60 )); do sleep 1; done; rtcwake -m no -s 15 >/dev/null; actions=/usr/share/hideos/cosmic/com.system76.CosmicSettings.Shortcuts/v1/system_actions; cmd=$(sed -n 's/^ *Suspend: "\(.*\)",$/\1/p' $actions); print "suspend with: $cmd"; grep -c systemctl /usr/lib/pop-launcher/scripts/session/session-suspend.sh; ${=cmd}; print suspend=$?; sleep 30; dmesg | grep -c 'PM: suspend exit'"#,
        Duration::from_secs(120),
    )?;
    check(
        "COSMIC's Suspend suspends through logind, and the clock wakes it",
        out.contains("suspend with: loginctl suspend")
            && out.contains("suspend=0")
            && out.lines().any(|l| l.trim() == "0")
            && out.lines().any(|l| l.trim() == "1"),
        &out,
    );
    drop(guest);
    let _ = fs::remove_file(socket);
    Ok(())
}

/// First-boot setup, as a Workstation from the installer meets it: an
/// encrypted disk opened by the setup key, no account, hidesetup on the
/// screen. Each page's call is made as the greeter's user, as hidesetup
/// makes it; then the login screen, the account, and a disk that asks for
/// the new passphrase.
fn setup_test(args: &[String]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let arch = find_arch(args)?;
    let edition = EDITIONS
        .iter()
        .copied()
        .find(|e| e.name == "workstation")
        .ok_or("no workstation edition")?;
    // Minimal installs it, as on a machine.
    build_image(arch, MINIMAL, image_version()?, "", None)?;
    build_image(arch, edition, image_version()?, "", None)?;
    let dir = image_dir(edition, arch)?;
    let disk = dir.join("setup-test.raw");
    fresh_firmware_variables(&dir);
    // What the installer does for the Workstation: a random setup key on
    // the ESP; here a known one, to check it is gone after.
    install_payload_as(
        arch,
        edition,
        &dir,
        &disk,
        &format!("--encrypt {DEV_DISK_PASSPHRASE} --setup-key"),
    )?;
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);
    let boot_timeout = arch.timeout.max(Duration::from_secs(300));
    let prompt = "Passphrase for the hideOS disk";
    let socket = monitor_path("setup-test.sock");
    let start = |socket: &Path| -> Result<Guest, String> {
        let _ = fs::remove_file(socket);
        let mut command = disk_qemu(arch, edition, &dir, false)?;
        command
            .arg("-drive")
            .arg(format!("if=virtio,format=raw,file={}", disk.display()))
            .args(DESKTOP_DEVICES)
            .arg("-monitor")
            .arg(format!("unix:{},server,nowait", socket.display()));
        Guest::spawn(arch, command)
    };
    let screen = |name: &str| -> Result<PathBuf, String> {
        let shot = monitor_path("setup-test.png");
        let mut monitor = UnixStream::connect(&socket).map_err(|e| format!("QEMU monitor: {e}"))?;
        monitor
            .write_all(format!("screendump {} -f png\n", shot.display()).as_bytes())
            .map_err(|e| format!("QEMU monitor: {e}"))?;
        thread::sleep(Duration::from_secs(3));
        let png = dir.join(name);
        let _ = fs::rename(&shot, &png).or_else(|_| fs::copy(&shot, &png).map(|_| ()));
        Ok(png)
    };
    // A call to os.hide.Setup1 as `user`: zsh's USERNAME, set by root,
    // becomes that user. SecureDisk makes two LUKS keyslots, each with
    // Argon2's memory-hard derivation: longer than dbus-send's 25 seconds
    // in a VM.
    let setup = |user: &str, call: &str| {
        format!(
            "( USERNAME={user}; dbus-send --system --print-reply --reply-timeout=300000 \
             --dest=os.hide.Update1 /os/hide/Setup1 os.hide.Setup1.{call} )"
        )
    };
    let greeter = |call: &str| setup("cosmic-greeter", call);

    let press = |socket: &Path| {
        if let Ok(mut monitor) = UnixStream::connect(socket) {
            let _ = monitor.write_all(b"system_powerdown\n");
            thread::sleep(Duration::from_secs(1));
        }
    };

    // How hideCore turns a machine off, which it may do before anyone has
    // set it up.
    println!("boot 0: the power button, before setup");
    let mut guest = start(&socket)?;
    let up = guest.wait_for("reached target default", boot_timeout);
    let _ = guest.wait_for("hidelogin: watching", minute);
    thread::sleep(Duration::from_secs(10));
    press(&socket);
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    check(
        "during setup, the power button shuts the machine down",
        up && guest.exited(),
        &guest.output(),
    );
    drop(guest);

    println!("boot 1: the setup key opens the disk, and setup is on the screen");
    let mut guest = start(&socket)?;
    let up = guest.wait_for("reached target default", boot_timeout);
    check(
        "the setup key opens the disk, with nothing asked",
        up && !guest.output().contains(prompt),
        &guest.output(),
    );
    if !up {
        return Err("the disk did not boot".into());
    }
    guest.shell()?;
    let out = guest.run(
        "for i in {1..120}; do for p in /proc/[0-9]*; do [[ $(<$p/comm) == hidesetup ]] \
         && print \"setup up as $(stat -c %U $p)\" && break 2; done 2>/dev/null; sleep 1; done; \
         sleep 15; hide status",
        Duration::from_secs(300),
    )?;
    let png = screen("setup-test.png")?;
    check(
        "hidesetup is on the screen, as the greeter's user",
        out.contains("setup up as cosmic-greeter"),
        &out,
    );
    check(
        "hide status says the setup key opened it",
        out.contains("setup key"),
        &out,
    );
    println!("        screen: {}", png.display());

    let out = guest.run(
        &format!(
            "{}; {}; {}; {}; {}",
            greeter("Needed"),
            greeter("Languages"),
            greeter("Layouts") + " | grep -c '\"br\"'",
            greeter("Zones") + " | grep -c America/Sao_Paulo",
            greeter("DiskNeedsPassphrase"),
        ),
        minute,
    )?;
    check(
        "it offers languages, layouts and zones, and knows the disk needs a passphrase",
        out.contains("pt_BR.UTF-8")
            && out.contains("de_DE.UTF-8")
            && out.matches("boolean true").count() == 2
            && out.lines().filter(|l| l.trim() == "1").count() == 2,
        &out,
    );
    // No TPM in this machine: setup has to say the passphrase will be asked
    // at every start, as the next boot shows.
    let out = guest.run(&greeter("DiskUnlocksItself"), minute)?;
    check(
        "it knows this machine cannot open the disk by itself",
        out.contains("boolean false"),
        &out,
    );
    let out = guest.run(&setup("nobody", "SetLanguage string:pt_BR.UTF-8"), minute)?;
    check(
        "anyone but the greeter is refused",
        out.contains("AccessDenied"),
        &out,
    );
    let out = guest.run(&greeter("SetZone string:../../etc/shadow"), minute)?;
    check(
        "a zone outside zoneinfo is refused",
        out.contains("InvalidArgs"),
        &out,
    );

    let out = guest.run(
        &format!(
            "{} && {} && {} && {} && print chosen; cat /etc/environment; date +%z; \
             cat /var/lib/cosmic-greeter/.config/cosmic/com.system76.CosmicComp/v1/xkb_config",
            greeter("SetLanguage string:pt_BR.UTF-8"),
            greeter("SetKeyboard string:br string:"),
            greeter("SetZone string:America/Sao_Paulo"),
            greeter(&format!(
                "CreateAccount 'string:Ada Lovelace' string:ada string:{DEV_USER}"
            )),
        ),
        minute,
    )?;
    check(
        "the language, keyboard, time zone and account are taken",
        out.contains("chosen")
            && out.contains("LANG=pt_BR.UTF-8")
            && out.contains("-0300")
            && out.contains("layout: \"br\""),
        &out,
    );
    let out = guest.run(
        "id ada; stat -c '%U %a' /home/ada; \
         grep layout /home/ada/.config/cosmic/com.system76.CosmicComp/v1/xkb_config; \
         grep ^ada: /etc/subuid; \
         print clock $(</home/ada/.config/cosmic/com.system76.CosmicAppletTime/v1/military_time)",
        minute,
    )?;
    check(
        "the account administers the machine, with its home, keyboard, Brazil's 24-hour \
         clock and subordinate IDs",
        out.contains("uid=1000(ada)")
            && out.contains("wheel")
            && out.contains("ada 700")
            && out.contains("\"br\"")
            && out.contains("ada:")
            && out.contains("clock true"),
        &out,
    );

    // As long as dbus-send's own wait: Argon2 is slow on purpose, and slower
    // still with other guests beside this one.
    // The power button is pressed meanwhile, and must wait: the machine off
    // halfway would have a recovery key nobody was shown.
    let button = {
        let socket = socket.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(2));
            if let Ok(mut monitor) = UnixStream::connect(&socket) {
                let _ = monitor.write_all(b"system_powerdown\n");
                thread::sleep(Duration::from_secs(1));
            }
        })
    };
    let out = guest.run(
        &greeter(&format!("SecureDisk string:{DEV_USER}")),
        Duration::from_secs(300),
    )?;
    let _ = button.join();
    let recovery = out
        .lines()
        .find_map(|l| l.trim().strip_prefix("string \""))
        .and_then(|l| l.strip_suffix('"'))
        .unwrap_or_default()
        .to_owned();
    check(
        "the disk takes the person's passphrase and gives a recovery key",
        recovery.len() >= 40 && recovery.contains('-'),
        &out,
    );
    let out = guest.run(
        &format!(
            "dev=$(cryptsetup status hideos-root | awk '/device:/ {{print $2}}'); \
             for key in {DEV_USER} {recovery} {DEV_DISK_PASSPHRASE}; do \
             print -rn -- $key | cryptsetup open --test-passphrase $dev --key-file - \
             && print \"opens: $key\" || print \"refused: $key\"; done; \
             mount -o ro /dev/vda1 /mnt && ls /mnt/EFI/hideos; umount /mnt"
        ),
        minute,
    )?;
    check(
        "the passphrase and the recovery key open it, the setup key no longer does and is gone",
        out.contains(&format!("opens: {DEV_USER}"))
            && out.contains(&format!("opens: {recovery}"))
            && out.contains(&format!("refused: {DEV_DISK_PASSPHRASE}"))
            && !out.contains("setup.key"),
        &out,
    );

    // As a power cut leaves it between the key's place in the header and
    // its file: the file is there and opens nothing.
    let esp = "mount /dev/vda1 /mnt && ls /mnt/EFI/hideos; umount /mnt";
    let out = guest.run(
        &format!(
            "mount /dev/vda1 /mnt && print cut > /mnt/EFI/hideos/setup.key; umount /mnt; {}; {esp}",
            greeter("DiskNeedsPassphrase")
        ),
        minute,
    )?;
    check(
        "a setup key that opens nothing does not ask for the disk's page again",
        out.contains("boolean false") && out.contains("setup.key"),
        &out,
    );

    let out = guest.run(
        &format!(
            "{} && print finished; ls /var/lib/hide/setup-done; {}; {esp}",
            greeter("Finish"),
            greeter("SetLanguage string:en_US.UTF-8")
        ),
        minute,
    )?;
    check(
        "setup finishes, clears that key, and answers no one after",
        out.contains("finished")
            && !out.contains("No such file")
            && out.contains("AccessDenied")
            && !out.contains("setup.key"),
        &out,
    );

    // hidesetup leaves when Finish answers; here the calls were made
    // around it, so it is closed as it would close itself.
    guest.run(
        "for p in /proc/[0-9]*; do [[ $(<$p/comm) == hidesetup ]] && kill ${p#/proc/}; done \
         2>/dev/null; for i in {1..60}; do for p in /proc/[0-9]*; do \
         [[ $(<$p/comm) == cosmic-greeter ]] && break 2; done 2>/dev/null; sleep 1; done; sleep 10",
        Duration::from_secs(120),
    )?;
    let png = screen("setup-test-greeter.png")?;
    println!("        login screen: {}", png.display());
    log_in(&mut guest, &socket)?;
    let out = guest.run(
        "sleep 20; for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-panel ]] && \
         { stat -c %U $p; tr '\\0' '\\n' < $p/environ | grep ^LANG=; break; }; done 2>/dev/null",
        Duration::from_secs(120),
    )?;
    // The pointer away from the menu bar's corner, where it would hide the
    // logo.
    if let Ok(mut monitor) = UnixStream::connect(&socket) {
        let _ = monitor.write_all(b"mouse_move 640 400\n");
        thread::sleep(Duration::from_secs(1));
    }
    let png = dir.join("setup-test-desktop.png");
    let drawn = {
        let mut monitor = UnixStream::connect(&socket).map_err(|e| format!("QEMU monitor: {e}"))?;
        settled_picture(
            &mut |line| {
                monitor
                    .write_all(format!("{line}\n").as_bytes())
                    .map_err(|e| format!("QEMU monitor: {e}"))
            },
            &png,
        )?
    };
    check(
        "a first login gets its desktop, with the panel along the top",
        drawn,
        "see setup-test-desktop.png",
    );
    check(
        "the login screen lets the new account in, in its language",
        out.contains("ada") && out.contains("LANG=pt_BR.UTF-8"),
        &out,
    );
    println!("        desktop: {}", png.display());
    // The panel starts this one applet only when cosmic-notifications has
    // answered it, which a first login, slower than any other, is the hardest
    // on. Without that answer 1.9.0 could lose every other applet too.
    let out = guest.run(
        "for i in {1..60}; do for p in /proc/[0-9]*; do \
         [[ $(tr '\\0' ' ' < $p/cmdline) == *cosmic-applet-notifications* ]] && \
         print notifications-up && break 2; done 2>/dev/null; sleep 1; done",
        Duration::from_secs(120),
    )?;
    check(
        "a first login has its notifications in the panel",
        out.contains("notifications-up"),
        &out,
    );
    guest.type_line("poweroff")?;
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    drop(guest);

    println!("boot 2: the disk asks for the person's passphrase");
    let mut guest = start(&socket)?;
    let asked = guest.wait_for(prompt, boot_timeout);
    check("it asks", asked, &guest.output());
    guest.type_line(DEV_USER)?;
    let up = guest.wait_for("reached target default", boot_timeout);
    check("the person's passphrase opens it", up, &guest.output());

    // Nobody is signed in: the power button is hidelogin's, and there is no
    // one to ask. How a virtual machine is told to shut down.
    let _ = guest.wait_for("hidelogin: watching", minute);
    thread::sleep(Duration::from_secs(10));
    let mut monitor = UnixStream::connect(&socket).map_err(|e| e.to_string())?;
    let _ = monitor.write_all(b"system_powerdown\n");
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    check(
        "at the login screen, the power button shuts the machine down",
        guest.exited(),
        &guest.output(),
    );
    drop(monitor);
    drop(guest);
    let _ = fs::remove_file(&socket);

    if failures.is_empty() {
        let _ = fs::remove_file(&disk);
        println!("{}: first-boot setup sets the machine up", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// A machine without the console its kernel was told of: the serial port,
/// which these images name last and most computers do not have. The screen
/// has to take its place, with the keyboard, and the boot go on. Nothing of
/// that machine can be read from here but whether it still runs, so a file
/// is made on it by its own keyboard, and looked for with a serial port.
fn console_test(args: &[String]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let arch = find_arch(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    build_image(arch, MINIMAL, image_version()?, "", None)?;
    let disk = dir.join("console-test.raw");
    install_disk(arch, MINIMAL, &disk)?;

    let socket = env::temp_dir().join(format!("hideos-console-{}", process::id()));
    let _ = fs::remove_file(&socket);
    let mut command = disk_qemu(arch, MINIMAL, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()));
    without_serial_port(arch, &mut command, &dir)?;
    command
        .arg("-monitor")
        .arg(format!("unix:{},server,nowait", socket.display()))
        .stdin(Stdio::null());
    println!("boot 1: no serial port, typing on the screen's console");
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", arch.qemu))?;
    let started = Instant::now();
    let mut gone = None;
    // Typed again and again: when the shell is there to read it, nothing
    // says. The last line turns the machine off, once the file is there.
    while started.elapsed() < arch.timeout.max(Duration::from_secs(180)) {
        thread::sleep(Duration::from_secs(10));
        if let Ok(Some(status)) = child.try_wait() {
            gone = Some(status);
            break;
        }
        let Ok(mut monitor) = UnixStream::connect(&socket) else {
            continue;
        };
        for c in "cat /proc/consoles > /var/by-keyboard && sync && poweroff".chars() {
            let _ = monitor.write_all(format!("sendkey {}\n", qcode(c)?).as_bytes());
            thread::sleep(Duration::from_millis(150));
        }
        let _ = monitor.write_all(b"sendkey ret\n");
        thread::sleep(Duration::from_millis(500));
    }
    if gone.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = fs::remove_file(&socket);

    println!("boot 2: with a serial port, looking for what was typed");
    // Another machine to the firmware: with other devices in it the disk has
    // another address, and what it wrote down of the last one would send it
    // to the network and to its own shell first.
    fresh_firmware_variables(&dir);
    let mut guest = Guest::boot_with(arch, &dir, &disk, false, None)?;
    if !guest.wait_for("reached target default", arch.timeout) {
        return Err(format!("the disk did not boot:\n{}", guest.output()));
    }
    guest.shell()?;
    let out = guest.run(
        "cat /var/by-keyboard; print status=$?",
        Duration::from_secs(60),
    )?;
    if !out.contains("status=0") {
        return Err(match gone {
            Some(_) => "without a serial port the machine ended before its keyboard could be \
                        used: the boot failed"
                .to_owned(),
            None => "without a serial port nothing typed on the screen arrived".to_owned(),
        });
    }
    println!("  ok    without a serial port it boots, and the screen is the console");
    // `C` marks the one that is /dev/console.
    let consoles: Vec<&str> = out
        .lines()
        .filter(|l| l.contains("tty") || l.contains("hvc"))
        .collect();
    if !consoles.iter().any(|l| l.starts_with("hvc0")) {
        return Err(format!(
            "the kernel does not write to the virtio console: {consoles:?}"
        ));
    }
    println!("  ok    the kernel writes to the virtio console too");
    // On x86 the driver takes the port's name whether or not there is one.
    if arch.name == "aarch64" && consoles.iter().any(|l| l.starts_with(arch.console)) {
        return Err(format!(
            "the machine had a serial port, so this proved nothing: {consoles:?}"
        ));
    }
    installer_console_test(arch, args)
}

/// The machine of `command`, complete but for its monitor, as one without a
/// serial port: a screen, a keyboard, and the virtio console, which is all
/// that Apple's hypervisor gives a virtual machine.
///
/// QEMU's aarch64 machine has its port even with `-serial none`: a real one,
/// with nothing behind it. What the guest knows of the machine's own devices
/// is what QEMU describes to it, so it gets that description with the port
/// under a name that no driver knows. Without ACPI, whose tables would name
/// the port again.
fn without_serial_port(arch: Arch, command: &mut Command, dir: &Path) -> Result<(), String> {
    let log = dir.join("console-test-hvc0.log");
    let screen = match arch.name {
        "aarch64" => "virtio-gpu-pci",
        _ => "virtio-vga",
    };
    command
        .args(["-vga", "none", "-device", screen])
        .args(["-display", "none", "-serial", "none"])
        .args(["-device", "virtio-serial-pci", "-chardev"])
        .arg(format!("file,id=virtcon,path={}", log.display()))
        .args(["-device", "virtconsole,chardev=virtcon"]);
    if arch.name != "aarch64" {
        return Ok(());
    }
    command
        .args(["-device", "qemu-xhci", "-device", "usb-kbd"])
        .args(["-machine", "acpi=off"]);
    let description = dir.join("no-serial-port.dtb");
    let failed = |e: std::io::Error| format!("{}: {e}", description.display());
    let status = Command::new(arch.qemu)
        .args(command.get_args())
        .arg("-machine")
        .arg(format!("dumpdtb={}", description.display()))
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("could not start {}: {e}", arch.qemu))?;
    if !status.success() {
        return Err(format!("QEMU did not describe its machine: {status}"));
    }
    let described = fs::read(&description).map_err(failed)?;
    fs::write(&description, hide_serial_port(&described)?).map_err(failed)?;
    command.arg("-dtb").arg(&description);
    Ok(())
}

/// A device tree whose serial port no driver knows, and as long as what is
/// in it: QEMU writes out the megabyte it has for one, and with one so long
/// given back to it there is no room for what it adds.
fn hide_serial_port(tree: &[u8]) -> Result<Vec<u8>, String> {
    const PORT: &[u8] = b"arm,pl011\0arm,primecell\0";
    const HIDDEN: &[u8] = b"off,pl011\0off,primecell\0";
    const MAGIC: u32 = 0xd00d_feed;
    let field = |at: usize| -> Option<u32> {
        let bytes = tree.get(at..at + 4)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    };
    // Where the structure and the strings start, and how long each is.
    let ends = || {
        Some((
            field(8)?.checked_add(field(36)?)?,
            field(12)?.checked_add(field(32)?)?,
        ))
    };
    let (structure, strings) = match (field(0), ends()) {
        (Some(MAGIC), Some(ends)) => ends,
        _ => return Err("QEMU's description of the machine is no device tree".to_owned()),
    };
    let end = structure.max(strings);
    let mut tree = tree
        .get(..end as usize)
        .ok_or("QEMU's device tree is cut short")?
        .to_vec();
    tree[4..8].copy_from_slice(&end.to_be_bytes());
    let ports: Vec<usize> = tree
        .windows(PORT.len())
        .enumerate()
        .filter(|(_, bytes)| *bytes == PORT)
        .map(|(at, _)| at)
        .collect();
    if ports.is_empty() {
        return Err("QEMU's device tree has no serial port to hide".to_owned());
    }
    for at in ports {
        tree[at..at + HIDDEN.len()].copy_from_slice(HIDDEN);
    }
    Ok(tree)
}

/// The installer on a machine without a serial port, an empty disk and a
/// keyboard: it asks on the screen, and takes no for an answer. Nothing can
/// be read from here, so what tells is when the machine turns off: not
/// before it is answered — an installer that cannot write its questions ends
/// at once — and soon after.
fn installer_console_test(arch: Arch, args: &[String]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let medium = installer(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    let disk = dir.join("installer-console-test.raw");
    let _ = fs::remove_file(&disk);
    fresh_firmware_variables(&dir);
    fs::File::create(&disk)
        .and_then(|f| f.set_len(DISK_SIZE))
        .map_err(|e| format!("creating {}: {e}", disk.display()))?;
    let socket = env::temp_dir().join(format!("hideos-installer-console-{}", process::id()));
    let _ = fs::remove_file(&socket);
    let mut command = disk_qemu(arch, MINIMAL, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .arg("-drive")
        .arg(format!(
            "if=virtio,format=raw,readonly=on,file={}",
            medium.display()
        ));
    without_serial_port(arch, &mut command, &dir)?;
    command
        .arg("-monitor")
        .arg(format!("unix:{},server,nowait", socket.display()))
        .stdin(Stdio::null());
    println!("boot 3: the installer, with no serial port");
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", arch.qemu))?;
    let gone_within = |child: &mut process::Child, limit: Duration| {
        let started = Instant::now();
        while started.elapsed() < limit {
            if !matches!(child.try_wait(), Ok(None)) {
                return true;
            }
            thread::sleep(Duration::from_millis(500));
        }
        false
    };
    let early = gone_within(&mut child, arch.timeout.max(Duration::from_secs(120)));
    let mut ended = false;
    if !early {
        if let Ok(mut monitor) = UnixStream::connect(&socket) {
            // The disk Enter chooses; no; turn the machine off.
            for key in ["ret", "n", "ret", "ret"] {
                let _ = monitor.write_all(format!("sendkey {key}\n").as_bytes());
                thread::sleep(Duration::from_secs(2));
            }
        }
        ended = gone_within(&mut child, Duration::from_secs(60));
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_file(&socket);
    let _ = fs::remove_file(&disk);
    if early {
        return Err("without a serial port the installer ended before it was answered".to_owned());
    }
    if !ended {
        return Err("without a serial port the installer took no answer".to_owned());
    }
    println!("  ok    without a serial port the installer asks on the screen");
    Ok(())
}

fn net_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    build_image(arch, MINIMAL, image_version()?, "", None)?;
    let disk = dir.join("net-test.raw");
    install_disk(arch, MINIMAL, &disk)?;
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);

    let mut guest = Guest::boot_with(arch, &dir, &disk, false, None)?;
    if !guest.wait_for("reached target default", arch.timeout) {
        return Err(format!("the disk did not boot:\n{}", guest.output()));
    }
    guest.shell()?;
    let out = guest.run(
        "for i in {1..60}; do [[ $(nmcli -c no -t -f STATE general) == connected ]] && break; \
         sleep 1; done; nmcli -c no -t -f STATE general; nmcli -c no -t -f TYPE,STATE device",
        Duration::from_secs(90),
    )?;
    check(
        "NetworkManager connects the wired port by itself",
        out.lines().any(|l| l.trim() == "connected") && out.contains("ethernet:connected"),
        &out,
    );
    // Every boot shows this, where the port without a network is one boot in
    // twenty: events replayed before udevd listens are lost.
    // Looked at only now: the default target waits for neither of the two.
    let boot = guest.output();
    let ready = boot.find("oxinit: udevd forked and is ready");
    let trigger = boot.find("oxinit: started udev-trigger");
    check(
        "udevd listens before the devices are announced again",
        ready.is_some() && trigger.is_some() && ready < trigger,
        &format!("udevd ready at {ready:?}, udev-trigger started at {trigger:?}"),
    );
    let out = guest.run("cat /etc/resolv.conf", minute)?;
    check(
        "it writes /etc/resolv.conf with the DHCP server's DNS",
        out.contains("nameserver 10.0.2.3"),
        &out,
    );
    let out = guest.run("getent ahosts github.com | head -1", minute)?;
    check(
        "names resolve",
        out.split_whitespace()
            .next()
            .is_some_and(|a| a.parse::<std::net::IpAddr>().is_ok()),
        &out,
    );
    let out = guest.run("iwctl device list >/dev/null; print iwctl=$?", minute)?;
    check("iwd answers on the bus", out.contains("iwctl=0"), &out);
    // The console up to here, before the log is printed on it.
    let console = without_kernel_messages(&guest.output());
    let out = guest.run("oxctl logs networkmanager | tail -3", minute)?;
    check(
        "NetworkManager logs to oxlogd, not the console",
        out.contains("<info>") && !console.contains("<info>"),
        &out,
    );
    drop(guest);
    let _ = fs::remove_file(&disk);

    if failures.is_empty() {
        println!("{}: the network comes up", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// Suspend and hibernation on an installed Minimal: the RTC wakes it from
/// suspend; after hibernation QEMU exits, starts again, and the same
/// session is back — with what it had in /tmp, which is memory only.
fn power_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    build_image(arch, MINIMAL, image_version()?, "", None)?;
    let disk = dir.join("power-test.raw");
    install_disk(arch, MINIMAL, &disk)?;
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);

    let mut guest = Guest::boot_with(arch, &dir, &disk, false, None)?;
    if !guest.wait_for("reached target default", arch.timeout) {
        return Err(format!("the disk did not boot:\n{}", guest.output()));
    }
    guest.shell()?;
    let out = guest.run(
        "swapon --show=NAME --noheadings; print resume=$(cat /sys/power/resume)",
        minute,
    )?;
    check(
        "the swap file is on, and the kernel knows where to hibernate",
        out.contains("/swap/swapfile") && !out.contains("resume=0:0"),
        &out,
    );

    let out = guest.run(
        "rtcwake -m mem -s 5 >/dev/null; print rtcwake=$?; dmesg | grep -c 'PM: suspend exit'",
        minute,
    )?;
    check(
        "it suspends, and the clock wakes it",
        out.contains("rtcwake=0") && out.lines().any(|l| l.trim() == "1"),
        &out,
    );

    let marker = format!("hibernated-{}", std::process::id());
    guest.run(&format!("print {marker} > /tmp/marker; sync"), minute)?;
    // shutdown, not platform: QEMU's firmware has no S4 to enter.
    guest.type_line("print shutdown > /sys/power/disk; print disk > /sys/power/state")?;
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < Duration::from_secs(300) {
        thread::sleep(Duration::from_millis(300));
    }
    check(
        "it hibernates and powers off",
        guest.exited(),
        &guest.output(),
    );
    drop(guest);

    let mut guest = Guest::boot_with(arch, &dir, &disk, false, None)?;
    let resumed = guest.wait_for("looking for a hibernated system", arch.timeout);
    // The session that hibernated: its shell, its /tmp. A fresh boot
    // would have neither, and would say `seal ok`.
    let out = if resumed {
        thread::sleep(Duration::from_secs(5));
        guest.run("cat /tmp/marker", minute).unwrap_or_default()
    } else {
        String::new()
    };
    check(
        "it resumes the same session, not a new boot",
        out.contains(&marker) && !guest.output().contains("seal ok"),
        &format!("{out}\n{}", guest.output()),
    );
    drop(guest);
    let _ = fs::remove_file(&disk);

    if failures.is_empty() {
        println!("{}: suspend and hibernation work", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// Lays out an installer medium in the builder: GPT, an ESP with the boot
/// manager, the installer's UKI and the recovery system the installer puts
/// on the disk it installs, and the payload, raw, in a partition
/// named hideos-payload — a tar archive is read as it is, and a FAT file
/// could not hold a payload over 4 GiB.
const INSTALLER_SCRIPT: &str = r#"set -eu
out=$1; uki=$2; manager=$3; payload=$4; boot=$5; recovery=$6; extensions=$7
mib() { echo $(( ($(stat -c %s "$1") + 1048575) / 1048576 )); }
esp_mib=$(( $(mib "$uki") + $(mib "$manager") + $(mib "$recovery") + 64 ))
payload_mib=$(( $(mib "$payload") + 1 ))
ext_mib=0
[ "$extensions" = - ] || ext_mib=$(( $(mib "$extensions") + 1 ))
rm -f "$out"
truncate -s $(( 1 + esp_mib + payload_mib + ext_mib + 1 ))M "$out"
sgdisk --clear     --new=1:1M:+${esp_mib}M --typecode=1:ef00 --change-name=1:hideos-installer     --new=2:0:+${payload_mib}M --typecode=2:8300 --change-name=2:hideos-payload     "$out" >/dev/null
# The system extensions published for the payload's image, raw like it:
# the installer adds those the machine needs.
if [ "$extensions" != - ]; then
    sgdisk --new=3:0:+${ext_mib}M --typecode=3:8300 --change-name=3:hideos-extensions "$out" >/dev/null
fi
esp=$(mktemp -u)
mkfs.vfat -C -F 32 -n HIDEOS "$esp" $(( esp_mib * 1024 )) >/dev/null
mmd -i "$esp" ::EFI ::EFI/BOOT ::EFI/Linux ::EFI/hideos ::loader
mcopy -i "$esp" "$manager" "::EFI/BOOT/$boot"
mcopy -i "$esp" "$uki" ::EFI/Linux/hideos-installer.efi
mcopy -i "$esp" "$recovery" ::EFI/hideos/recovery.efi
printf 'timeout 0
' > "$esp.conf"
mcopy -i "$esp" "$esp.conf" ::loader/loader.conf
dd if="$esp" of="$out" bs=1M seek=1 conv=notrunc status=none
dd if="$payload" of="$out" bs=1M seek=$(( 1 + esp_mib )) conv=notrunc status=none
[ "$extensions" = - ] || dd if="$extensions" of="$out" bs=1M seek=$(( 1 + esp_mib + payload_mib )) conv=notrunc status=none
rm -f "$esp" "$esp.conf"
"#;

/// Builds an installer medium for `--edition` (Minimal by default): the
/// installer is always Minimal's.
fn installer(args: &[String]) -> Result<PathBuf, String> {
    let arch = find_arch(args)?;
    let edition = find_edition(args)?;
    let version = image_version()?;
    build_image(arch, MINIMAL, version, "", None)?;
    if edition.name != MINIMAL.name {
        build_image(arch, edition, version, "", None)?;
    }
    let minimal = image_dir(MINIMAL, arch)?;
    let payload = image_dir(edition, arch)?.join("payload.tar");
    // Without the extensions — NVIDIA's driver — for a virtual machine,
    // which has no such GPU: the same images, packed a second time.
    let bare = args.iter().any(|a| a == "--no-extensions");
    let suffix = if bare { "-vm" } else { "" };
    let out = workspace_root()?.join("target/images").join(format!(
        "installer-{}-{}{suffix}.img",
        edition.name, arch.name
    ));
    let in_builder = |path: &Path| -> Result<String, String> {
        let root = workspace_root()?;
        let relative = path
            .strip_prefix(&root)
            .map_err(|_| format!("{} is outside the workspace", path.display()))?;
        Ok(format!("/src/{}", relative.display()))
    };
    let boot = if arch.name == "aarch64" {
        "BOOTAA64.EFI"
    } else {
        "BOOTX64.EFI"
    };
    // The payload image's extensions, built for it, in one tar.
    let extensions = if bare || extensions_of(edition, arch.name).is_empty() {
        None
    } else {
        let dir = image_dir(edition, arch)?;
        let digest = fs::read_to_string(dir.join("image.digest")).map_err(|e| e.to_string())?;
        let digest = digest.trim().trim_start_matches("sha256:").to_owned();
        let stage = dir.join("installer-extensions");
        let _ = fs::remove_dir_all(&stage);
        for name in extensions_of(edition, arch.name) {
            build_sysext(
                arch,
                name,
                &digest,
                true,
                &format!(
                    "/src/target/images/{}-{}/installer-extensions",
                    edition.name, arch.name
                ),
            )?;
        }
        let archive = dir.join("installer-extensions.tar");
        let mut tar = Command::new("tar");
        tar.arg("-cf").arg(&archive).arg("-C").arg(&stage);
        for name in extensions_of(edition, arch.name) {
            tar.arg(format!("{name}.sysext.oci.tar"));
        }
        run(&mut tar)?;
        Some(archive)
    };
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    run(builder_command(&runtime, &workspace_root()?, false)
        .args(["sh", "-c", INSTALLER_SCRIPT, "installer"])
        .arg(in_builder(&out)?)
        .arg(in_builder(&minimal.join("installer.efi"))?)
        .arg(in_builder(&minimal.join("bootmanager.efi"))?)
        .arg(in_builder(&payload)?)
        .arg(boot)
        .arg(in_builder(&minimal.join("recovery.efi"))?)
        .arg(match &extensions {
            Some(archive) => in_builder(archive)?,
            None => "-".to_owned(),
        }))?;
    println!("  medium  {}", out.display());
    Ok(out)
}

/// Windows's partitions as a Windows 11 install makes them, and what the
/// test leaves in them to find untouched: the ESP, the reserved partition,
/// the system volume (an NTFS boot sector and a marker), the recovery
/// partition — and 40 GiB free after them, as Disk Management's "Shrink
/// Volume" leaves it.
const FAKE_WINDOWS: &str = "printf 'label: gpt\\n\
size=100MiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name=\"EFI system partition\"\\n\
size=16MiB, type=E3C9E316-0B5C-4DB8-817D-F92DF00215AE, name=\"Microsoft reserved partition\"\\n\
size=20GiB, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name=\"Basic data partition\"\\n\
size=1GiB, type=DE94BBA4-06D1-4D40-A16A-BFD50179D6AC\\n' | sfdisk --quiet /dev/vda && \
for i in {1..50}; do [[ -e /dev/vda4 ]] && break; sleep 0.1; done; \
mkfs.vfat -F 32 -n SYSTEM /dev/vda1 >/dev/null && mkdir -p /tmp/w && mount /dev/vda1 /tmp/w && \
mkdir -p /tmp/w/EFI/Microsoft/Boot && tar -xOf /dev/vdb bootmgfw.efi > /tmp/w/EFI/Microsoft/Boot/bootmgfw.efi && \
umount /tmp/w && printf 'NTFS    ' | dd of=/dev/vda3 bs=1 seek=3 conv=notrunc 2>/dev/null && \
print 'windows data, untouched' | dd of=/dev/vda3 bs=512 seek=1 conv=notrunc 2>/dev/null && \
sync && print windows-made";

/// What the test checks Windows by: its partitions' places and types, and
/// the contents of its ESP and the start of its system volume.
const WINDOWS_PRINT: &str = "sfdisk --dump /dev/vda | grep -E '^/dev/vda[1-4] '; \
sha256sum /dev/vda1 | cut -c1-16; dd if=/dev/vda3 bs=1M count=1 2>/dev/null | sha256sum | cut -c1-16";

fn beside_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let medium = installer(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    let disk = dir.join("beside-test.raw");
    let _ = fs::remove_file(&disk);
    fresh_firmware_variables(&dir);
    fs::File::create(&disk)
        .and_then(|f| f.set_len(64 << 30))
        .map_err(|e| format!("creating {}: {e}", disk.display()))?;
    // The stand-in for Windows Boot Manager, hideBoot's test application
    // (recipes/system/test/test-bootmgfw.toml), out of hideforge's store.
    let bundle = dir.join("beside-windows.tar");
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    run(builder_command(&runtime, &workspace_root()?, false).args([
        "sh",
        "-c",
        &format!(
            "set -e; f() {{ cargo run --quiet --release --package hideforge -- --arch {} \"$@\"; }}; \
             f build test-bootmgfw; h=$(printf %.32s \"$(f hash test-bootmgfw)\"); \
             mkdir -p /src/target/hideboot; \
             cp /work/store/$h*-test-bootmgfw-*/usr/lib/hideboot-test/test-bootmgfw.efi /src/target/hideboot/",
            arch.name
        ),
    ]))?;
    let stand_in = workspace_root()?.join("target/hideboot/test-bootmgfw.efi");
    let stage = dir.join("beside-stage");
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    fs::copy(&stand_in, stage.join("bootmgfw.efi")).map_err(|e| e.to_string())?;
    run(Command::new("tar")
        .arg("-cf")
        .arg(&bundle)
        .arg("-C")
        .arg(&stage)
        .arg("bootmgfw.efi"))?;

    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);
    let boot_timeout = arch.timeout.max(Duration::from_secs(300));

    println!("Windows's disk, laid out by Minimal from RAM");
    let (kernel, initrd) = ram_image(arch, &dir)?;
    let mut command = qemu(arch, MINIMAL);
    command
        .arg("-kernel")
        .arg(kernel)
        .arg("-initrd")
        .arg(initrd)
        .arg("-append")
        .arg(format!(
            "console={} rdinit=/usr/bin/oxinit panic=-1",
            arch.console
        ))
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .arg("-drive")
        .arg(format!(
            "if=virtio,format=raw,readonly=on,file={}",
            bundle.display()
        ));
    let mut guest = Guest::spawn(arch, command)?;
    if !guest.wait_for("reached target default", boot_timeout) {
        return Err(format!("Minimal did not start:\n{}", guest.output()));
    }
    guest.shell()?;
    let made = guest.run(FAKE_WINDOWS, minute)?;
    if !made.contains("windows-made") {
        return Err(format!("the Windows disk was not made:\n{made}"));
    }
    let before = guest.run(WINDOWS_PRINT, minute)?;
    guest.type_line("poweroff")?;
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    drop(guest);

    println!("the installer, beside it");
    let mut command = disk_qemu(arch, MINIMAL, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .arg("-drive")
        .arg(format!(
            "if=virtio,format=raw,readonly=on,file={}",
            medium.display()
        ));
    let mut guest = Guest::spawn(arch, command)?;
    let answer = |guest: &mut Guest, prompt: &str, text: &str| -> Result<bool, String> {
        if !guest.wait_for(prompt, boot_timeout) {
            return Ok(false);
        }
        guest.type_line(text)?;
        thread::sleep(Duration::from_millis(500));
        Ok(true)
    };
    let listed = answer(&mut guest, "Install on which disk?", "1")?;
    check(
        "the installer says the disk holds Windows",
        listed && guest.output().contains("  Windows"),
        &guest.output(),
    );
    let offered = guest.wait_for("1) Install beside Windows", boot_timeout)
        && answer(&mut guest, "Which? [1-2]", "1")?;
    check(
        "it offers the free space beside Windows",
        offered
            && guest
                .output()
                .contains("beside Windows, which stays as it is"),
        &guest.output(),
    );
    let mut asked = true;
    for (prompt, text) in [
        ("Encrypt the disk?", "n"),
        ("Your login name: ", DEV_USER),
        ("Your password: ", DEV_USER),
        ("Your password, again: ", DEV_USER),
    ] {
        asked &= answer(&mut guest, prompt, text)?;
    }
    let installed = asked && guest.wait_for("hideOS is installed.", Duration::from_secs(1200));
    let output = guest.output();
    check(
        "it installs in the free space, with an entry first in the firmware's boot order",
        installed
            && output.contains("partitioning the free space")
            && output.contains("first in the firmware's order"),
        &output,
    );
    answer(&mut guest, "Press Enter to turn the machine off.", "")?;
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    drop(guest);

    println!("the disk, from the firmware's boot order");
    let mut guest = Guest::boot_with(arch, &dir, &disk, false, None)?;
    let up = guest.wait_for("reached target default", boot_timeout);
    check("hideOS boots beside Windows", up, &guest.output());
    if up {
        guest.shell()?;
        let after = guest.run(WINDOWS_PRINT, minute)?;
        check(
            "Windows's partitions and their contents are as they were",
            after == before && before.lines().count() == 6,
            &format!("before:\n{before}\nafter:\n{after}"),
        );
        // The variables through a pipe: an efivarfs file's size is not its
        // contents', and uutils' od skips by the size.
        let out = guest.run(
            "v=/sys/firmware/efi/efivars; g=8be4df61-93ca-11d2-aa0d-00e098032b8c; \
             current=$(cat $v/BootCurrent-$g | od -An -tx2 -j4 -N2 | tr -d ' '); \
             first=$(cat $v/BootOrder-$g | od -An -tx2 -j4 -N2 | tr -d ' '); \
             print current=$current first=$first; \
             tr -d '\\0' < $v/Boot${(U)current}-$g | grep -c hideOS; \
             ls $v | grep -E '^Boot' | tr '\\n' ' '; \
             sfdisk --dump /dev/vda | grep -c hideos",
            minute,
        )?;
        let same = out
            .lines()
            .find_map(|l| l.strip_prefix("current="))
            .and_then(|l| l.split_once(" first="))
            .is_some_and(|(current, first)| current == first && !current.is_empty());
        let clock = guest.run(
            "cat /etc/hide/clock.conf; cat /var/log/oxinit/setup.log 2>/dev/null | grep -c 'local time'",
            minute,
        )?;
        let console = guest.output();
        check(
            "the hardware clock is read as local time, as Windows keeps it",
            clock.contains("hardware-clock = local")
                && (console.contains("hardware clock read as local time")
                    || clock
                        .lines()
                        .any(|l| l.trim().parse::<u32>().is_ok_and(|n| n > 0))),
            &clock,
        );
        check(
            "the firmware booted hideOS's own entry, first in its order",
            same && out.lines().filter(|l| l.trim() == "1").count() >= 1,
            &out,
        );
        // As Settings' Startup Disk asks hideupd, over the bus: what starts,
        // then "Restart in Windows", Windows for the next start only.
        let out = guest.run(
            "call() { m=$1; shift; dbus-send --system --print-reply --dest=os.hide.Update1 \
             /os/hide/Update1 os.hide.Update1.$m \"$@\"; }; \
             call StartupDisk; call SetStartupDisk string:windows boolean:true",
            minute,
        )?;
        check(
            "hideBoot found Windows, and Startup Disk chooses it for the next start",
            out.contains("Windows: found by hideBoot") && out.contains("starts next, once"),
            &out,
        );
        guest.type_line("reboot")?;
        let started = Instant::now();
        while !guest.exited() && started.elapsed() < minute {
            thread::sleep(Duration::from_millis(200));
        }
        drop(guest);

        println!("Windows, once");
        let mut guest = Guest::boot_with(arch, &dir, &disk, false, None)?;
        let windows = guest.wait_for("Windows Boot Manager stand-in started", boot_timeout);
        check(
            "hideBoot starts Windows Boot Manager from Windows's ESP",
            windows
                && guest
                    .output()
                    .contains("\\EFI\\Microsoft\\Boot\\bootmgfw.efi"),
            &guest.output(),
        );
        let started = Instant::now();
        while !guest.exited() && started.elapsed() < minute {
            thread::sleep(Duration::from_millis(200));
        }
        drop(guest);

        println!("and hideOS after it");
        let mut guest = Guest::boot_with(arch, &dir, &disk, false, None)?;
        let up = guest.wait_for("reached target default", boot_timeout);
        check(
            "once means once: the next start is hideOS's",
            up && !guest.output().contains("stand-in started"),
            &guest.output(),
        );
        if up {
            guest.shell()?;
            guest.type_line("poweroff")?;
            let started = Instant::now();
            while !guest.exited() && started.elapsed() < minute {
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
    // Whichever guest is left, stopped as it goes out of scope.

    let _ = fs::remove_file(&bundle);
    if failures.is_empty() {
        let _ = fs::remove_file(&disk);
        println!("{}: hideOS installs beside Windows", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// The installer, driven as a person would: answers typed on its console.
/// Then the disk it made boots, opened with the recovery key it showed.
/// The Workstation's installer, which leaves the rest to first-boot
/// setup: it asks for the disk and whether to encrypt it, nothing more, and
/// the disk it writes opens with its setup key and starts hidesetup.
fn installer_setup_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let edition = find_edition(args)?;
    let medium = installer(args)?;
    let dir = image_dir(edition, arch)?;
    let disk = dir.join("installer-test.raw");
    let _ = fs::remove_file(&disk);
    // A new machine: the installer boots on Minimal's firmware variables,
    // which the last test's install left an entry in for a disk that is
    // gone — first in the boot order, it sends the firmware to its shell.
    fresh_firmware_variables(&image_dir(MINIMAL, arch)?);
    fresh_firmware_variables(&dir);
    fs::File::create(&disk)
        .and_then(|f| f.set_len(DISK_SIZE))
        .map_err(|e| format!("creating {}: {e}", disk.display()))?;
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);
    let boot_timeout = arch.timeout.max(Duration::from_secs(300));

    let mut command = disk_qemu(arch, MINIMAL, &image_dir(MINIMAL, arch)?, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .arg("-drive")
        .arg(format!(
            "if=virtio,format=raw,readonly=on,file={}",
            medium.display()
        ));
    let mut guest = Guest::spawn(arch, command)?;
    let mut asked = true;
    for (prompt, text) in [
        ("Install on which disk?", "1"),
        ("Install hideOS on it?", ""),
        ("Encrypt the disk?", "y"),
    ] {
        // A question that never comes ends the test, rather than the
        // answers going to whatever is on the screen.
        asked = guest.wait_for(prompt, boot_timeout);
        if !asked {
            break;
        }
        guest.type_line(text)?;
        thread::sleep(Duration::from_millis(500));
    }
    check(
        "the installer asks for the disk and whether to encrypt it",
        asked,
        &guest.output(),
    );
    if !asked {
        return Err(format!("{}: the installer did not ask", arch.name));
    }
    let installed = guest.wait_for("the first start sets it up", Duration::from_secs(1500));
    let output = guest.output();
    check(
        "it installs, asking for no passphrase and no account",
        installed && !output.contains("Disk passphrase:") && !output.contains("login name"),
        &output,
    );
    if guest.wait_for("Press Enter to turn the machine off.", minute) {
        guest.type_line("")?;
    }
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    drop(guest);

    let mut command = disk_qemu(arch, edition, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .args(DESKTOP_DEVICES);
    let mut guest = Guest::spawn(arch, command)?;
    let up = guest.wait_for("reached target default", boot_timeout);
    check(
        "the disk opens with its setup key, nothing asked",
        up && !guest.output().contains("Passphrase for the hideOS disk"),
        &guest.output(),
    );
    if up {
        guest.shell()?;
        let out = guest.run(
            "for i in {1..120}; do for p in /proc/[0-9]*; do [[ $(<$p/comm) == hidesetup ]] \
             && print setup-up && break 2; done 2>/dev/null; sleep 1; done; \
             hide status; ls /var/lib/hide/setup-done",
            Duration::from_secs(300),
        )?;
        check(
            "first-boot setup starts, on an encrypted disk with no account",
            out.contains("setup-up")
                && out.contains("encrypted (LUKS2)")
                && out.contains("setup key")
                && out.contains("No such file"),
            &out,
        );
    }
    drop(guest);

    if failures.is_empty() {
        let _ = fs::remove_file(&disk);
        println!(
            "{}: the {} installer leaves the rest to first-boot setup",
            arch.name, edition.name
        );
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// The Workstation installed with nothing typed: this test is the program
/// that runs the machine, on the port `hide::unattended` describes. First a
/// disk that is not there, which has to be refused; then the empty one.
fn host_install_test(args: &[String]) -> Result<(), String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    let arch = find_arch(args)?;
    let edition = *EDITIONS
        .iter()
        .find(|e| e.name == "workstation")
        .ok_or("there is no workstation edition")?;
    let mut of_workstation = args.to_vec();
    of_workstation.extend(["--edition", "workstation", "--no-extensions"].map(str::to_owned));
    let medium = installer(&of_workstation)?;
    let minimal = image_dir(MINIMAL, arch)?;
    let dir = image_dir(edition, arch)?;
    let disk = dir.join("host-install-test.raw");
    let _ = fs::remove_file(&disk);
    fs::File::create(&disk)
        .and_then(|f| f.set_len(DISK_SIZE))
        .map_err(|e| format!("creating {}: {e}", disk.display()))?;
    let socket = env::temp_dir().join(format!("hideos-host-install-{}", process::id()));

    // One start of the installer, answered `answer`: its lines, and whether
    // the machine turned itself off after the last.
    let install = |answer: &str| -> Result<(Vec<String>, bool), String> {
        fresh_firmware_variables(&minimal);
        let _ = fs::remove_file(&socket);
        let mut command = disk_qemu(arch, MINIMAL, &minimal, false)?;
        command
            .arg("-drive")
            .arg(format!("if=virtio,format=raw,file={}", disk.display()))
            .arg("-drive")
            .arg(format!(
                "if=virtio,format=raw,readonly=on,file={}",
                medium.display()
            ))
            .args(["-device", "virtio-serial-pci", "-chardev"])
            .arg(format!(
                "socket,id=host,path={},server=on,wait=off",
                socket.display()
            ))
            .args([
                "-device",
                "virtserialport,chardev=host,name=os.hide.Install1",
            ]);
        let mut guest = Guest::spawn(arch, command)?;
        let started = Instant::now();
        let port = loop {
            match UnixStream::connect(&socket) {
                Ok(port) => break port,
                Err(e) if started.elapsed() > Duration::from_secs(20) => {
                    return Err(format!("the port's socket: {e}"));
                }
                Err(_) => thread::sleep(Duration::from_millis(100)),
            }
        };
        port.set_read_timeout(Some(Duration::from_secs(600)))
            .map_err(|e| e.to_string())?;
        let mut writer = port.try_clone().map_err(|e| e.to_string())?;
        let mut lines = Vec::new();
        for line in BufReader::new(port).lines() {
            let Ok(line) = line else { break };
            if line.contains("\"asking\"") {
                writer
                    .write_all(format!("{answer}\n").as_bytes())
                    .map_err(|e| e.to_string())?;
            }
            let last = line.contains("\"done\"") || line.contains("\"failed\"");
            lines.push(line);
            if last {
                break;
            }
        }
        let started = Instant::now();
        while !guest.exited() && started.elapsed() < Duration::from_secs(60) {
            thread::sleep(Duration::from_millis(200));
        }
        Ok((lines, guest.exited()))
    };
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };

    let (lines, off) = install(r#"{"install":{"disk":"/dev/none","encrypt":true}}"#)?;
    check(
        "a disk that is not there is refused, and the machine turns off",
        off && lines.last().is_some_and(|l| l.contains("\"failed\"")),
        &lines.join("\n"),
    );
    let (lines, off) = install(r#"{"install":{"disk":"/dev/vda","encrypt":true}}"#)?;
    check(
        "the empty disk is offered, and installed on with nothing typed",
        off && lines
            .first()
            .is_some_and(|l| l.contains(r#""path":"/dev/vda""#) && l.contains(r#""empty":true"#))
            && lines.last().is_some_and(|l| l.contains("\"done\"")),
        &lines.join("\n"),
    );
    check(
        "it says how far it is",
        lines
            .iter()
            .filter(|l| l.contains("\"installing\""))
            .count()
            > 10,
        &lines.join("\n"),
    );
    let _ = fs::remove_file(&socket);

    fresh_firmware_variables(&dir);
    let mut command = disk_qemu(arch, edition, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .args(DESKTOP_DEVICES);
    let guest = Guest::spawn(arch, command)?;
    let up = guest.wait_for(
        "reached target default",
        arch.timeout.max(Duration::from_secs(300)),
    );
    check("the disk it wrote starts", up, &guest.output());
    drop(guest);

    // As hideCore starts it: no serial port, so nothing can be read, and a
    // reset that resets. Every other boot here turns one into QEMU exiting,
    // which looks the same as a power off: 0.2.4 of oxinit panicked in this
    // very shutdown, and no test saw it.
    let _ = fs::remove_file(&socket);
    let mut command = disk_qemu(arch, edition, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .args(DESKTOP_DEVICES)
        .args(["-action", "reboot=reset"])
        .args(["-display", "none", "-serial", "none", "-monitor"])
        .arg(format!("unix:{},server,nowait", socket.display()))
        .stdin(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", arch.qemu))?;
    let started = Instant::now();
    let mut off = false;
    // Pressed again and again: before hidelogin watches it, nobody does.
    while !off && started.elapsed() < arch.timeout.max(Duration::from_secs(180)) {
        thread::sleep(Duration::from_secs(20));
        if let Ok(mut monitor) = UnixStream::connect(&socket) {
            let _ = monitor.write_all(b"system_powerdown\n");
            thread::sleep(Duration::from_secs(1));
        }
        off = !matches!(child.try_wait(), Ok(None));
    }
    let _ = child.kill();
    let _ = child.wait();
    check(
        "without a serial port, the power button turns it off, and it stays off",
        off,
        "it was still running, or had started again",
    );
    let _ = fs::remove_file(&socket);
    let _ = fs::remove_file(&disk);
    if failures.is_empty() {
        println!("{}: the host installs without a question", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

fn installer_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    if find_edition(args)?.name != MINIMAL.name {
        return installer_setup_test(args);
    }
    let medium = installer(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    let disk = dir.join("installer-test.raw");
    let _ = fs::remove_file(&disk);
    fresh_firmware_variables(&dir);
    fs::File::create(&disk)
        .and_then(|f| f.set_len(DISK_SIZE))
        .map_err(|e| format!("creating {}: {e}", disk.display()))?;
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);
    let boot_timeout = arch.timeout.max(Duration::from_secs(300));

    // The empty disk first, so that it is the one the installer lists; the
    // firmware finds nothing to boot on it and boots the medium.
    let mut command = disk_qemu(arch, MINIMAL, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .arg("-drive")
        .arg(format!(
            "if=virtio,format=raw,readonly=on,file={}",
            medium.display()
        ));
    let mut guest = Guest::spawn(arch, command)?;
    let answer = |guest: &mut Guest, prompt: &str, text: &str| -> Result<bool, String> {
        if !guest.wait_for(prompt, boot_timeout) {
            return Ok(false);
        }
        guest.type_line(text)?;
        // Past the prompt before the next is looked for: two prompts can
        // share their beginning.
        thread::sleep(Duration::from_millis(500));
        Ok(true)
    };
    let mut asked = true;
    for (prompt, text) in [
        ("Install on which disk?", "1"),
        ("Install hideOS on it?", ""),
        ("Encrypt the disk?", "y"),
        ("Disk passphrase: ", DEV_DISK_PASSPHRASE),
        ("Disk passphrase, again: ", DEV_DISK_PASSPHRASE),
        ("Your login name: ", DEV_USER),
        ("Your password: ", DEV_USER),
        ("Your password, again: ", DEV_USER),
    ] {
        asked &= answer(&mut guest, prompt, text)?;
    }
    check(
        "the installer asks, and takes the answers",
        asked,
        &guest.output(),
    );
    let installed = guest.wait_for("hideOS is installed.", Duration::from_secs(1200));
    check("it installs", installed, &guest.output());
    // The key comes after that line and before this one.
    guest.wait_for("Press Enter once it is written down.", minute);
    let output = guest.output();
    let key = output
        .lines()
        .skip_while(|l| !l.contains("keep it away from this machine"))
        .map(str::trim)
        .find(|l| l.len() == 47 && l.matches('-').count() == 7)
        .unwrap_or_default()
        .to_owned();
    check("it shows a recovery key", !key.is_empty(), &output);
    answer(&mut guest, "Press Enter once it is written down.", "")?;
    answer(&mut guest, "Press Enter to turn the machine off.", "")?;
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    drop(guest);

    // The disk alone: the recovery key, not the passphrase, opens it.
    let mut guest = Guest::boot_tpm(arch, &dir, &disk, false, None)?;
    let asked = guest.wait_for("Passphrase for the hideOS disk", boot_timeout);
    guest.type_line(&key)?;
    let up = asked && guest.wait_for("reached target default", boot_timeout);
    check(
        "the installed disk boots, opened with the recovery key",
        up,
        &guest.output(),
    );
    if up {
        guest.shell()?;
        // A file in the home, for the reinstall below to keep.
        let out = guest.run(
            &format!(
                "getent passwd {DEV_USER}; hide status; \
                 echo kept > /home/{DEV_USER}/kept; chown {DEV_USER}: /home/{DEV_USER}/kept"
            ),
            minute,
        )?;
        check(
            "with the account it was given",
            out.contains(&format!("{DEV_USER}:x:1000")) && out.contains("encrypted (LUKS2)"),
            &out,
        );
        guest.type_line("poweroff")?;
        let started = Instant::now();
        while !guest.exited() && started.elapsed() < minute {
            thread::sleep(Duration::from_millis(200));
        }
    }
    drop(guest);

    // The recovery system the installer put on the ESP, reached the way a
    // person reaches it: a key held as hideBoot starts, then its entry.
    let mut command = disk_qemu(arch, MINIMAL, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()));
    let mut guest = Guest::spawn(arch, command)?;
    let started = Instant::now();
    let mut menu = false;
    while started.elapsed() < boot_timeout {
        // Not a digit and not Enter: the menu ignores it.
        guest.type_keys("j")?;
        thread::sleep(Duration::from_millis(150));
        if guest.output().contains("(recovery)") {
            menu = true;
            break;
        }
    }
    check(
        "hideBoot's menu lists the recovery system",
        menu,
        &guest.output(),
    );
    if menu {
        thread::sleep(Duration::from_millis(500));
        guest.type_keys("2")?;
        let recovery = guest.wait_for("hideOS recovery", boot_timeout);
        guest.type_line("1")?;
        let listed = guest.wait_for("Which one should start next?", minute);
        guest.type_line("1")?;
        let chosen = guest.wait_for("starts next.", minute);
        check(
            "the recovery system starts, and chooses what starts next",
            recovery && listed && chosen,
            &guest.output(),
        );
        guest.type_line("4")?;
        let started = Instant::now();
        while !guest.exited() && started.elapsed() < minute {
            thread::sleep(Duration::from_millis(200));
        }
    }
    drop(guest);

    // The installer again, on the disk it installed: a reinstall that
    // keeps /home. The medium is booted first by its boot index, since the
    // disk now boots by itself; it still lists second, so the disk is 1.
    let mut command = disk_qemu(arch, MINIMAL, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!(
            "if=none,id=disk,format=raw,file={}",
            disk.display()
        ))
        .args(["-device", "virtio-blk-pci,drive=disk"])
        .arg("-drive")
        .arg(format!(
            "if=none,id=medium,format=raw,readonly=on,file={}",
            medium.display()
        ))
        .args(["-device", "virtio-blk-pci,drive=medium,bootindex=0"]);
    let mut guest = Guest::spawn(arch, command)?;
    let mut asked = true;
    for (prompt, text) in [
        ("Install on which disk?", "1"),
        ("Reinstall it, keeping /home?", "y"),
        ("Disk passphrase or recovery key: ", DEV_DISK_PASSPHRASE),
        ("Your login name: ", DEV_USER),
        ("Your password: ", DEV_USER),
        ("Your password, again: ", DEV_USER),
    ] {
        asked &= answer(&mut guest, prompt, text)?;
    }
    let reinstalled = asked && guest.wait_for("/home is as it was.", Duration::from_secs(1200));
    check(
        "the installer reinstalls over hideOS, opening the disk it finds",
        reinstalled,
        &guest.output(),
    );
    answer(&mut guest, "Press Enter to turn the machine off.", "")?;
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    drop(guest);

    // QEMU's bootindex is passed to the firmware as a boot order it writes
    // into its variables, which leaves the disk out of the next boot: a
    // real machine's boot menu, choosing the stick, writes nothing. So the
    // variables start again, as a machine's would without the bootindex.
    fresh_firmware_variables(&dir);
    let mut guest = Guest::boot_tpm(arch, &dir, &disk, false, None)?;
    let asked = guest.wait_for("Passphrase for the hideOS disk", boot_timeout);
    guest.type_line(DEV_DISK_PASSPHRASE)?;
    let up = asked && guest.wait_for("reached target default", boot_timeout);
    let out = if up {
        guest.shell()?;
        guest.run(
            &format!("cat /home/{DEV_USER}/kept; stat -c %U /home/{DEV_USER}/kept"),
            minute,
        )?
    } else {
        guest.output()
    };
    check(
        "the reinstalled disk boots, and the home is still there, the account's",
        up && out.contains("kept") && out.contains(&format!("\n{DEV_USER}")),
        &out,
    );
    if up {
        guest.type_line("poweroff")?;
        let started = Instant::now();
        while !guest.exited() && started.elapsed() < minute {
            thread::sleep(Duration::from_millis(200));
        }
    }
    drop(guest);
    let _ = fs::remove_file(&disk);

    if failures.is_empty() {
        println!("{}: the installer installs", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// Builds `name` as a system extension for `image` (hex), signed or not,
/// into `output` (a directory under the workspace).
fn build_sysext(
    arch: Arch,
    name: &str,
    image: &str,
    signed: bool,
    output: &str,
) -> Result<(), String> {
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    let root = workspace_root()?;
    run(builder_command(&runtime, &root, false)
        .args([
            "cargo",
            "run",
            "--quiet",
            "--release",
            "--package",
            "hideforge",
            "--",
        ])
        .args(["--arch", arch.name, "sysext", name, "--image", image])
        .args(["--output", output])
        .args(if signed {
            &["--sign", DEV_KEYS][..]
        } else {
            &[][..]
        }))
}

/// System extensions on an installed Minimal: one unsigned, refused when
/// added; one built for another system image, added but left out at boot;
/// one signed for this image, merged over /usr; and that one again with
/// its record's signature damaged, left out.
/// The nvidia system extension, on a Workstation in QEMU, which has no
/// NVIDIA GPU: what can be checked without one. It is added and merged;
/// its modules are the running kernel's, indexed with the image's, and
/// load as far as finding no GPU; its userspace has every library it
/// links; and the desktop still comes up, drawn by Mesa, with NVIDIA's EGL
/// vendor beside Mesa's in libglvnd.
fn nvidia_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let edition = EDITIONS
        .iter()
        .copied()
        .find(|e| e.name == "workstation")
        .ok_or("no workstation edition")?;
    // Minimal installs it, as on a machine.
    build_image(arch, MINIMAL, image_version()?, "", None)?;
    build_image(arch, edition, image_version()?, "", None)?;
    let dir = image_dir(edition, arch)?;
    let image = fs::read_to_string(dir.join("image.digest")).map_err(|e| e.to_string())?;
    let image = image.trim().trim_start_matches("sha256:").to_owned();
    let local = dir.join("sysext");
    let _ = fs::remove_dir_all(&local);
    build_sysext(
        arch,
        "nvidia",
        &image,
        true,
        &format!("/src/target/images/workstation-{}/sysext/nvidia", arch.name),
    )?;
    // As the installer medium carries extensions: a raw tar of their OCI
    // archives, which the installer gives `hide install` when this machine
    // has an NVIDIA GPU. QEMU has none to show it, so the test names the
    // extension itself; finding the GPU is `hide::pci`'s, tested on the host.
    let bundle = dir.join("nvidia-bundle.tar");
    run(Command::new("tar")
        .arg("-cf")
        .arg(&bundle)
        .arg("-C")
        .arg(local.join("nvidia"))
        .arg("nvidia.sysext.oci.tar"))?;

    let disk = dir.join("nvidia-test.raw");
    fresh_firmware_variables(&dir);
    install_payload_with(
        arch,
        edition,
        &dir,
        &disk,
        &format!(
            "--user {DEV_USER} --password {DEV_USER} --extensions /dev/vdc --extension nvidia"
        ),
        Some(&bundle),
    )?;
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);
    let socket = monitor_path("nvidia-test.sock");
    let _ = fs::remove_file(&socket);
    let mut command = disk_qemu(arch, edition, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .args(DESKTOP_DEVICES)
        .arg("-monitor")
        .arg(format!("unix:{},server,nowait", socket.display()));
    let mut guest = Guest::spawn(arch, command)?;
    if !guest.wait_for(
        "reached target default",
        arch.timeout.max(Duration::from_secs(300)),
    ) {
        return Err(format!("the disk did not boot:\n{}", guest.output()));
    }
    guest.shell()?;
    println!("the first boot, the extension installed with the system");
    let out = guest.run(
        "hide ext list; release=$(uname -r); print release=$release; \
         modinfo -F version nvidia; modinfo -F vermagic nvidia; \
         modprobe -n -v nvidia-drm",
        minute,
    )?;
    let release = out
        .lines()
        .find_map(|l| l.strip_prefix("release="))
        .unwrap_or("?")
        .to_owned();
    check(
        "its modules are the running kernel's, and indexed with the image's",
        out.contains("nvidia")
            && out.contains("620.85.02")
            && out.contains(&format!("{release} "))
            && ["nvidia.ko", "nvidia-modeset.ko", "nvidia-drm.ko"]
                .iter()
                .all(|m| out.contains(m)),
        &out,
    );
    let out = guest.run(
        // Without its timestamp: the console reader leaves out lines that
        // look like the kernel's own.
        "modprobe nvidia; print exit=$?; dmesg | grep -m3 NVRM | sed 's/^\\[[^]]*\\] *//'",
        minute,
    )?;
    check(
        "nvidia.ko loads into the kernel as far as finding no GPU",
        // Accepted by the kernel — its format, symbols and vermagic — and
        // its init run, which finds no NVIDIA GPU in QEMU.
        out.contains("No such device")
            && out.contains("NVRM: No NVIDIA GPU found")
            && !out.contains("Unknown symbol")
            && !out.contains("Exec format"),
        &out,
    );
    let out = guest.run(
        "for f in /usr/lib/libEGL_nvidia.so.0 /usr/lib/libGLESv2_nvidia.so.2 \
         /usr/lib/libcuda.so.1 /usr/lib/libnvidia-ml.so.1 /usr/lib/libnvidia-egl-wayland.so.1 \
         /usr/lib/libnvidia-egl-gbm.so.1 /usr/lib/gbm/nvidia-drm_gbm.so /usr/bin/nvidia-smi; do \
         [[ -e $f ]] || print \"missing $f\"; ldd $f | grep 'not found'; done; \
         ls /usr/share/glvnd/egl_vendor.d; ls /usr/lib/firmware/nvidia/620.85.02 | head -n 2; \
         nvidia-smi; print smi=$?; modprobe -c | grep -E '^blacklist nouveau|^softdep nvidia'",
        minute,
    )?;
    check(
        "its userspace has every library it links, beside Mesa's in libglvnd",
        !out.contains("missing")
            && !out.contains("not found")
            && out.contains("10_nvidia.json")
            && out.contains("50_mesa.json")
            && out.contains("gsp_")
            && out.contains("couldn't communicate with the NVIDIA driver")
            && out.contains("blacklist nouveau")
            && out.contains("softdep nvidia"),
        &out,
    );
    // libglvnd tries NVIDIA's EGL first (10 before 50) and it finds no
    // NVIDIA device: the compositor and the applications must still get
    // Mesa's.
    log_in(&mut guest, &socket)?;
    let out = guest.run(
        "sleep 20; for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-panel ]] && \
         print panel-up && break; done 2>/dev/null; \
         for p in /proc/[0-9]*; do [[ $(<$p/comm) == cosmic-comp ]] && \
         grep -c libEGL_mesa $p/maps && break; done 2>/dev/null",
        Duration::from_secs(120),
    )?;
    check(
        "the desktop comes up, drawn by Mesa through libglvnd",
        out.contains("panel-up")
            && out
                .lines()
                .any(|l| l.trim().parse::<u32>().is_ok_and(|n| n > 0)),
        &out,
    );
    guest.type_line("poweroff")?;
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    drop(guest);
    let _ = fs::remove_file(&socket);

    if failures.is_empty() {
        let _ = fs::remove_file(&disk);
        let _ = fs::remove_file(&bundle);
        println!("{}: the nvidia extension merges and links", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

fn sysext_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    build_image(arch, MINIMAL, image_version()?, "", None)?;
    let image = fs::read_to_string(dir.join("image.digest")).map_err(|e| e.to_string())?;
    let image = image.trim().trim_start_matches("sha256:").to_owned();
    let out = format!("/src/target/images/minimal-{}/sysext", arch.name);
    let local = dir.join("sysext");
    let _ = fs::remove_dir_all(&local);
    for (sub, for_image, signed) in [
        ("right", image.as_str(), true),
        ("other", &"0".repeat(64)[..], true),
        ("unsigned", image.as_str(), false),
    ] {
        build_sysext(
            arch,
            "hello-sysext",
            for_image,
            signed,
            &format!("{out}/{sub}"),
        )?;
    }
    // The three, in one tar on a second disk; the guest unpacks it in /tmp.
    let bundle = dir.join("sysext-bundle.tar");
    run(Command::new("tar")
        .arg("-cf")
        .arg(&bundle)
        .arg("-C")
        .arg(&local)
        .args(["right", "other", "unsigned"]))?;

    let disk = dir.join("sysext-test.raw");
    install_disk(arch, MINIMAL, &disk)?;
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);
    let archive = |sub: &str| format!("oci-archive:/tmp/x/{sub}/hello-sysext.sysext.oci.tar");

    let boot = |second: Option<&Path>| -> Result<Guest, String> {
        let mut guest = Guest::boot_with(arch, &dir, &disk, false, second)?;
        if !guest.wait_for("reached target default", arch.timeout) {
            return Err(format!("the disk did not boot:\n{}", guest.output()));
        }
        guest.shell()?;
        Ok(guest)
    };

    println!("boot 1: adding");
    let mut guest = boot(Some(&bundle))?;
    guest.run(
        "mkdir -p /tmp/x && tar -xf /dev/vdb -C /tmp/x && print unpacked",
        minute,
    )?;
    let out = guest.run(
        &format!("hide ext add {}; print exit=$?", archive("unsigned")),
        minute,
    )?;
    check(
        "an unsigned extension is refused",
        out.contains("carries no signature") && !out.contains("exit=0"),
        &out,
    );
    let out = guest.run(
        &format!("hide ext add {}; print exit=$?", archive("other")),
        minute,
    )?;
    check(
        "one built for another image is added",
        out.contains("exit=0"),
        &out,
    );
    reboot(guest)?;

    println!("boot 2: built for another image");
    let mut guest = boot(Some(&bundle))?;
    let console = guest.output();
    let out = guest.run("command -v hello-sysext; hide ext list", minute)?;
    check(
        "it is left out at boot",
        console.contains("left out: built for sha256:0000")
            && !out.contains("/usr/bin/hello-sysext"),
        &format!("{out}\n{console}"),
    );
    guest.run(
        "mkdir -p /tmp/x && tar -xf /dev/vdb -C /tmp/x && print unpacked",
        minute,
    )?;
    let out = guest.run(
        &format!("hide ext add {}; print exit=$?", archive("right")),
        minute,
    )?;
    check(
        "the one for this image is added",
        out.contains("exit=0"),
        &out,
    );
    reboot(guest)?;

    println!("boot 3: merged");
    let mut guest = boot(None)?;
    let out = guest.run(
        "hello-sysext; hide ext list; touch /usr/bin/x; print touch=$?",
        minute,
    )?;
    check(
        "it is merged over /usr, read-only",
        out.contains("hello from a system extension")
            && out.contains("merged")
            && out.contains("touch=1"),
        &out,
    );
    // The record's signatures, each with its first hex digit changed: what an
    // attacker with root could do to the store. Each by its own digit: the
    // record has one for every image the extension was added for, and a digit
    // that differs in one may be the right one in another.
    let out = guest.run(
        "rec=/hideos/extensions/hello-sysext; \
         sed -i -e 's/^signature=0/signature=-/' -e 's/^signature=[^-]/signature=0/' \
         -e 's/^signature=-/signature=1/' $rec && print damaged",
        minute,
    )?;
    check("the record can be damaged", out.contains("damaged"), &out);
    reboot(guest)?;

    println!("boot 4: a damaged signature");
    let mut guest = boot(None)?;
    let console = guest.output();
    let out = guest.run("command -v hello-sysext; print checked", minute)?;
    check(
        "it is left out when the signature does not hold",
        console.contains("left out: hideOS did not sign it")
            && !out.contains("/usr/bin/hello-sysext"),
        &format!("{out}\n{console}"),
    );
    drop(guest);
    let _ = fs::remove_file(&disk);

    if failures.is_empty() {
        println!("{}: extensions merge only when they should", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// The development disk's passphrase: a disk image for QEMU.
const DEV_DISK_PASSPHRASE: &str = "hidedisk";

/// The encrypted root on an installed Minimal, with a software TPM.
fn crypt_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    build_image(arch, MINIMAL, image_version()?, "", None)?;
    let disk = dir.join("crypt-test.raw");
    install_disk_with(
        arch,
        MINIMAL,
        &disk,
        &format!("--encrypt {DEV_DISK_PASSPHRASE}"),
    )?;
    let tpm = dir.join("crypt-test.tpm");
    let _ = fs::remove_dir_all(&tpm);
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);
    let prompt = "Passphrase for the hideOS disk";
    let boot_timeout = arch.timeout.max(Duration::from_secs(300));

    // btrfs's magic, which an unencrypted root has 64 KiB in: the first
    // 64 MiB after the ESP must not have it anywhere.
    {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = fs::File::open(&disk).map_err(|e| e.to_string())?;
        let mut region = vec![0u8; 64 << 20];
        file.seek(SeekFrom::Start(513 << 20))
            .map_err(|e| e.to_string())?;
        file.read_exact(&mut region).map_err(|e| e.to_string())?;
        let plain = region.windows(8).any(|w| w == b"_BHRfS_M");
        check(
            "the root is not readable on the disk",
            !plain,
            "btrfs's magic found in the clear",
        );
    }

    println!("boot 1: a passphrase, then the key sealed to the TPM");
    let mut guest = Guest::boot_tpm(arch, &dir, &disk, false, Some(&tpm))?;
    let asked = guest.wait_for(prompt, boot_timeout);
    check("it asks for the passphrase", asked, &guest.output());
    guest.type_line("wrong")?;
    let refused = guest.wait_for("that passphrase opens nothing", minute);
    check("a wrong passphrase opens nothing", refused, &guest.output());
    guest.type_line(DEV_DISK_PASSPHRASE)?;
    let up = guest.wait_for("reached target default", boot_timeout);
    check("the right one boots it", up, &guest.output());
    if !up {
        return Err("the encrypted disk did not boot".into());
    }
    guest.shell()?;
    let out = guest.run(
        "for i in {1..30}; do hide status 2>/dev/null | grep -q 'key sealed to the TPM' && break; sleep 1; done; hide status",
        minute,
    )?;
    check(
        "the first boot seals the key to the TPM",
        out.contains("opened by passphrase") && out.contains("key sealed to the TPM"),
        &out,
    );
    guest.type_line("poweroff")?;
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    drop(guest);

    println!("boot 2: the TPM opens it");
    let guest = Guest::boot_tpm(arch, &dir, &disk, false, Some(&tpm))?;
    let up = guest.wait_for("reached target default", boot_timeout);
    check(
        "it boots without asking",
        up && guest.output().contains("unlocked with the tpm") && !guest.output().contains(prompt),
        &guest.output(),
    );
    drop(guest);

    if secure_firmware(arch)?.is_some() {
        println!("boot 3: Secure Boot on, so PCR 7 changed: the TPM refuses");
        let mut guest = Guest::boot_tpm(arch, &dir, &disk, true, Some(&tpm))?;
        let asked = guest.wait_for(prompt, boot_timeout);
        check(
            "the TPM refuses a changed boot chain, and it asks",
            asked && guest.output().contains("the boot chain changed"),
            &guest.output(),
        );
        guest.type_line(DEV_DISK_PASSPHRASE)?;
        let up = guest.wait_for("reached target default", boot_timeout);
        check("the passphrase still opens it", up, &guest.output());
        drop(guest);
    } else {
        println!(
            "boot 3: not on {}, which has no Secure Boot firmware here",
            arch.name
        );
    }

    println!("boot 4: no TPM");
    let guest = Guest::boot_tpm(arch, &dir, &disk, false, None)?;
    let asked = guest.wait_for(prompt, boot_timeout);
    check("without a TPM, it asks", asked, &guest.output());
    drop(guest);

    let _ = fs::remove_file(&disk);
    let _ = fs::remove_dir_all(&tpm);
    if failures.is_empty() {
        println!("{}: the encrypted root opens as it should", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

fn seal_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    let disk = dir.join("seal-test.raw");
    install_disk(arch, MINIMAL, &disk)?;
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    // Under Secure Boot the guest runs on emulated CPUs: see `qemu_with`.
    let boot_timeout = arch.timeout.max(Duration::from_secs(300));
    let minute = Duration::from_secs(60);

    println!("boot 1: attacks from the running system");
    let mut guest = Guest::boot(arch, &dir, &disk)?;
    let booted = guest.wait_for("reached target default", boot_timeout);
    check(
        "boots from the sealed disk",
        booted,
        "no `reached target default`",
    );
    if !booted {
        return Err(format!("the disk did not boot:\n{}", guest.output()));
    }
    guest.shell()?;
    check(
        "the firmware enforced Secure Boot",
        guest.output().contains("hidestage: secure boot on"),
        "hidestage did not report `secure boot on`",
    );

    let out = guest.run("touch /usr/bin/intruder; print status=$?", minute)?;
    check(
        "writing to /usr fails",
        out.contains("Read-only file system") && out.contains("status=1"),
        &out,
    );

    let out = guest.run(
        "print hello > /etc/hide-seal-test && cat /etc/hide-seal-test",
        minute,
    )?;
    check("/etc stays writable", out.contains("hello"), &out);

    // The objects behind /usr/bin/btrfs, found by size with zsh's L
    // qualifier, each replaced by a copy with a few bytes changed — what
    // root, or a disk edited offline, can do to the store. Here and below, a
    // few and not one: in some builds the byte is already the one written.
    let out = guest.run(
        "size=$(stat -c %s /usr/bin/btrfs); obj=(/hideos/objects/*/*(L$size)); \
         for o in $obj; do cp $o $o.new && print -n not-what-was-here | dd of=$o.new bs=1 seek=4096 \
         conv=notrunc status=none && mv -f $o.new $o; done; print tampered=${#obj}",
        minute,
    )?;
    check(
        "an object can be tampered with",
        out.contains("tampered=") && !out.contains("tampered=0"),
        &out,
    );
    let out = guest.run(
        "print 3 > /proc/sys/vm/drop_caches; cat /usr/bin/btrfs > /dev/null; print status=$?",
        minute,
    )?;
    check(
        "reading the tampered file fails with EIO",
        out.contains("Input/output error") && out.contains("status=1"),
        &out,
    );

    // The image's name pointed at another sealed file: what replacing the
    // system image looks like to the next boot. The booted image, by its
    // digest: the store holds others, the boot image an update checks
    // against among them.
    let out = guest.run(
        "for w in ${=$(</proc/cmdline)}; do [[ $w == hideos.image=sha256:* ]] && \
         img=/hideos/images/${w#hideos.image=sha256:}; done; \
         other=(/hideos/objects/*/*(.L+100000)); \
         ln -sfn ../objects/${other[1]#/hideos/objects/} $img && sync && print swapped",
        minute,
    )?;
    check("the image can be swapped", out.contains("swapped"), &out);
    guest.type_line("poweroff")?;
    let _ = guest.wait_for("reboot: Power down", minute);
    drop(guest);

    println!("boot 2: the swapped image");
    let guest = Guest::boot(arch, &dir, &disk)?;
    let refused = guest.wait_for(
        "does not match the one this kernel was signed with",
        boot_timeout,
    );
    check(
        "hidestage refuses the swapped image",
        refused && !guest.output().contains("reached target default"),
        &without_kernel_messages(&guest.output()),
    );
    drop(guest);

    // A few bytes of the UKI changed, from a system booted beside the disk:
    // what the seal cannot see, because it is the UKI that carries it. The
    // firmware has to refuse it before anything in it runs.
    println!("boot 3: the kernel image changed, from another system");
    let mut guest = Guest::boot_beside(arch, &disk)?;
    if !guest.wait_for("reached target default", boot_timeout) {
        return Err(format!(
            "Minimal did not boot from RAM:\n{}",
            guest.output()
        ));
    }
    guest.shell()?;
    let out = guest.run(
        "mount /dev/vda1 /mnt && uki=(/mnt/EFI/Linux/*.efi) && \
         size=$(stat -c %s $uki[1]) && print -n not-what-was-here | dd of=$uki[1] bs=1 \
         seek=$((size / 2)) conv=notrunc status=none && umount /mnt && print changed",
        minute,
    )?;
    check("the UKI can be changed", out.contains("changed"), &out);
    guest.type_line("poweroff")?;
    let _ = guest.wait_for("reboot: Power down", minute);
    drop(guest);

    println!("boot 4: the changed kernel image");
    let guest = Guest::boot(arch, &dir, &disk)?;
    // As the boot manager says it: systemd-boot passes on the firmware's
    // words, hideBoot names the status LoadImage returned.
    let started = Instant::now();
    let refused = loop {
        let output = guest.output();
        if ["Security Violation", "Access Denied", "ACCESS_DENIED"]
            .iter()
            .any(|w| output.contains(w))
        {
            break true;
        }
        if started.elapsed() > boot_timeout || output.contains("hidestage: starting") {
            break false;
        }
        thread::sleep(Duration::from_millis(500));
    };
    check(
        "the firmware refuses the changed UKI",
        refused && !guest.output().contains("hidestage: starting"),
        &guest.output(),
    );
    drop(guest);
    let _ = fs::remove_file(&disk);

    if failures.is_empty() {
        println!("{}: the seal holds", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

// ---------------------------------------------------------------------------
// update-test

/// Boots `disk` until the system comes up, through as many reboots as the
/// boot manager's attempts take: a failed boot ends QEMU (`-no-reboot`), and
/// the next start is the next attempt. Returns the guest at a shell.
fn boot_until_up(
    arch: Arch,
    dir: &Path,
    disk: &Path,
    second: Option<&Path>,
    log: &mut String,
) -> Result<Guest, String> {
    for attempt in 1..=6 {
        let mut guest = Guest::boot_with(arch, dir, disk, false, second)?;
        let started = Instant::now();
        loop {
            if guest.output().contains("reached target default") {
                guest.shell()?;
                return Ok(guest);
            }
            if guest.exited() || started.elapsed() > Duration::from_secs(180) {
                break;
            }
            thread::sleep(Duration::from_millis(500));
        }
        // QEMU gone, its last lines may still be on their way from the pipe.
        thread::sleep(Duration::from_millis(500));
        log.push_str(&format!("attempt {attempt}:\n{}\n", guest.output()));
    }
    Err("the disk did not come up in six boots".to_owned())
}

/// The digest the guest is running, from its command line.
fn running_digest(guest: &mut Guest) -> Result<String, String> {
    let out = guest.run("cat /proc/cmdline", Duration::from_secs(30))?;
    out.split_whitespace()
        .find_map(|w| w.strip_prefix("hideos.image=sha256:"))
        .map(|d| d.chars().take(12).collect())
        .ok_or_else(|| format!("no hideos.image= in `{out}`"))
}

/// Restarts the guest: `reboot`, which oxinit turns into a reboot, which
/// `-no-reboot` turns into QEMU exiting.
fn reboot(mut guest: Guest) -> Result<(), String> {
    guest.type_line("reboot")?;
    let started = Instant::now();
    while !guest.exited() {
        if started.elapsed() > Duration::from_secs(60) {
            return Err("the guest did not reboot".to_owned());
        }
        thread::sleep(Duration::from_millis(300));
    }
    Ok(())
}

/// hideOS's development Secure Boot keys, in the builder's work volume:
/// PK, KEK and db, and the signed EFI signature lists the installer
/// enrolls — Microsoft's certificates beside hideOS's in KEK and db, from
/// tools/secureboot/microsoft. Made once; the lists are remade every time,
/// which is cheap. efitools is installed in a throwaway container: adding
/// it to the builder image would change the image's ID, which the
/// bootstrap's host-built stages hash, and rebuild everything.
const HIDEOS_KEYS: &str = "/work/keys/hideos-dev";
const SECUREBOOT_KEYS_SCRIPT: &str = r#"set -eu
out=/work/keys/hideos-dev
ms=/src/tools/secureboot/microsoft
mkdir -p "$out/enroll"
cd "$out"
command -v sign-efi-sig-list >/dev/null || {
    apt-get update -qq >/dev/null && apt-get install -y -qq efitools >/dev/null
}
[ -f owner ] || cat /proc/sys/kernel/random/uuid > owner
owner=$(cat owner)
for k in PK KEK db; do
    [ -f "$k.key" ] || openssl req -new -x509 -newkey rsa:2048 -sha256 -days 3650 -nodes         -subj "/CN=hideOS development $k/" -keyout "$k.key" -out "$k.crt" 2>/dev/null
    cert-to-efi-sig-list -g "$owner" "$k.crt" "$k.esl"
done
microsoft=77fa9abd-0359-4d32-bd60-28f4e78f784b
list() {
    for c in "$@"; do
        openssl x509 -inform DER -in "$ms/$c.der" -out "/tmp/$c.pem"
        cert-to-efi-sig-list -g "$microsoft" "/tmp/$c.pem" "/tmp/$c.esl"
        cat "/tmp/$c.esl"
    done
}
cat KEK.esl > KEK-all.esl; list kek-2011 kek-2023 >> KEK-all.esl
cat db.esl > db-all.esl
list uefi-ca-2011 uefi-ca-2023 option-rom-ca-2023 windows-pca-2011 windows-uefi-ca-2023 >> db-all.esl
sign-efi-sig-list -g "$owner" -k PK.key -c PK.crt PK PK.esl enroll/PK.auth >/dev/null
sign-efi-sig-list -g "$owner" -k PK.key -c PK.crt KEK KEK-all.esl enroll/KEK.auth >/dev/null
sign-efi-sig-list -g "$owner" -k KEK.key -c KEK.crt db db-all.esl enroll/db.auth >/dev/null
ls -l enroll
"#;

fn secureboot_keys() -> Result<&'static str, String> {
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    run(builder_command(&runtime, &workspace_root()?, false).args([
        "sh",
        "-c",
        SECUREBOOT_KEYS_SCRIPT,
    ]))?;
    Ok(HIDEOS_KEYS)
}

/// H7's Secure Boot: a firmware with no keys at all, in setup mode, as a
/// machine is once its factory keys are cleared; hideOS installed, signed
/// with its own development keys; `hide secureboot enroll`; then the next
/// boot under those keys, enforced, and a changed UKI refused.
fn secureboot_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    if arch.name != "x86_64" {
        return Err("secureboot-test is x86_64 only, for now".to_owned());
    }
    let keys = secureboot_keys()?;
    let base = image_dir(MINIMAL, arch)?;
    build_image(arch, MINIMAL, image_version()?, "", None)?;
    build_image_signed(arch, MINIMAL, image_version()?, "secureboot", None, keys)?;
    let dir = base.join("secureboot");
    let disk = dir.join("secureboot-test.raw");
    install_payload(arch, MINIMAL, &dir, &disk, "")?;
    let (code, _) = secure_firmware(arch)?.ok_or("no Secure Boot firmware")?;
    // OVMF's variable store with no keys: setup mode.
    let empty = workspace_root()?.join("target/firmware/OVMF_VARS_4M.fd");
    if !empty.is_file() {
        let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
        run(builder_command(&runtime, &workspace_root()?, false).args([
            "sh",
            "-c",
            "mkdir -p /src/target/firmware && cp /usr/share/OVMF/OVMF_VARS_4M.fd /src/target/firmware/",
        ]))?;
    }
    fresh_firmware_variables(&dir);
    let boot = || -> Result<Guest, String> {
        let mut command = qemu_with(arch, MINIMAL, true);
        uefi_firmware(
            arch,
            &mut command,
            &dir,
            Some((code.clone(), empty.clone())),
        )?;
        command
            .arg("-drive")
            .arg(format!("if=virtio,format=raw,file={}", disk.display()));
        Guest::spawn(arch, command)
    };
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);
    let timeout = Duration::from_secs(900);

    println!("boot 1: setup mode");
    let mut guest = boot()?;
    if !guest.wait_for("reached target default", timeout) {
        return Err(format!("the disk did not boot:\n{}", guest.output()));
    }
    guest.shell()?;
    let out = guest.run(
        "hide secureboot status; hide secureboot enroll; hide secureboot status",
        minute,
    )?;
    check(
        "a firmware in setup mode takes hideOS's keys",
        out.contains("in setup mode") && out.contains("PK enrolled") && !out.contains("hide: "),
        &out,
    );
    reboot(guest)?;

    println!("boot 2: under hideOS's keys");
    let mut guest = boot()?;
    let up = guest.wait_for("reached target default", timeout);
    let out = if up {
        guest.shell()?;
        guest.run("hide secureboot status", minute)?
    } else {
        guest.output()
    };
    check(
        "it boots under them, with Secure Boot on",
        up && out.contains("Secure Boot: on"),
        &out,
    );
    if up {
        // The signed UKI changed by a few bytes: what an attacker with the
        // disk would do.
        let out = guest.run(
            "mkdir -p /run/esp && mount /dev/disk/by-partlabel/hideos-esp /run/esp && \
             for f in /run/esp/EFI/Linux/*.efi; do printf not-what-was-here | dd of=$f bs=1 seek=4096 \
             conv=notrunc status=none; done && umount /run/esp && print changed",
            minute,
        )?;
        check("the UKI can be changed", out.contains("changed"), &out);
        reboot(guest)?;
        println!("boot 3: the changed UKI");
        let guest = boot()?;
        let started = Instant::now();
        let refused = loop {
            let output = guest.output();
            if ["Security Violation", "Access Denied", "ACCESS_DENIED"]
                .iter()
                .any(|w| output.contains(w))
            {
                break true;
            }
            if started.elapsed() > timeout || output.contains("hidestage: starting") {
                break false;
            }
            thread::sleep(Duration::from_millis(500));
        };
        check(
            "the firmware refuses the changed UKI",
            refused,
            &guest.output(),
        );
    }
    let _ = fs::remove_file(&disk);
    if failures.is_empty() {
        println!("{}: Secure Boot is hideOS's", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// An update from a registry, the way a machine gets one: N+1 served as a
/// registry serves it, the channel pointed at it in /etc/hide/update.conf,
/// and `hide update` with nothing else. The registry is xtask's own, below:
/// read-only, plain HTTP, on the host, which QEMU's user network reaches at
/// 10.0.2.2.
fn registry_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    let version = image_version()?;
    println!("building N (version {version})");
    build_image(arch, MINIMAL, version, "", None)?;
    let full = |path: &Path| -> Result<String, String> {
        let digest = fs::read_to_string(path).map_err(|e| e.to_string())?;
        Ok(digest.trim().trim_start_matches("sha256:").to_owned())
    };
    let n_full = full(&dir.join("image.digest"))?;
    println!("building N+1 (version {})", version + 1);
    build_image(arch, MINIMAL, version + 1, "next", None)?;
    let next_dir = dir.join("next");
    let n1_full = full(&next_dir.join("image.digest"))?;
    let n: String = n_full.chars().take(12).collect();
    let n1: String = n1_full.chars().take(12).collect();
    println!("N is {n}, N+1 is {n1}");

    // The test extension, built for each: N's is added by hand, N+1's
    // published beside N+1 for the update to bring.
    let sysext = dir.join("registry-sysext");
    let _ = fs::remove_dir_all(&sysext);
    for (sub, image) in [("n", &n_full), ("n1", &n1_full)] {
        build_sysext(
            arch,
            "hello-sysext",
            image,
            true,
            &format!(
                "/src/target/images/minimal-{}/registry-sysext/{sub}",
                arch.name
            ),
        )?;
    }
    let bundle = dir.join("registry-sysext.tar");
    run(Command::new("tar")
        .arg("-cf")
        .arg(&bundle)
        .arg("-C")
        .arg(&sysext)
        .arg("n"))?;

    // N+1's OCI archive and the extension's, unpacked into one layout: the
    // registry serves both from it, by tag.
    let layout = dir.join("registry");
    let _ = fs::remove_dir_all(&layout);
    fs::create_dir_all(&layout).map_err(|e| e.to_string())?;
    run(Command::new("tar")
        .arg("-xf")
        .arg(next_dir.join("image.oci.tar"))
        .arg("-C")
        .arg(&layout))?;
    let image_manifest = first_manifest(&layout)?;
    let ext_layout = sysext.join("n1/layout");
    fs::create_dir_all(&ext_layout).map_err(|e| e.to_string())?;
    run(Command::new("tar")
        .arg("-xf")
        .arg(sysext.join("n1/hello-sysext.sysext.oci.tar"))
        .arg("-C")
        .arg(&ext_layout))?;
    let ext_manifest = first_manifest(&ext_layout)?;
    // The extension's blobs beside the image's; those the two share are
    // there already.
    for blob in fs::read_dir(ext_layout.join("blobs/sha256"))
        .map_err(|e| e.to_string())?
        .flatten()
    {
        let target = layout.join("blobs/sha256").join(blob.file_name());
        if !target.exists() {
            fs::copy(blob.path(), &target).map_err(|e| e.to_string())?;
        }
    }
    // The image only, at first: an update must wait for the extension.
    let tags: Tags = std::sync::Arc::new(std::sync::Mutex::new(vec![(
        channel_tag(MINIMAL, "edge", arch),
        image_manifest,
    )]));
    let port = serve_registry(&layout, std::sync::Arc::clone(&tags))?;
    println!("registry on port {port}");

    let disk = dir.join("registry-test.raw");
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);
    let mut log = String::new();
    fresh_firmware_variables(&dir);
    install_disk(arch, MINIMAL, &disk)?;
    let mut guest = boot_until_up(arch, &dir, &disk, Some(&bundle), &mut log)?;
    check("N boots", running_digest(&mut guest)? == n, &log);
    let out = guest.run(
        "mkdir -p /tmp/x && tar -xf /dev/vdb -C /tmp/x && \
         hide ext add oci-archive:/tmp/x/n/hello-sysext.sysext.oci.tar; print exit=$?",
        minute,
    )?;
    check(
        "N has the test extension, for N",
        out.contains("exit=0"),
        &out,
    );
    let update = format!(
        "mkdir -p /etc/hide && print 'registry = http://10.0.2.2:{port}/hideos\nchannel = edge' \
         > /etc/hide/update.conf && hide update; print exit=$?"
    );
    let out = guest.run(&update, Duration::from_secs(600))?;
    check(
        "with no build of the extension for N+1, the update waits",
        out.contains("the update waits") && !out.contains("committed") && !out.contains("exit=0"),
        &out,
    );
    if let Ok(mut tags) = tags.lock() {
        tags.push((format!("ext-hello-sysext-{n1_full}"), ext_manifest));
    }
    let out = guest.run(
        &format!("{update}; hide ext list"),
        Duration::from_secs(600),
    )?;
    check(
        "plain `hide update` fetches the channel's image and the extension's build for it",
        out.contains("fetched http://10.0.2.2")
            && out.contains(&channel_tag(MINIMAL, "edge", arch))
            && out.contains("hello-sysext for the new system")
            && out.contains("committed")
            && out.contains("2 builds"),
        &out,
    );
    reboot(guest)?;
    let mut guest = boot_until_up(arch, &dir, &disk, None, &mut log)?;
    let out = guest.run("hello-sysext; hide ext list", minute)?;
    check(
        "N+1 boots after the update, its build of the extension merged",
        running_digest(&mut guest)? == n1 && out.contains("merged") && !out.contains("not merged"),
        &format!("{out}\n{log}"),
    );
    let out = guest.run("hide rollback", minute)?;
    reboot(guest)?;
    let mut guest = boot_until_up(arch, &dir, &disk, None, &mut log)?;
    let merged = guest.run("hide ext list", minute)?;
    check(
        "back on N, N's build is merged",
        running_digest(&mut guest)? == n
            && merged.contains("merged")
            && !merged.contains("not merged"),
        &format!("{out}\n{merged}\n{log}"),
    );
    let out = guest.run("hide update; print exit=$?", Duration::from_secs(600))?;
    check(
        "the channel's image is not taken back after a rollback, nor fetched",
        out.contains("went back from this image")
            && !out.contains("fetching")
            && !out.contains("exit=0"),
        &out,
    );
    guest.type_line("poweroff")?;
    let started = Instant::now();
    while !guest.exited() && started.elapsed() < minute {
        thread::sleep(Duration::from_millis(200));
    }
    drop(guest);
    let _ = fs::remove_file(&disk);
    let _ = fs::remove_file(&bundle);

    if failures.is_empty() {
        println!(
            "{}: updates come from a registry, with their extensions",
            arch.name
        );
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// A read-only OCI distribution registry over plain HTTP, serving the image
/// in the OCI layout `layout` under any repository name and any tag: the
/// endpoints a pull uses — `/v2/`, a manifest by tag or digest, a blob by
/// digest — and nothing else. On a thread, for the life of xtask. Returns
/// the port, on every interface, so that QEMU's guests reach it.
/// The first manifest an OCI layout's index names: hideforge's layouts
/// have one.
fn first_manifest(layout: &Path) -> Result<String, String> {
    let index = fs::read_to_string(layout.join("index.json")).map_err(|e| e.to_string())?;
    index
        .split("\"digest\"")
        .nth(1)
        .and_then(|rest| rest.split('"').nth(1))
        .map(str::to_owned)
        .ok_or_else(|| "the layout's index names no manifest".to_owned())
}

/// Tags a test registry serves, tag to manifest digest; changed while it
/// runs to publish one.
type Tags = std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>;

fn serve_registry(layout: &Path, tags: Tags) -> Result<u16, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let layout = layout.to_path_buf();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut request = String::new();
            if reader.read_line(&mut request).is_err() {
                continue;
            }
            // The headers, read and ignored.
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            let mut parts = request.split_whitespace();
            let method = parts.next().unwrap_or_default().to_owned();
            let path = parts.next().unwrap_or_default().to_owned();
            let blob = |d: &str| {
                d.strip_prefix("sha256:")
                    .map(|hex| layout.join("blobs/sha256").join(hex))
            };
            let (status, kind, file, digest_header) = if path == "/v2/" || path == "/v2" {
                ("200 OK", "application/json", None, None)
            } else if let Some((_, reference)) = path.split_once("/manifests/") {
                let wanted = if reference.starts_with("sha256:") {
                    Some(reference.to_owned())
                } else {
                    tags.lock().ok().and_then(|tags| {
                        tags.iter()
                            .find(|(tag, _)| tag == reference)
                            .map(|(_, digest)| digest.clone())
                    })
                };
                match wanted
                    .as_deref()
                    .and_then(blob)
                    .filter(|p| p.is_file())
                    .zip(wanted.clone())
                {
                    Some((p, wanted)) => (
                        "200 OK",
                        "application/vnd.oci.image.manifest.v1+json",
                        Some(p),
                        Some(wanted),
                    ),
                    None => ("404 Not Found", "text/plain", None, None),
                }
            } else if let Some((_, d)) = path.split_once("/blobs/") {
                match blob(d).filter(|p| p.is_file()) {
                    Some(p) => (
                        "200 OK",
                        "application/octet-stream",
                        Some(p),
                        Some(d.to_owned()),
                    ),
                    None => ("404 Not Found", "text/plain", None, None),
                }
            } else {
                ("404 Not Found", "text/plain", None, None)
            };
            let length = file
                .as_ref()
                .and_then(|p| fs::metadata(p).ok())
                .map(|m| m.len())
                .unwrap_or(if status.starts_with("200") { 2 } else { 0 });
            let mut out = &stream;
            let mut head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n"
            );
            if let Some(d) = digest_header {
                head.push_str(&format!("Docker-Content-Digest: {d}\r\n"));
            }
            head.push_str("\r\n");
            let _ = out.write_all(head.as_bytes());
            if method != "HEAD" {
                match file {
                    Some(p) => {
                        if let Ok(mut f) = fs::File::open(p) {
                            let _ = std::io::copy(&mut f, &mut out);
                        }
                    }
                    None if status.starts_with("200") => {
                        let _ = out.write_all(b"{}");
                    }
                    None => {}
                }
            }
        }
    });
    Ok(port)
}

/// H3's "done when", on scratch disks. See ROADMAP, "H3".
fn update_test(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let dir = image_dir(MINIMAL, arch)?;
    // N, built here from this tree: an update runs the `hide` of the system
    // being updated, and an N left from an earlier build tests an earlier
    // `hide`.
    let version = image_version()?;
    println!("building N (version {version})");
    build_image(arch, MINIMAL, version, "", None)?;
    let n = fs::read_to_string(dir.join("image.digest")).map_err(|e| e.to_string())?;
    let n: String = n
        .trim()
        .trim_start_matches("sha256:")
        .chars()
        .take(12)
        .collect();

    // N+1: the same system, one version later, which is a different image.
    // Its watchdog is shortened — hidestage's, and oxinit's boot deadline
    // and timeout after it — so that the hang below costs minutes, not a
    // quarter of an hour.
    println!("building N+1 (version {})", version + 1);
    build_image(
        arch,
        MINIMAL,
        version + 1,
        "next",
        Some("hideos.watchdog=45 oxinit.watchdog.boot-sec=45s oxinit.watchdog.timeout-sec=10s"),
    )?;
    let next_dir = dir.join("next");
    // The update as hideforge publishes it: an OCI image, here as an
    // oci-archive on a second disk.
    let next_image = next_dir.join("image.oci.tar");
    let n1 = fs::read_to_string(next_dir.join("image.digest")).map_err(|e| e.to_string())?;
    let n1: String = n1
        .trim()
        .trim_start_matches("sha256:")
        .chars()
        .take(12)
        .collect();
    println!("N is {n} (version {version}), N+1 is {n1}");

    let disk = dir.join("update-test.raw");
    let mut failures = Vec::new();
    let mut check = |name: &str, ok: bool, detail: &str| {
        println!("  {}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("        {}", detail.replace('\n', "\n        "));
            failures.push(name.to_owned());
        }
    };
    let minute = Duration::from_secs(60);
    let mut log = String::new();

    // HIDEOS_UPDATE_TEST_STEPS=commit,prune: only those power cuts, for
    // when one is being chased.
    let only = env::var("HIDEOS_UPDATE_TEST_STEPS").ok();
    if only.is_none() {
        println!("a good update, then a rollback");
        install_disk(arch, MINIMAL, &disk)?;
        let mut guest = boot_until_up(arch, &dir, &disk, Some(&next_image), &mut log)?;
        check("N boots", running_digest(&mut guest)? == n, &log);
        // An object no image uses, as a power cut part-way through an
        // earlier update would leave: the update's collection removes it.
        // That it keeps N's objects, the rollback below shows: N mounts
        // with verity=require, and a missing object fails it.
        let orphan = format!("/hideos/objects/00/{}", "0".repeat(62));
        guest.run(
            &format!("mkdir -p /hideos/objects/00 && print orphan > {orphan}"),
            minute,
        )?;
        let out = guest.run(
            "hide update --image oci-archive:/dev/vdb",
            Duration::from_secs(300),
        )?;
        check("hide update stages N+1", out.contains("committed"), &out);
        // It went through hideupd, which ran it; and hideupd refuses
        // someone who is not root, with no polkit to ask. zsh's USERNAME,
        // set by root, becomes that user, as su would: Minimal has no su.
        let daemon = guest.run(
            &format!(
                "grep 'hide update' /var/log/oxinit/hideupd.log; \
                 ( USERNAME={DEV_USER}; hide rollback )"
            ),
            minute,
        )?;
        check(
            "the update ran in hideupd, which refuses anyone but root",
            daemon.contains("hide update --image") && daemon.contains("not authorized"),
            &daemon,
        );
        let gone = guest.run(&format!("[[ -e {orphan} ]] || print gone"), minute)?;
        check(
            "the update collects what no deployment uses",
            out.contains("collected") && gone.contains("gone"),
            &format!("{out}\n{gone}"),
        );
        reboot(guest)?;
        let n_image = dir.join("image.oci.tar");
        let mut guest = boot_until_up(arch, &dir, &disk, Some(&n_image), &mut log)?;
        check(
            "N+1 boots after the update",
            running_digest(&mut guest)? == n1,
            &log,
        );
        let status = guest.run("hide status", minute)?;
        check(
            "N+1 is marked good once it is up",
            status
                .lines()
                .any(|l| l.contains(&n1) && l.contains("good")),
            &status,
        );
        // As after a move to a channel that is behind.
        let out = guest.run(
            "hide update --image oci-archive:/dev/vdb; print exit=$?; hide status",
            Duration::from_secs(300),
        )?;
        check(
            "N is refused while N+1 would go on starting",
            out.contains("nothing was changed")
                && !out.contains("committed")
                && !out.contains("exit=0")
                && out
                    .lines()
                    .any(|l| l.contains(&n1) && l.contains("running, boots next")),
            &out,
        );
        let out = guest.run("hide rollback", minute)?;
        check("hide rollback", out.contains("goes back"), &out);
        reboot(guest)?;
        let mut guest = boot_until_up(arch, &dir, &disk, Some(&next_image), &mut log)?;
        check(
            "N boots after the rollback",
            running_digest(&mut guest)? == n,
            &log,
        );
        let out = guest.run(
            "hide update --image oci-archive:/dev/vdb; print exit=$?; hide status",
            Duration::from_secs(300),
        )?;
        let entries: Vec<&str> = out
            .lines()
            .filter(|l| l.contains(&n1) && (l.contains(" bad ") || l.contains(" trying ")))
            .collect();
        check(
            "N+1, named, is taken again, and is there once",
            out.contains("exit=0")
                && entries.len() == 1
                && entries.iter().all(|l| l.contains(" trying ")),
            &out,
        );
        drop(guest);

        println!("a bad update, which has to roll back by itself");
        install_disk(arch, MINIMAL, &disk)?;
        let mut guest = boot_until_up(arch, &dir, &disk, Some(&next_image), &mut log)?;
        let out = guest.run(
            "hide update --image oci-archive:/dev/vdb",
            Duration::from_secs(300),
        )?;
        check("hide update stages N+1", out.contains("committed"), &out);
        // N+1's image replaced by another sealed file: hidestage refuses it at
        // every attempt, as it would a corrupt or incomplete update.
        let out = guest.run(
            &format!(
                "other=(/hideos/objects/*/*(.L+100000)); \
                 ln -sfn ../objects/${{other[1]#/hideos/objects/}} /hideos/images/{n1}* && sync && print broken"
            ),
            minute,
        )?;
        check("N+1 can be broken", out.contains("broken"), &out);
        reboot(guest)?;
        let mut tries = String::new();
        let mut guest = boot_until_up(arch, &dir, &disk, None, &mut tries)?;
        let refusals = without_kernel_messages(&tries)
            .matches("does not match")
            .count();
        check(
            "N+1 is tried three times, then N boots",
            running_digest(&mut guest)? == n && refusals == 3,
            &format!("{refusals} refusals:\n{tries}"),
        );
        let status = guest.run("hide status", minute)?;
        check(
            "N+1 is marked bad, N good",
            status.lines().any(|l| l.contains(&n1) && l.contains("bad"))
                && status.lines().any(|l| l.contains(&n) && l.contains("good")),
            &status,
        );
        drop(guest);

        println!("an update that hangs, which the watchdog has to end");
        install_disk(arch, MINIMAL, &disk)?;
        let mut guest = boot_until_up(arch, &dir, &disk, Some(&next_image), &mut log)?;
        let out = guest.run(
            "hide update --image oci-archive:/dev/vdb",
            Duration::from_secs(300),
        )?;
        check("hide update stages N+1", out.contains("committed"), &out);
        // In /etc, which both share: boot-ok, the last unit, hangs on N+1
        // and only there. Nothing else stops a hung boot but the watchdog.
        let out = guest.run(
            &format!(
                "mkdir -p /etc/oxinit/units && cat > /etc/oxinit/units/boot-ok.toml <<'END'
[unit]
description = \"Mark this deployment good, or hang on N+1\"
requires = [\"multi-user\"]
after = [\"multi-user\"]

[service]
type = \"oneshot\"
exec = \"/usr/bin/sh -c 'grep -qx IMAGE_VERSION={} /usr/lib/os-release && sleep 100000; exec /usr/bin/hide boot-ok'\"
END
print hang-ready",
                version + 1
            ),
            minute,
        )?;
        check("N+1 can be made to hang", out.contains("hang-ready"), &out);
        reboot(guest)?;
        let mut hangs = String::new();
        let mut guest = boot_until_up(arch, &dir, &disk, None, &mut hangs)?;
        let resets = without_kernel_messages(&hangs)
            .matches("watchdog armed, 45 s")
            .count();
        check(
            "N+1 hangs three times, the watchdog resets it, then N boots",
            running_digest(&mut guest)? == n && resets == 3,
            &format!("{resets} resets:\n{hangs}"),
        );
        let status = guest.run("hide status", minute)?;
        check(
            "the hung N+1 is marked bad",
            status.lines().any(|l| l.contains(&n1) && l.contains("bad")),
            &status,
        );
        drop(guest);

        println!("an update whose kernel panics");
        install_disk(arch, MINIMAL, &disk)?;
        let mut guest = boot_until_up(arch, &dir, &disk, Some(&next_image), &mut log)?;
        let out = guest.run(
            "hide update --image oci-archive:/dev/vdb",
            Duration::from_secs(300),
        )?;
        check("hide update stages N+1", out.contains("committed"), &out);
        // The same override, crashing the kernel instead: panic=10 on the
        // command line turns the panic into a reboot, and a failed attempt.
        let out = guest.run(
            &format!(
                "mkdir -p /etc/oxinit/units && cat > /etc/oxinit/units/boot-ok.toml <<'END'
[unit]
description = \"Mark this deployment good, or panic on N+1\"
requires = [\"multi-user\"]
after = [\"multi-user\"]

[service]
type = \"oneshot\"
exec = \"/usr/bin/sh -c 'grep -qx IMAGE_VERSION={} /usr/lib/os-release && echo c > /proc/sysrq-trigger; exec /usr/bin/hide boot-ok'\"
END
print panic-ready",
                version + 1
            ),
            minute,
        )?;
        check(
            "N+1 can be made to panic",
            out.contains("panic-ready"),
            &out,
        );
        reboot(guest)?;
        let mut panics = String::new();
        let mut guest = boot_until_up(arch, &dir, &disk, None, &mut panics)?;
        // Failed attempts, each a boot that ended before the system was up;
        // the panic seen in at least one says why. Its line is the last a
        // dying guest prints, and the one most easily lost on a busy host.
        let resets = panics
            .lines()
            .filter(|l| l.starts_with("attempt ") && l.ends_with(':'))
            .count();
        check(
            "N+1 panics three times, then N boots",
            running_digest(&mut guest)? == n && resets == 3 && panics.contains("Kernel panic"),
            &format!("{resets} failed boots:\n{panics}"),
        );
        let status = guest.run("hide status", minute)?;
        check(
            "the panicking N+1 is marked bad",
            status.lines().any(|l| l.contains(&n1) && l.contains("bad")),
            &status,
        );
        drop(guest);
    }

    if only
        .as_deref()
        .is_none_or(|o| o.split(',').any(|x| x == "tamper"))
    {
        println!("an image changed after it was built");
        install_disk(arch, MINIMAL, &disk)?;
        let mut guest = boot_until_up(arch, &dir, &disk, Some(&next_image), &mut log)?;
        // A few bytes changed 100 MiB in: inside a layer, whichever it is. In
        // /var/tmp, on the disk: the image no longer fits in /tmp, which is
        // memory.
        let out = guest.run(
            "dd if=/dev/vdb of=/var/tmp/image.tar bs=1M status=none && \
             printf not-what-was-here | dd of=/var/tmp/image.tar bs=1 seek=104857600 conv=notrunc status=none && \
             print tampered",
            minute,
        )?;
        check("N+1's image can be changed", out.contains("tampered"), &out);
        let out = guest.run(
            "hide update --image oci-archive:/var/tmp/image.tar; print exit=$?",
            Duration::from_secs(300),
        )?;
        let status = guest.run("hide status", minute)?;
        check(
            "hide update refuses it, and stages nothing",
            !out.contains("exit=0") && !out.contains("committed") && !status.contains(&n1),
            &format!("{out}\n{status}"),
        );
        drop(guest);
    }

    let steps = ["pull", "stage", "commit", "prune", "collect"];
    for step in steps.into_iter().filter(|s| {
        only.as_deref()
            .is_none_or(|o| o.split(',').any(|x| x == *s))
    }) {
        println!("a power cut after `{step}`");
        install_disk(arch, MINIMAL, &disk)?;
        let mut guest = boot_until_up(arch, &dir, &disk, Some(&next_image), &mut log)?;
        guest.type_line(&format!(
            "hide update --image oci-archive:/dev/vdb --crash-after {step}"
        ))?;
        let started = Instant::now();
        while !guest.exited() && started.elapsed() < Duration::from_secs(300) {
            thread::sleep(Duration::from_millis(300));
        }
        drop(guest);
        let mut after = String::new();
        let mut guest = boot_until_up(arch, &dir, &disk, None, &mut after)?;
        let running = running_digest(&mut guest)?;
        let status = guest.run("hide status", minute)?;
        // Before the commit the update never happened; after it, the new
        // system is what boots.
        let expected = if matches!(step, "commit" | "prune" | "collect") {
            &n1
        } else {
            &n
        };
        check(
            &format!(
                "after a cut at `{step}`, {} boots",
                if expected == &n { "N" } else { "N+1" }
            ),
            &running == expected,
            &format!("running {running}\n{status}\n{after}"),
        );
        drop(guest);
    }
    // Kept when chasing one step, to look at.
    if only.is_none() {
        let _ = fs::remove_file(&disk);
    }

    if failures.is_empty() {
        println!("{}: updates hold", arch.name);
        Ok(())
    } else {
        Err(format!("{}: {} check(s) failed", arch.name, failures.len()))
    }
}

/// What a desktop guest gets: virtio-gpu, keyboard and tablet.
// One display: QEMU's own VGA left beside the virtio GPU is a second output
// to the compositor, which opens windows on it, where no screenshot sees
// them. `-vga` given again replaces the default's.
const DESKTOP_DEVICES: &[&str] = &[
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci",
    "-device",
    "virtio-keyboard-pci",
    "-device",
    "virtio-tablet-pci",
    // A sound card, heard by nobody: what the session's PipeWire opens
    // once hidelogin gives the person at the screen the device.
    "-audiodev",
    "none,id=sound",
    "-device",
    "intel-hda",
    "-device",
    "hda-duplex,audiodev=sound",
];

/// What `screenshot` types at the console, one command per entry.
const SCREENSHOT_COMMANDS: &[&str] = &[
    "clear",
    "cat /etc/os-release",
    "uname -sr",
    "oxctl list",
    "ls /",
];

/// Boots the image with a display, types [`SCREENSHOT_COMMANDS`] at the
/// console through QEMU's monitor, and saves what the screen shows. A real
/// boot and real output, not a mock-up: the README's pictures are this.
fn screenshot(args: &[String]) -> Result<(), String> {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    let arch = find_arch(args)?;
    let edition = find_edition(args)?;
    if !edition.ram {
        let login = args.iter().any(|a| a == "--login");
        let then = flag(args, "--then")?.unwrap_or_default();
        return desktop_screenshot(arch, edition, login, then);
    }
    let dir = image_dir(edition, arch)?;
    let kernel = dir.join("vmlinuz");
    let initrd = dir.join("initramfs.cpio");
    if !kernel.is_file() || !initrd.is_file() {
        return Err(format!(
            "no image in {}; run `cargo xtask image` first",
            dir.display()
        ));
    }
    let socket = dir.join("monitor.sock");
    let _ = fs::remove_file(&socket);
    let png = dir.join("screenshot.png");
    let _ = fs::remove_file(&png);

    let mut command = Command::new(arch.qemu);
    for accel in accelerators(arch) {
        command.args(["-accel", accel]);
    }
    let video: &[&str] = if arch.name == "aarch64" {
        &["-device", "ramfb"]
    } else {
        &["-vga", "std"]
    };
    command
        .args(arch.machine)
        .args(["-m", "2048", "-smp", "2", "-no-reboot", "-nic", "none"])
        .args(video)
        .args(["-display", "none", "-serial", "null"])
        .arg("-monitor")
        .arg(format!("unix:{},server,nowait", socket.display()))
        .arg("-kernel")
        .arg(&kernel)
        .arg("-initrd")
        .arg(&initrd)
        // The last console= is /dev/console, where oxinit puts the login
        // shell: the screen, this time. quiet keeps the kernel's own
        // messages off it.
        .arg("-append")
        .arg(format!(
            "console={} console=tty0 rdinit=/usr/bin/oxinit panic=-1 quiet",
            arch.console
        ))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", arch.qemu))?;

    let result = (|| -> Result<(), String> {
        let started = Instant::now();
        let mut monitor = loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => break stream,
                Err(_) if started.elapsed() < Duration::from_secs(10) => {
                    thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(format!("QEMU monitor: {e}")),
            }
        };
        monitor
            .set_read_timeout(Some(Duration::from_millis(50)))
            .map_err(|e| e.to_string())?;
        let mut send = |line: &str| -> Result<(), String> {
            monitor
                .write_all(format!("{line}\n").as_bytes())
                .map_err(|e| format!("QEMU monitor: {e}"))?;
            // Drain the echo, so the socket never fills.
            let mut sink = [0u8; 4096];
            while let Ok(n) = monitor.read(&mut sink) {
                if n == 0 {
                    break;
                }
            }
            Ok(())
        };

        // Long enough to boot to the shell, with time to spare on TCG.
        let boot_wait = if accelerators(arch).len() > 1 { 12 } else { 60 };
        thread::sleep(Duration::from_secs(boot_wait));
        for line in SCREENSHOT_COMMANDS {
            for c in line.chars() {
                send(&format!("sendkey {}", qcode(c)?))?;
                thread::sleep(Duration::from_millis(15));
            }
            send("sendkey ret")?;
            thread::sleep(Duration::from_millis(1200));
        }
        let shot = monitor_path("screenshot.png");
        send(&format!("screendump {} -f png", shot.display()))?;
        thread::sleep(Duration::from_secs(2));
        fs::rename(&shot, &png)
            .or_else(|_| fs::copy(&shot, &png).map(|_| ()))
            .map_err(|e| format!("QEMU did not write the screenshot: {e}"))
    })();

    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_file(&socket);
    result?;
    println!("{}: {}", arch.name, png.display());
    Ok(())
}

/// Gives an installed disk's ESP what hideBoot's menu shows — an entry
/// being tried, a good one, one that failed, and the recovery system —
/// all names for the one image installed: what is shown is the menu, not
/// three systems.
const HIDEBOOT_ESP_SCRIPT: &str = r#"set -eu
disk=$1; recovery=$2; manager=${3:-}
esp="$disk@@1M"
if [ -n "$manager" ]; then
    mcopy -o -i "$esp" "$manager" ::/EFI/BOOT/BOOTX64.EFI
fi
name=$(mdir -b -i "$esp" ::/EFI/Linux | grep -i '\.efi$' | head -n 1)
name=${name##*/}
base=${name%.efi}; base=${base%%+*}
version=$(echo "$base" | awk -F- '{print $3}')
prefix=$(echo "$base" | awk -F- '{print $1 "-" $2}')
digest=$(echo "$base" | awk -F- '{print $4}')
tmp=$(mktemp)
mcopy -o -i "$esp" "::/EFI/Linux/$name" "$tmp"
mdel -i "$esp" "::/EFI/Linux/$name"
mcopy -o -i "$esp" "$tmp" "::/EFI/Linux/$prefix-$((version + 1))-$digest+2-1.efi"
mcopy -o -i "$esp" "$tmp" "::/EFI/Linux/$prefix-$version-$digest.efi"
mcopy -o -i "$esp" "$tmp" "::/EFI/Linux/$prefix-$((version - 1))-$digest+0-3.efi"
mmd -i "$esp" ::/EFI/Recovery 2>/dev/null || true
mcopy -o -i "$esp" "$recovery" ::/EFI/Recovery/hideos-recovery.efi
rm -f "$tmp"
mdir -b -i "$esp" ::/EFI/Linux ::/EFI/Recovery
"#;

/// `cargo xtask hideboot-screenshot`: hideBoot's menu, as the firmware
/// draws it, for youhide/hideBoot's README. A key held as it starts opens
/// the menu; the second picture has the recovery system chosen.
fn hideboot_screenshot(args: &[String]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let arch = find_arch(args)?;
    // --no-build: the image there is, while another command builds.
    if !args.iter().any(|a| a == "--no-build") {
        build_image(arch, MINIMAL, image_version()?, "", None)?;
    }
    let dir = image_dir(MINIMAL, arch)?;
    let disk = dir.join("hideboot-screenshot.raw");
    fresh_firmware_variables(&dir);
    install_disk(arch, MINIMAL, &disk)?;
    let in_builder = |path: &Path| -> Result<String, String> {
        let root = workspace_root()?;
        let relative = path
            .strip_prefix(&root)
            .map_err(|_| format!("{} is outside the workspace", path.display()))?;
        Ok(format!("/src/{}", relative.display()))
    };
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    // --manager FILE: a hideBoot built from a checkout, unsigned — this
    // boot has no Secure Boot — for pictures of a change not yet in a
    // recipe.
    let manager = match args.iter().position(|a| a == "--manager") {
        Some(i) => {
            let path = args.get(i + 1).ok_or("--manager takes a file")?;
            let path = fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
            Some(in_builder(&path)?)
        }
        None => None,
    };
    run(builder_command(&runtime, &workspace_root()?, false)
        .args(["sh", "-c", HIDEBOOT_ESP_SCRIPT, "hideboot-esp"])
        .arg(in_builder(&disk)?)
        .arg(in_builder(&dir.join("recovery.efi"))?)
        .args(manager))?;

    // --display WxH: the screen QEMU's display announces through EDID,
    // the modes the firmware then offers — 1920x1080, 2560x1440, 3840x2160.
    let display: Vec<String> = match flag(args, "--display")? {
        Some(size) => {
            let (w, h) = size.split_once('x').ok_or("--display takes WIDTHxHEIGHT")?;
            vec![
                "-vga".into(),
                "none".into(),
                "-device".into(),
                format!("VGA,edid=on,xres={w},yres={h},vgamem_mb=64"),
            ]
        }
        None => vec!["-vga".into(), "std".into()],
    };
    let socket = dir.join("monitor.sock");
    let _ = fs::remove_file(&socket);
    let log = dir.join("hideboot-serial.log");
    let mut command = disk_qemu(arch, MINIMAL, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .args(&display)
        .args(["-display", "none"])
        .arg("-serial")
        .arg(format!("file:{}", log.display()))
        .arg("-monitor")
        .arg(format!("unix:{},server,nowait", socket.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", arch.qemu))?;
    let serial = || fs::read_to_string(&log).unwrap_or_default();
    let shots = [
        ("hideboot-menu.png", 0usize),
        ("hideboot-menu-recovery.png", 3),
    ];
    let result = (|| -> Result<Vec<PathBuf>, String> {
        let started = Instant::now();
        let mut monitor = loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => break stream,
                Err(_) if started.elapsed() < Duration::from_secs(10) => {
                    thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(format!("QEMU monitor: {e}")),
            }
        };
        let mut send = |line: &str| -> Result<(), String> {
            monitor
                .write_all(format!("{line}\n").as_bytes())
                .map_err(|e| format!("QEMU monitor: {e}"))
        };
        // A key down as hideBoot starts: one every 150 ms until the menu
        // is up. Not a digit and not Enter, which the menu would act on.
        while !serial().contains("(recovery)") {
            if started.elapsed() > Duration::from_secs(120) {
                return Err(format!(
                    "hideBoot's menu did not open; see {}",
                    log.display()
                ));
            }
            send("sendkey j")?;
            thread::sleep(Duration::from_millis(150));
        }
        thread::sleep(Duration::from_secs(1));
        let mut saved = Vec::new();
        let mut moved = 0;
        for (name, down) in shots {
            while moved < down {
                send("sendkey down")?;
                moved += 1;
                thread::sleep(Duration::from_millis(400));
            }
            thread::sleep(Duration::from_secs(1));
            let shot = monitor_path(name);
            send(&format!("screendump {} -f png", shot.display()))?;
            thread::sleep(Duration::from_secs(2));
            let png = dir.join(name);
            fs::rename(&shot, &png)
                .or_else(|_| fs::copy(&shot, &png).map(|_| ()))
                .map_err(|e| format!("QEMU did not write {name}: {e}"))?;
            saved.push(png);
        }
        Ok(saved)
    })();
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_file(&socket);
    let _ = fs::remove_file(&disk);
    for png in result? {
        println!("{}: {}", arch.name, png.display());
    }
    Ok(())
}

/// A path QEMU's monitor can be given: its commands are split on spaces, and
/// the checkout's path may have them.
fn monitor_path(name: &str) -> PathBuf {
    env::temp_dir().join(format!("hideos-{}-{name}", std::process::id()))
}

/// How long the desktop gets to reach the greeter before the picture.
/// llvmpipe on two CPUs is slow to draw the first frame.
const DESKTOP_WAIT: Duration = Duration::from_secs(90);

/// Boots a desktop edition from its disk, waits for the greeter, and saves
/// the screen.
/// `--then`, after logging in: steps separated by `;` — `key:QCODES` presses
/// keys together (`meta_l-t`), `type:TEXT` types a line and Enter,
/// `wait:SECONDS` waits.
fn desktop_screenshot(arch: Arch, edition: Edition, login: bool, then: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let dir = image_dir(edition, arch)?;
    let disk = dir.join("disk.raw");
    if !disk.is_file() {
        return Err(format!(
            "no disk in {}; run `cargo xtask install --edition {}` first",
            dir.display(),
            edition.name
        ));
    }
    let socket = dir.join("monitor.sock");
    let _ = fs::remove_file(&socket);
    let png = dir.join("screenshot.png");
    let _ = fs::remove_file(&png);
    let log = dir.join("serial.log");

    let mut command = disk_qemu(arch, edition, &dir, false)?;
    command
        .arg("-drive")
        .arg(format!("if=virtio,format=raw,file={}", disk.display()))
        .args(DESKTOP_DEVICES)
        .args(["-display", "none"])
        .arg("-serial")
        .arg(format!("file:{}", log.display()))
        .arg("-monitor")
        .arg(format!("unix:{},server,nowait", socket.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", arch.qemu))?;
    println!(
        "booting hideOS {} {}; picture in {}s",
        edition.name,
        arch.name,
        DESKTOP_WAIT.as_secs()
    );
    thread::sleep(DESKTOP_WAIT);
    let shot = monitor_path("screenshot.png");
    let result = UnixStream::connect(&socket)
        .and_then(|mut monitor| {
            if login {
                // The greeter starts with the password field focused.
                println!(
                    "logging in as {DEV_USER}; picture in {}s",
                    DESKTOP_WAIT.as_secs()
                );
                for c in DEV_USER.chars() {
                    let key = qcode(c).map_err(std::io::Error::other)?;
                    monitor.write_all(format!("sendkey {key}\n").as_bytes())?;
                    thread::sleep(Duration::from_millis(100));
                }
                monitor.write_all(b"sendkey ret\n")?;
                thread::sleep(DESKTOP_WAIT);
            }
            for step in then.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                match step.split_once(':') {
                    Some(("key", keys)) => {
                        monitor.write_all(format!("sendkey {keys}\n").as_bytes())?;
                        thread::sleep(Duration::from_secs(2));
                    }
                    Some(("type", text)) => {
                        for c in text.chars() {
                            let key = qcode(c).map_err(std::io::Error::other)?;
                            monitor.write_all(format!("sendkey {key}\n").as_bytes())?;
                            thread::sleep(Duration::from_millis(60));
                        }
                        monitor.write_all(b"sendkey ret\n")?;
                        thread::sleep(Duration::from_secs(2));
                    }
                    // The pointer, to `X Y` on the tablet: away from what it
                    // would hide.
                    Some(("mouse", at)) => {
                        monitor.write_all(format!("mouse_move {at}\n").as_bytes())?;
                        thread::sleep(Duration::from_secs(1));
                    }
                    Some(("wait", seconds)) => {
                        let seconds = seconds.parse().unwrap_or(5);
                        thread::sleep(Duration::from_secs(seconds));
                    }
                    _ => return Err(std::io::Error::other(format!("unknown step `{step}`"))),
                }
            }
            monitor.write_all(format!("screendump {} -f png\n", shot.display()).as_bytes())
        })
        .map_err(|e| format!("QEMU monitor: {e}"));
    thread::sleep(Duration::from_secs(3));
    let _ = fs::rename(&shot, &png).or_else(|_| fs::copy(&shot, &png).map(|_| ()));
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_file(&socket);
    result?;
    if !png.is_file() {
        return Err(format!(
            "QEMU did not write the screenshot; serial log in {}",
            log.display()
        ));
    }
    println!("{}: {}", arch.name, png.display());
    Ok(())
}

/// `cargo xtask publish`: the image `cargo xtask image` last built for an
/// edition, pushed to the channel's tag on GitHub's registry, by hand. The
/// token is gh's — `gh auth refresh -s write:packages` once — written for
/// skopeo into a file only the builder reads, and removed after.
fn publish(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let edition = find_edition(args)?;
    let channel = flag(args, "--channel")?.ok_or("--channel stable|beta|edge is required")?;
    if !["stable", "beta", "edge"].contains(&channel) {
        return Err(format!(
            "`{channel}` is not a channel: stable, beta or edge"
        ));
    }
    // `promote`, which the other channels come from, is x86_64's still.
    if arch.name != "x86_64" && channel != "edge" {
        return Err(format!("{} is published on edge alone", arch.name));
    }
    let dir = image_dir(edition, arch)?;
    let archive = dir.join("image.oci.tar");
    if !archive.is_file() {
        return Err(format!(
            "no image in {}; run `cargo xtask image --edition {}`",
            dir.display(),
            edition.name
        ));
    }
    let root = workspace_root()?;
    let digest = fs::read_to_string(dir.join("image.digest")).map_err(|e| e.to_string())?;
    let digest = digest.trim().trim_start_matches("sha256:").to_owned();
    // The image's extensions, each built for it, signed — unless one was
    // already, for this very image: `--prepare` does this part alone, on
    // the machine with the build store, and the push can then happen
    // where the registry's credentials are.
    for name in extensions_of(edition, arch.name) {
        let out = dir.join("sysext").join(name);
        let stamp = out.join("built-for");
        let built = fs::read_to_string(&stamp).is_ok_and(|s| s.trim() == digest)
            && out.join(format!("{name}.sysext.oci.tar")).is_file();
        if !built {
            build_sysext(
                arch,
                name,
                &digest,
                true,
                &format!(
                    "/src/target/images/{}-{}/sysext/{name}",
                    edition.name, arch.name
                ),
            )?;
            fs::write(&stamp, format!("{digest}\n")).map_err(|e| e.to_string())?;
        }
    }
    if args.iter().any(|a| a == "--prepare") {
        println!(
            "{}: prepared for {channel}; push with `cargo xtask publish` where gh is",
            edition.name
        );
        return Ok(());
    }
    let auth = ghcr_auth(&root)?;
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    let push = |archive: &Path, target: &str| -> Result<(), String> {
        let relative = archive
            .strip_prefix(&root)
            .map_err(|_| "the archive is outside the workspace".to_owned())?;
        run(builder_command(&runtime, &root, false)
            .args([
                "skopeo",
                "copy",
                "--authfile",
                "/src/target/.ghcr-auth.json",
            ])
            .arg(format!("oci-archive:/src/{}", relative.display()))
            .arg(target))?;
        println!("published {target}");
        Ok(())
    };
    // The image's extensions first: an update to the image fetches them,
    // and waits while one is missing.
    let result = (|| {
        for name in extensions_of(edition, arch.name) {
            push(
                &dir.join("sysext")
                    .join(name)
                    .join(format!("{name}.sysext.oci.tar")),
                &format!("docker://ghcr.io/youhide/hideos:ext-{name}-{digest}"),
            )?;
        }
        push(
            &archive,
            &format!(
                "docker://ghcr.io/youhide/hideos:{}",
                channel_tag(edition, channel, arch)
            ),
        )
    })();
    let _ = fs::remove_file(&auth);
    result
}

/// skopeo's credentials for ghcr.io, from gh's token, in a file only this
/// user reads, in the checkout so the builder sees it at /src. The caller
/// removes it. `GH_TOKEN` is taken first, as gh itself does: inside the
/// builder (`HIDEOS_CONTAINER=none`) there is no gh to ask.
fn ghcr_auth(root: &Path) -> Result<PathBuf, String> {
    let token = match env::var("GH_TOKEN").map(|t| t.trim().to_owned()) {
        Ok(token) if !token.is_empty() => token,
        _ => {
            let token = Command::new("gh")
                .args(["auth", "token"])
                .output()
                .map_err(|e| format!("running gh: {e}"))?;
            if !token.status.success() {
                return Err("gh has no token: `gh auth login`".to_owned());
            }
            String::from_utf8_lossy(&token.stdout).trim().to_owned()
        }
    };
    let auth = root.join("target/.ghcr-auth.json");
    use std::os::unix::fs::OpenOptionsExt;
    let encoded = base64_encode(format!("youhide:{token}").as_bytes());
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&auth)
        .map_err(|e| e.to_string())?;
    std::io::Write::write_all(
        &mut file,
        format!("{{\"auths\":{{\"ghcr.io\":{{\"auth\":\"{encoded}\"}}}}}}").as_bytes(),
    )
    .map_err(|e| e.to_string())?;
    Ok(auth)
}

/// Moves an edition's channel tag to the image another channel has: the
/// same image, not a rebuild, so what reaches beta is what edge machines
/// ran. Each channel only from the one before it — stable takes beta's
/// image, beta takes edge's — and only when every extension built for
/// that image is published, or the machines that follow would wait for it.
fn promote(args: &[String]) -> Result<(), String> {
    let edition = find_edition(args)?;
    let to = flag(args, "--to")?.ok_or("--to beta|stable is required")?;
    let from = match to {
        "beta" => "edge",
        "stable" => "beta",
        other => {
            return Err(format!(
                "`{other}` cannot be promoted to: beta takes edge's image, stable takes beta's"
            ));
        }
    };
    let root = workspace_root()?;
    let runtime = container_runtime().ok_or("neither docker nor podman is on PATH")?;
    let repository = "docker://ghcr.io/youhide/hideos";
    let auth = ghcr_auth(&root)?;
    let skopeo = |words: &[&str]| -> Result<String, String> {
        let output = builder_command(&runtime, &root, false)
            .args(["skopeo", words.first().copied().unwrap_or_default()])
            .args(["--authfile", "/src/target/.ghcr-auth.json"])
            .args(words.get(1..).unwrap_or_default())
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| format!("running skopeo: {e}"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(format!("skopeo {} failed", words.join(" ")))
        }
    };
    let result = (|| {
        let source = format!("{repository}:{}-{from}", edition.name);
        let digest = skopeo(&["inspect", "--format", "{{.Digest}}", &source])?;
        let digest = digest.trim().to_owned();
        let hex = digest.trim_start_matches("sha256:");
        if hex.len() != 64 {
            return Err(format!("{source} has no digest: `{digest}`"));
        }
        // Extensions are published under the system's digest — what a
        // client computes from the image — not the manifest's.
        let manifest = skopeo(&["inspect", "--raw", &source])?;
        let system = match json_string(&manifest, "os.hide.image.system") {
            Some(system) => system,
            // An image from before hideforge wrote it on the manifest: the
            // one built here, when it is the same image — the same config,
            // which lists every layer's content and which a push copies as
            // it is, where the manifest is written anew.
            None => {
                let dir = image_dir(edition, find_arch(&[])?)?;
                let local = skopeo(&[
                    "inspect",
                    "--raw",
                    &format!(
                        "oci-archive:/src/target/images/{}/image.oci.tar",
                        dir.file_name().unwrap_or_default().to_string_lossy()
                    ),
                ])?;
                let config = |m: &str| {
                    m.find("\"config\"")
                        .and_then(|at| m.get(at..))
                        .and_then(|m| json_string(m, "digest"))
                };
                if config(&manifest).is_none() || config(&manifest) != config(&local) {
                    return Err(format!(
                        "{source} names no system digest, and is not the image in {}",
                        dir.display()
                    ));
                }
                fs::read_to_string(dir.join("image.digest"))
                    .map_err(|e| e.to_string())?
                    .trim()
                    .to_owned()
            }
        };
        let system_hex = system.trim_start_matches("sha256:");
        if system_hex.len() != 64 {
            return Err(format!("{source}'s system digest is `{system}`"));
        }
        // The one architecture published, as `publish` has it.
        for name in extensions_of(edition, "x86_64") {
            let tag = format!("{repository}:ext-{name}-{system_hex}");
            skopeo(&["inspect", "--format", "{{.Digest}}", &tag]).map_err(|_| {
                format!("{source} boots {system}, and its {name} extension is not published: {tag}")
            })?;
            println!("  {name} extension published for it");
        }
        let target = format!("{repository}:{}-{to}", edition.name);
        skopeo(&["copy", &format!("{repository}@{digest}"), &target])?;
        println!("{} {to} is now {digest}, {from}'s image", edition.name);
        Ok(())
    })();
    let _ = fs::remove_file(&auth);
    result
}

/// The string value of the first `"key": "value"` in `json`: enough for
/// the registry's manifests, without a JSON parser in xtask.
fn json_string(json: &str, key: &str) -> Option<String> {
    let at = json.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = json.get(at..)?.trim_start().strip_prefix(':')?.trim_start();
    let value = rest.strip_prefix('"')?;
    Some(value.get(..value.find('"')?)?.to_owned())
}

/// The tag an edition's image has on a channel, as `hide` asks for it
/// (crates/hide/src/channel.rs says why not one tag for both).
fn channel_tag(edition: Edition, channel: &str, arch: Arch) -> String {
    match arch.name {
        "x86_64" => format!("{}-{channel}", edition.name),
        other => format!("{}-{channel}-{other}", edition.name),
    }
}

/// The system extensions hideOS publishes for each of an edition's
/// images: NVIDIA's driver for the Workstation, whose display it is. For
/// x86_64 alone, whose kernel's build tree the `linux` recipe keeps.
fn extensions_of(edition: Edition, arch: &str) -> &'static [&'static str] {
    match (edition.name, arch) {
        ("workstation", "x86_64") => &["nvidia"],
        _ => &[],
    }
}

/// Standard base64, for the registry auth file: the one place xtask needs it.
fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                let index = ((n >> (18 - 6 * i)) & 63) as usize;
                out.push(char::from(TABLE[index]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Publishes `site/`, with the wiki rendered into it, to the `gh-pages`
/// branch, which GitHub Pages serves. By hand, on purpose: nothing deploys
/// on push. The branch holds only the built site, one commit per publish,
/// each naming the main commit it came from.
fn publish_site() -> Result<(), String> {
    let root = workspace_root()?;
    // The wiki, rendered now from the pages as committed: site/wiki is not
    // checked in, and each page names the commit it was built from.
    let pages = wiki::generate(&root)?;
    println!("wiki: {pages} pages");
    // Everything in site/, with the pictures that were looked at and
    // committed, not whatever the last local run left in target/.
    let script = r#"
set -eu
root="$1"
source_commit=$(git -C "$root" rev-parse --short HEAD)
tree=$(mktemp -d)
trap 'git -C "$root" worktree remove --force "$tree" >/dev/null 2>&1 || true' EXIT
if git -C "$root" ls-remote --exit-code --heads origin gh-pages >/dev/null 2>&1; then
    git -C "$root" fetch -q origin gh-pages
    git -C "$root" worktree add -q "$tree" -B gh-pages origin/gh-pages
else
    git -C "$root" worktree add -q --detach "$tree"
    git -C "$tree" checkout -q --orphan gh-pages
fi
git -C "$tree" rm -rqf --ignore-unmatch . >/dev/null
cp -R "$root/site/." "$tree/"
# Plain files, not a Jekyll site.
touch "$tree/.nojekyll"
git -C "$tree" add -A
if git -C "$tree" diff --cached --quiet; then
    echo "site unchanged"
    exit 0
fi
git -C "$tree" commit -q -m "site: from $source_commit"
git -C "$tree" push -q origin gh-pages
echo "published from $source_commit"
"#;
    run(Command::new("sh")
        .args(["-c", script, "publish-site"])
        .arg(&root))
}

/// The QEMU key name that types `c` on a US keyboard.
fn qcode(c: char) -> Result<String, String> {
    let plain = |name: &str| Ok(name.to_owned());
    let shifted = |name: &str| Ok(format!("shift-{name}"));
    match c {
        'a'..='z' | '0'..='9' => plain(&c.to_string()),
        'A'..='Z' => shifted(&c.to_ascii_lowercase().to_string()),
        ' ' => plain("spc"),
        '-' => plain("minus"),
        '=' => plain("equal"),
        '/' => plain("slash"),
        '.' => plain("dot"),
        ',' => plain("comma"),
        ';' => plain("semicolon"),
        '\'' => plain("apostrophe"),
        '\\' => plain("backslash"),
        '_' => shifted("minus"),
        '+' => shifted("equal"),
        '|' => shifted("backslash"),
        ':' => shifted("semicolon"),
        '"' => shifted("apostrophe"),
        '~' => shifted("grave_accent"),
        '>' => shifted("dot"),
        '<' => shifted("comma"),
        '?' => shifted("slash"),
        '*' => shifted("8"),
        '$' => shifted("4"),
        '&' => shifted("7"),
        '!' => shifted("1"),
        '@' => shifted("2"),
        '#' => shifted("3"),
        '%' => shifted("5"),
        '(' => shifted("9"),
        ')' => shifted("0"),
        other => Err(format!("no key for {other:?}")),
    }
}

// ---------------------------------------------------------------------------
// firmware-smoke

/// What the serial console prints once the firmware has initialised the
/// platform and moved on to choosing something to boot. With no disk and no
/// network there is nothing to choose, which is the point: reaching this line
/// proves QEMU, the firmware and the variable store work together, and that
/// is everything H2's disk boot will stand on.
const BDS_MARKERS: &[&str] = &["BdsDxe", "UEFI Interactive Shell", "Shell>"];

fn firmware_smoke(args: &[String]) -> Result<(), String> {
    let arch = find_arch(args)?;
    let (code, vars_template) = find_firmware(arch).ok_or_else(|| {
        format!(
            "no {} UEFI firmware found; `cargo xtask doctor` says where it was looked for",
            arch.name
        )
    })?;

    let dir = workspace_root()?.join("target").join("firmware-smoke");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;

    // The variable store is written by the firmware, so every run gets a
    // fresh copy. A store left over from an earlier run is state the test did
    // not set up.
    let vars = dir.join(format!("{}-vars.fd", arch.name));
    fs::copy(&vars_template, &vars).map_err(|e| format!("{}: {e}", vars.display()))?;

    let log = dir.join(format!("{}.log", arch.name));
    let _ = fs::remove_file(&log);

    let mut command = Command::new(arch.qemu);
    for accel in accelerators(arch) {
        command.args(["-accel", accel]);
    }
    command
        .args(arch.machine)
        .args(["-m", "512", "-smp", "2"])
        .args(["-display", "none", "-monitor", "none", "-nic", "none"])
        .arg("-serial")
        .arg(format!("file:{}", log.display()))
        .arg("-drive")
        .arg(format!(
            "if=pflash,format=raw,unit=0,readonly=on,file={}",
            code.display()
        ))
        .arg("-drive")
        .arg(format!(
            "if=pflash,format=raw,unit=1,file={}",
            vars.display()
        ))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    println!(
        "booting {} firmware {} (timeout {}s)",
        arch.name,
        code.display(),
        arch.timeout.as_secs()
    );
    let started = Instant::now();
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", arch.qemu))?;

    let outcome = loop {
        let serial = match fs::read(&log) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            Err(error) => break Err(format!("{}: {error}", log.display())),
        };
        if let Some(marker) = BDS_MARKERS.iter().find(|marker| serial.contains(*marker)) {
            break Ok(format!(
                "reached boot device selection (`{marker}`) in {:.1}s",
                started.elapsed().as_secs_f64()
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                break Err(format!(
                    "{} exited ({status}) before the firmware reached boot device selection",
                    arch.qemu
                ));
            }
            Ok(None) => {}
            Err(error) => break Err(format!("waiting on {}: {error}", arch.qemu)),
        }
        if started.elapsed() > arch.timeout {
            break Err(format!(
                "no sign of boot device selection after {}s",
                arch.timeout.as_secs()
            ));
        }
        thread::sleep(Duration::from_millis(200));
    };

    let _ = child.kill();
    let output = child.wait_with_output().ok();

    match outcome {
        Ok(message) => {
            println!("{}: {message}", arch.name);
            Ok(())
        }
        Err(message) => {
            if let Some(output) = output.filter(|output| !output.stderr.is_empty()) {
                eprintln!(
                    "{} said:\n{}",
                    arch.qemu,
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            Err(format!(
                "{}: {message}; serial log in {}",
                arch.name,
                log.display()
            ))
        }
    }
}

// ---------------------------------------------------------------------------
// helpers

// ---------------------------------------------------------------------------
// The round of tests

/// Every test, the longest first, so that the last to start are short and
/// the lanes finish together.
const ROUND: &[&str] = &[
    "nvidia-test",
    "update-test",
    "setup-test",
    "installer-test --edition workstation",
    "host-install-test",
    "desktop-test",
    "registry-test",
    "secureboot-test",
    "seal-test",
    "beside-test",
    "crypt-test",
    "sysext-test",
    "installer-test",
    "power-test",
    "net-test",
    "hw-test",
    "console-test",
];

/// `cargo xtask`, in a lane's copy of the checkout. A container of its own
/// has the lane at /src. Inside the builder (`HIDEOS_CONTAINER=none`) every
/// lane is in the one container, so each gets a mount namespace with its
/// copy bound there: /src is the path hideforge hashes and what xtask
/// writes into its commands, and the other lanes keep their own.
fn lane_command(dir: &Path, inside: bool) -> Command {
    if !inside {
        let mut command = Command::new("cargo");
        command.arg("xtask").current_dir(dir);
        return command;
    }
    let mut command = Command::new("unshare");
    command
        .args(["--mount", "--propagation", "private", "sh", "-c"])
        .arg("mount --bind \"$1\" /src && cd /src && shift && exec \"$@\"")
        .arg("lane")
        .arg(dir)
        .args(["cargo", "xtask"]);
    command
}

/// Runs tests side by side. A test owns its image directory — the disks,
/// the firmware's variables, the logs — so each lane is a copy of the
/// checkout, with its own `target/`, and runs its tests one at a time.
/// What the lanes share is the builder's work volume, where hideforge
/// takes turns on a recipe or an image (`Layout::lock`), so a lane finds
/// in the store what another just built.
fn round(args: &[String]) -> Result<(), String> {
    let lanes = match flag(args, "--lanes")? {
        Some(n) => n
            .parse::<usize>()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| format!("--lanes `{n}` is not a positive number"))?,
        // A guest has two CPUs, and spends much of a test waiting on its
        // firmware and its boots; past three lanes the image assembly they
        // take turns at is what they wait for.
        None => thread::available_parallelism()
            .map_or(1, |n| n.get() / 2)
            .clamp(1, 3),
    };
    let named: Vec<String> = args
        .iter()
        .enumerate()
        .filter(|&(i, a)| {
            a != "--lanes" && args.get(i.wrapping_sub(1)).is_none_or(|p| p != "--lanes")
        })
        .map(|(_, a)| a.clone())
        .collect();
    let tests: Vec<String> = if named.is_empty() {
        ROUND.iter().map(|t| (*t).to_owned()).collect()
    } else {
        // `installer-test --edition workstation` is one test: a word that
        // starts with `--` belongs to the test before it.
        let mut tests: Vec<String> = Vec::new();
        for word in named {
            match tests.last_mut() {
                Some(last) if word.starts_with("--") || last.ends_with(" --edition") => {
                    last.push(' ');
                    last.push_str(&word);
                }
                _ => tests.push(word),
            }
        }
        tests
    };
    let lanes = lanes.min(tests.len().max(1));
    let root = workspace_root()?;
    let logs = root.join("target").join("logs");
    fs::create_dir_all(&logs).map_err(|e| format!("creating {}: {e}", logs.display()))?;
    let summary = logs.join("round.log");
    fs::write(&summary, "").map_err(|e| format!("writing {}: {e}", summary.display()))?;

    // Each image once, here, before the lanes: assembling one is gigabytes
    // of writing, and lanes that each assembled their own would wait on the
    // disk together. Every test of the round starts from Minimal; the
    // Workstation's are the ones that name it.
    let arch = find_arch(&[])?;
    let version = image_version()?;
    println!("the images, once for every lane");
    build_image(arch, MINIMAL, version, "", None)?;
    let workstation = ["nvidia", "setup", "desktop", "workstation"];
    if tests
        .iter()
        .any(|t| workstation.iter().any(|w| t.contains(w)))
        && let Some(edition) = EDITIONS.iter().copied().find(|e| e.name == "workstation")
    {
        build_image(arch, edition, version, "", None)?;
    }

    let inside = container_runtime().as_deref() == Some(INSIDE);
    let mut dirs = Vec::new();
    for lane in 1..=lanes {
        let dir = root.join("target").join("lanes").join(lane.to_string());
        fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        // The checkout as it is, uncommitted changes and `.git` with it:
        // hideforge's workspace snapshot asks git what is tracked. `-a`
        // keeps the times, so cargo in the builder, which sees every lane
        // at /src, finds hideforge as fresh as the last lane left it.
        let status = Command::new("rsync")
            .args(["-a", "--delete", "--exclude", "/target"])
            .arg(format!("{}/", root.display()))
            .arg(format!("{}/", dir.display()))
            .status()
            .map_err(|e| format!("running rsync: {e}"))?;
        if !status.success() {
            return Err(format!("copying the checkout to {} failed", dir.display()));
        }
        share_images(
            &root.join("target").join("images"),
            &dir.join("target").join("images"),
        )?;
        dirs.push(dir);
    }
    println!(
        "{} test(s) in {lanes} lane(s); logs in {}",
        tests.len(),
        logs.display()
    );

    let queue = std::sync::Mutex::new(tests.into_iter().collect::<std::collections::VecDeque<_>>());
    let results = std::sync::Mutex::new(Vec::new());
    thread::scope(|scope| {
        for (lane, dir) in dirs.iter().enumerate() {
            let (queue, results, logs, summary) = (&queue, &results, &logs, &summary);
            // In a function, so the queue is locked only while a test is
            // taken from it, not while it runs.
            let next = move || queue.lock().ok().and_then(|mut q| q.pop_front());
            scope.spawn(move || {
                while let Some(test) = next() {
                    let name: String = test
                        .chars()
                        .filter_map(|c| match c {
                            ' ' => Some('_'),
                            '-' => None,
                            c => Some(c),
                        })
                        .collect();
                    let log = logs.join(format!("round-{name}.log"));
                    let started = Instant::now();
                    println!("lane {}: {test}", lane + 1);
                    let passed = fs::File::create(&log)
                        .and_then(|out| {
                            let err = out.try_clone()?;
                            lane_command(dir, inside)
                                .args(test.split_whitespace())
                                .stdin(Stdio::null())
                                .stdout(out)
                                .stderr(err)
                                .status()
                        })
                        .is_ok_and(|s| s.success());
                    let line = format!(
                        "{test}: {} ({} min, lane {})",
                        if passed { "ok" } else { "FAILED" },
                        started.elapsed().as_secs() / 60,
                        lane + 1
                    );
                    println!("{line}");
                    if let Ok(mut file) = fs::OpenOptions::new().append(true).open(summary) {
                        use std::io::Write as _;
                        let _ = writeln!(file, "{line}");
                    }
                    if let Ok(mut r) = results.lock() {
                        r.push((test, passed));
                    }
                }
            });
        }
    });
    let results = results.into_inner().unwrap_or_default();
    let failed: Vec<&str> = results
        .iter()
        .filter(|(_, passed)| !passed)
        .map(|(t, _)| t.as_str())
        .collect();
    if failed.is_empty() {
        println!("round: {} test(s) passed", results.len());
        Ok(())
    } else {
        Err(format!(
            "{} test(s) failed: {}",
            failed.len(),
            failed.join(", ")
        ))
    }
}

/// Gives a lane the images assembled in `from`: each file hideforge's stamp
/// lists, hard-linked, and the stamp, so hideforge in the lane finds the
/// image assembled from its inputs and leaves it. Links, not copies — no
/// test writes into an image's files, and hideforge removes them before it
/// assembles again rather than writing through a link.
fn share_images(from: &Path, to: &Path) -> Result<(), String> {
    const STAMP: &str = ".hideforge-image";
    for entry in fs::read_dir(from).into_iter().flatten().flatten() {
        let source = entry.path();
        let Ok(stamp) = fs::read_to_string(source.join(STAMP)) else {
            continue;
        };
        let target = to.join(entry.file_name());
        fs::create_dir_all(&target).map_err(|e| format!("creating {}: {e}", target.display()))?;
        let _ = fs::remove_file(target.join(STAMP));
        for name in stamp.lines().skip(1).filter_map(|l| l.split('\t').next()) {
            if name.is_empty() || name.contains('/') {
                continue;
            }
            let _ = fs::remove_file(target.join(name));
            fs::hard_link(source.join(name), target.join(name))
                .map_err(|e| format!("linking {name} into {}: {e}", target.display()))?;
        }
        fs::write(target.join(STAMP), &stamp)
            .map_err(|e| format!("writing {}: {e}", target.join(STAMP).display()))?;
    }
    Ok(())
}

/// `--name VALUE`, if present.
fn flag<'a>(args: &'a [String], name: &str) -> Result<Option<&'a str>, String> {
    match args.iter().position(|arg| arg == name) {
        None => Ok(None),
        Some(at) => args
            .get(at + 1)
            .map(|value| Some(value.as_str()))
            .ok_or_else(|| format!("{name} needs a value")),
    }
}

/// The directory holding the workspace `Cargo.toml`. xtask's own manifest is
/// two levels below it.
fn workspace_root() -> Result<PathBuf, String> {
    let manifest = env::var("CARGO_MANIFEST_DIR")
        .map_err(|_| "CARGO_MANIFEST_DIR is not set; run this through `cargo xtask`")?;
    Path::new(&manifest)
        .ancestors()
        .nth(2)
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("{manifest} has no workspace root above it"))
}

fn run(command: &mut Command) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|e| format!("could not run {command:?}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        // Pass the child's own exit code through where there is one, so
        // `builder run -- false` behaves like `false`.
        process::exit(status.code().unwrap_or(1));
    }
}

#[cfg(test)]
mod tests {
    use super::{has_panel, hide_serial_port};

    /// A header, then `structure`, then two bytes of strings, in a buffer
    /// longer than that, as QEMU writes it.
    fn tree(structure: &[u8]) -> Vec<u8> {
        let (at, len) = (40, structure.len() as u32);
        let header = [0xd00d_feed, 4096, at, at + len, 0, 17, 16, 0, 2, len];
        let mut tree: Vec<u8> = header.iter().flat_map(|n: &u32| n.to_be_bytes()).collect();
        tree.extend_from_slice(structure);
        tree.extend_from_slice(b"s\0");
        tree.resize(4096, 0);
        tree
    }

    #[test]
    fn a_panel_is_one_colour_across_the_top() {
        let picture = |pixel: &dyn Fn(usize, usize) -> [u8; 3]| {
            let mut ppm = b"P6\n100 20\n255\n".to_vec();
            for y in 0..20 {
                ppm.extend((0..100).flat_map(|x| pixel(x, y)));
            }
            ppm
        };
        let wallpaper = |x: usize| [x as u8; 3];
        // The pointer is over the panel's corner.
        assert!(has_panel(&picture(&|x, y| match (x, y) {
            (0..9, 0..6) => [255; 3],
            (_, 0..6) => [39; 3],
            _ => wallpaper(x),
        })));
        // A dark window over the middle, and the dock below it.
        assert!(has_panel(&picture(&|x, y| match y {
            0..17 => [39; 3],
            _ => wallpaper(x),
        })));
        assert!(!has_panel(&picture(&|x, _| wallpaper(x))));
        assert!(!has_panel(&picture(&|_, _| [39; 3])));
        assert!(!has_panel(b""));
        assert!(!has_panel(b"P6\n100 20\n255\nshort"));
    }

    #[test]
    fn the_serial_port_is_hidden_and_the_rest_kept() {
        let hidden = hide_serial_port(&tree(
            b"arm,pl031\0arm,primecell\0arm,pl011\0arm,primecell\0",
        ))
        .unwrap();
        assert_eq!(hidden[4..8], (hidden.len() as u32).to_be_bytes());
        assert_eq!(
            &hidden[40..],
            b"arm,pl031\0arm,primecell\0off,pl011\0off,primecell\0s\0"
        );
    }

    #[test]
    fn what_has_no_port_to_hide_is_refused() {
        assert!(hide_serial_port(&tree(b"arm,pl031\0arm,primecell\0")).is_err());
        assert!(hide_serial_port(b"not a device tree").is_err());
    }

    #[test]
    fn a_manifest_names_its_config_and_system() {
        let manifest = r#"{"schemaVersion":2,"config":{"mediaType":"x","digest":"sha256:c0","size":1},
            "annotations": { "os.hide.image.system" : "sha256:5y5" }}"#;
        assert_eq!(
            super::json_string(manifest, "os.hide.image.system").as_deref(),
            Some("sha256:5y5")
        );
        let config = manifest
            .find("\"config\"")
            .and_then(|at| manifest.get(at..));
        assert_eq!(
            config
                .and_then(|m| super::json_string(m, "digest"))
                .as_deref(),
            Some("sha256:c0")
        );
        assert_eq!(super::json_string(manifest, "missing"), None);
    }

    #[test]
    fn base64_as_registries_read_it() {
        assert_eq!(super::base64_encode(b"youhide:abc"), "eW91aGlkZTphYmM=");
        assert_eq!(super::base64_encode(b"ab"), "YWI=");
        assert_eq!(super::base64_encode(b"abc"), "YWJj");
        assert_eq!(super::base64_encode(b""), "");
    }

    use super::without_kernel_messages;

    #[test]
    fn kernel_messages_come_out_even_mid_line() {
        let serial = "[    1.405627] Run /usr/bin/oxinit as init process\n\
                      hideOS: booted o[    1.422250] echo (76) used greatest stack depth\n\
                      n hideos\n\
                      a [bracket] stays\n";
        assert_eq!(
            without_kernel_messages(serial),
            "hideOS: booted on hideos\na [bracket] stays\n"
        );
    }
}
