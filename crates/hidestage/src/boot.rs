//! The boot sequence. Linux only.

use std::convert::Infallible;
use std::fs;
use std::io::Write as _;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use composefs_ioctls::fsverity::fs_ioc_measure_verity;
use hidestage::{Config, hex, partition_named};
use rustix::fs::{CWD, Mode, OFlags};
use rustix::mount::{
    FsMountFlags, FsOpenFlags, MountAttrFlags, MountFlags, MoveMountFlags, fsconfig_create,
    fsconfig_set_fd, fsconfig_set_flag, fsconfig_set_string, fsmount, fsopen, mount, mount_bind,
    mount_move, move_mount,
};

/// Where the btrfs root is mounted, top level, before the system exists.
const DISK: &str = "/run/hidestage/disk";
/// Where the system is assembled before it becomes `/`.
pub const SYSROOT: &str = "/sysroot";
/// Subvolumes on the root partition. See ARCHITECTURE.md, "Disk layout".
const STORE: &str = "@store";
/// Writable subvolumes, and where they go in the system.
const BINDS: &[(&str, &str)] = &[
    ("@etc", "etc"),
    ("@var", "var"),
    ("@home", "home"),
    ("@store", "hideos"),
];
/// Bound only where it exists: disks installed before hibernation have none.
const SWAP: (&str, &str) = ("@swap", "swap");
/// The ESP, where the TPM-sealed key is. `hide install` names it.
const ESP_LABEL: &str = "hideos-esp";
/// The screen's first terminal, by name: /dev/tty0 is whichever is in
/// front, which the desktop changes.
const SCREEN: &str = "/dev/tty1";
/// How long to wait for the root partition to appear.
const DEVICE_TIMEOUT: Duration = Duration::from_secs(30);
/// fs-verity's identifier for SHA-256.
const FS_VERITY_HASH_ALG_SHA256: u8 = 1;

#[derive(Debug, thiserror::Error)]
pub enum BootError {
    #[error("{what}: {source}")]
    Os {
        what: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{0}")]
    Config(#[from] hidestage::ConfigError),
    #[error("no partition named `{0}` appeared within 30 seconds")]
    NoRoot(String),
    #[error(
        "the system image does not match the one this kernel was signed with\n  \
         expected sha256:{expected}\n  found    sha256:{found}"
    )]
    Seal { expected: String, found: String },
    #[error("starting {0}: {1}")]
    Exec(PathBuf, std::io::Error),
    #[error("the encrypted root: {0}")]
    Crypt(String),
}

pub fn os(what: impl Into<String>) -> impl FnOnce(rustix::io::Errno) -> BootError {
    let what = what.into();
    move |errno| BootError::Os {
        what,
        source: errno.into(),
    }
}

fn io(what: impl Into<String>) -> impl FnOnce(std::io::Error) -> BootError {
    let what = what.into();
    move |source| BootError::Os { what, source }
}

/// The whole boot. Returns only on failure: on success the process has
/// become oxinit.
pub fn run() -> Result<Infallible, BootError> {
    mount_pseudo_filesystems()?;
    wire_console();
    say("hidestage: starting");
    say(&format!("hidestage: secure boot {}", secure_boot_state()));

    let cmdline = fs::read_to_string("/proc/cmdline").map_err(io("reading /proc/cmdline"))?;
    let config = Config::from_cmdline(&cmdline)?;

    let partition = wait_for_partition(&config.root_label)?;
    let device = crate::unlock::open(&partition, ESP_LABEL)?;
    // Before anything mounts the disk: a hibernated system's filesystems
    // are mounted in the image, and writing to them first loses that
    // system's writes, or the filesystem.
    resume(&device);
    // After the resume, not before: a resumed system is one whose boot
    // already finished, and nothing in it would disarm a watchdog armed
    // here. A partition that never appears still ends the boot, by the
    // timeout in wait_for_partition.
    if let Some(seconds) = config.watchdog {
        say(&format!("hidestage: {}", arm_watchdog(seconds)));
    }
    fs::create_dir_all(DISK).map_err(io(format!("creating {DISK}")))?;
    mount(device.as_path(), DISK, "btrfs", MountFlags::NOATIME, None)
        .map_err(os(format!("mounting {} on {DISK}", device.display())))?;

    let store = Path::new(DISK).join(STORE);
    let image = open_verified_image(&store, &config.image)?;
    say(&format!(
        "hidestage: seal ok, sha256:{}",
        hex(&config.image)
    ));

    mount_composefs(image, &store.join("objects"))?;
    crate::sysext::merge(&store, &config.image);
    for (subvolume, target) in BINDS {
        let from = Path::new(DISK).join(subvolume);
        let to = Path::new(SYSROOT).join(target);
        mount_bind(&from, &to).map_err(os(format!("binding {subvolume} to /{target}")))?;
    }
    let (subvolume, target) = SWAP;
    let from = Path::new(DISK).join(subvolume);
    if from.is_dir() {
        let to = Path::new(SYSROOT).join(target);
        mount_bind(&from, &to).map_err(os(format!("binding {subvolume} to /{target}")))?;
    }
    // /tmp is a directory in the sealed image, so read-only until something
    // is mounted on it; programs that write there — dbus-run-session, for
    // the session bus — fail before the desktop starts.
    let tmp = Path::new(SYSROOT).join("tmp");
    mount(
        "tmpfs",
        &tmp,
        "tmpfs",
        MountFlags::NOSUID | MountFlags::NODEV,
        Some(c"mode=1777"),
    )
    .map_err(os("mounting /tmp"))?;

    switch_root(&config.init)
}

/// /proc, /sys, /dev and /run, which nothing works without. The kernel gives
/// an initramfs none of them.
fn mount_pseudo_filesystems() -> Result<(), BootError> {
    for (source, target, fstype, flags) in [
        (
            "proc",
            "/proc",
            "proc",
            MountFlags::NOSUID | MountFlags::NODEV | MountFlags::NOEXEC,
        ),
        (
            "sysfs",
            "/sys",
            "sysfs",
            MountFlags::NOSUID | MountFlags::NODEV | MountFlags::NOEXEC,
        ),
        ("devtmpfs", "/dev", "devtmpfs", MountFlags::NOSUID),
        (
            "tmpfs",
            "/run",
            "tmpfs",
            MountFlags::NOSUID | MountFlags::NODEV,
        ),
    ] {
        fs::create_dir_all(target).map_err(io(format!("creating {target}")))?;
        mount(source, target, fstype, flags, None).map_err(os(format!("mounting {target}")))?;
    }
    Ok(())
}

/// Makes the screen the console where the one the kernel chose is not there.
///
/// `console=ttyS0` names a serial port whether or not the machine has one:
/// the driver registers its ports regardless, so `/dev/console` opens, and
/// every write to it is an I/O error. A machine without a serial port —
/// Apple's virtualization, most laptops — would boot with nobody told
/// anything, and ask for the disk's passphrase where nobody can answer.
///
/// The screen's terminal goes over `/dev/console` itself, not only over
/// this process's descriptors: the passphrase is asked there, and what
/// oxinit starts opens it by name. /dev moves into the system with it.
/// Whatever fails here is left as it was: a boot without a console is
/// still a boot.
fn wire_console() {
    // An empty line, because only a write tells: the port opens, and
    // answers for its settings, as if it were there.
    if rustix::io::write(rustix::stdio::stderr(), b"\n") != Err(rustix::io::Errno::IO) {
        return;
    }
    let Ok(screen) = rustix::fs::open(SCREEN, OFlags::RDWR | OFlags::NOCTTY, Mode::empty()) else {
        return;
    };
    if rustix::io::write(&screen, b"\n").is_err() {
        return;
    }
    let _ = mount_bind(SCREEN, "/dev/console");
    let _ = rustix::stdio::dup2_stdin(&screen);
    let _ = rustix::stdio::dup2_stdout(&screen);
    let _ = rustix::stdio::dup2_stderr(&screen);
    say("hidestage: the kernel's console cannot be written to; using the screen");
}

/// Starts the hardware watchdog and lets go of it without stopping it: the
/// kernel then leaves it running, and unless `hide boot-ok` stops it once
/// the system is up, it resets the machine — which the boot manager counts
/// as a failed attempt of this deployment. That is what turns a boot that
/// hangs, anywhere from here to the desktop, into a way back. A machine
/// without a watchdog boots the same, without that protection.
fn arm_watchdog(seconds: u32) -> String {
    let device = match rustix::fs::open(
        "/dev/watchdog",
        OFlags::WRONLY | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(device) => device,
        Err(_) => return "no watchdog; a hung boot will not be noticed".to_owned(),
    };
    let wanted = i32::try_from(seconds).unwrap_or(i32::MAX);
    match crate::sys::set_watchdog_timeout(&device, wanted) {
        // Closed without the magic character: it keeps running.
        Ok(applied) => format!("watchdog armed, {applied} s to come up"),
        Err(error) => format!("watchdog armed at its own timeout ({error} setting {seconds} s)"),
    }
}

/// "on", "off" or "unknown", for the console: whether the firmware checked
/// the signature of the UKI this is running from. Only reported; the seal
/// does not depend on it, and a machine without EFI variables still boots.
fn secure_boot_state() -> &'static str {
    let efivars = "/sys/firmware/efi/efivars";
    if Path::new("/sys/firmware/efi").is_dir() {
        let _ = mount(
            "efivarfs",
            efivars,
            "efivarfs",
            MountFlags::NOSUID | MountFlags::NODEV | MountFlags::NOEXEC | MountFlags::RDONLY,
            None,
        );
    }
    match fs::read(hidestage::SECURE_BOOT_VARIABLE)
        .ok()
        .and_then(|v| hidestage::secure_boot(&v))
    {
        Some(true) => "on",
        Some(false) => "off",
        None => "unknown",
    }
}

/// Resumes a hibernated system, if there is one: the kernel reads the
/// image from the swap file at the offset `hide swap` recorded and, when
/// it finds one, becomes that system — this call does not return. When
/// there is no image, the write fails or returns, and the boot goes on.
/// Nothing here can stop a boot: every failure is a boot without resume.
fn resume(device: &Path) {
    let Some(offset) = fs::read(hidestage::RESUME_VARIABLE)
        .ok()
        .and_then(|v| hidestage::resume_offset(&v))
    else {
        return;
    };
    let Ok(stat) = rustix::fs::stat(device) else {
        return;
    };
    let (major, minor) = (
        rustix::fs::major(stat.st_rdev),
        rustix::fs::minor(stat.st_rdev),
    );
    if fs::write("/sys/power/resume_offset", offset.to_string()).is_err() {
        return;
    }
    say(&format!(
        "hidestage: looking for a hibernated system at {major}:{minor}+{offset}"
    ));
    // Returns only when there is nothing to resume.
    let _ = fs::write("/sys/power/resume", format!("{major}:{minor}"));
}

/// Polls sysfs for the partition named `label`, the way a person would wait
/// for a slow disk: the kernel has no event to wait on before userspace has a
/// device manager, and the initrd has none.
fn wait_for_partition(label: &str) -> Result<PathBuf, BootError> {
    let started = Instant::now();
    loop {
        if let Ok(entries) = fs::read_dir("/sys/class/block") {
            for entry in entries.flatten() {
                let uevent = fs::read_to_string(entry.path().join("uevent")).unwrap_or_default();
                if let Some(devname) = partition_named(&uevent, label) {
                    return Ok(Path::new("/dev").join(devname));
                }
            }
        }
        if started.elapsed() > DEVICE_TIMEOUT {
            return Err(BootError::NoRoot(label.to_owned()));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Opens the deployment's EROFS image and checks its fs-verity digest against
/// the one on the command line. This is the seal: the kernel was signed with
/// that digest, and a different image is refused here, before anything in it
/// runs.
pub fn open_verified_image(store: &Path, expected: &[u8; 32]) -> Result<OwnedFd, BootError> {
    let path = store.join("images").join(hex(expected));
    let image = rustix::fs::open(&path, OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty())
        .map_err(os(format!("opening {}", path.display())))?;
    let found: [u8; 32] =
        fs_ioc_measure_verity(image.as_fd(), FS_VERITY_HASH_ALG_SHA256).map_err(|e| {
            BootError::Os {
                what: format!("measuring fs-verity of {}", path.display()),
                source: std::io::Error::other(e.to_string()),
            }
        })?;
    if &found != expected {
        return Err(BootError::Seal {
            expected: hex(expected),
            found: hex(&found),
        });
    }
    Ok(image)
}

/// The image as `/sysroot`: EROFS metadata over overlayfs, file contents
/// from the object store, each one checked against the digest the image
/// records for it on every open. `verity=require` makes a file without
/// fs-verity, or with a different digest, unreadable rather than trusted.
fn mount_composefs(image: OwnedFd, objects: &Path) -> Result<(), BootError> {
    let root = composefs_mount(image, objects)?;
    fs::create_dir_all(SYSROOT).map_err(io(format!("creating {SYSROOT}")))?;
    move_mount(
        &root,
        "",
        CWD,
        SYSROOT,
        MoveMountFlags::MOVE_MOUNT_F_EMPTY_PATH,
    )
    .map_err(os(format!("attaching the system at {SYSROOT}")))?;
    Ok(())
}

/// A composefs image as a detached, read-only mount, for the caller to
/// attach: the system at /sysroot, an extension under /run.
pub fn composefs_mount(image: OwnedFd, objects: &Path) -> Result<OwnedFd, BootError> {
    let erofs = fsopen("erofs", FsOpenFlags::FSOPEN_CLOEXEC).map_err(os("opening erofs"))?;
    fsconfig_set_flag(&erofs, "ro").map_err(os("erofs ro"))?;
    let source = format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&image));
    fsconfig_set_string(&erofs, "source", source.as_str()).map_err(os("erofs source"))?;
    fsconfig_create(&erofs).map_err(os("creating the erofs mount"))?;
    let erofs_mount = fsmount(
        &erofs,
        FsMountFlags::FSMOUNT_CLOEXEC,
        MountAttrFlags::empty(),
    )
    .map_err(os("mounting the erofs image"))?;

    let objects_dir = rustix::fs::open(
        objects,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(os(format!("opening {}", objects.display())))?;

    let overlay = fsopen("overlay", FsOpenFlags::FSOPEN_CLOEXEC).map_err(os("opening overlay"))?;
    for (key, value) in [
        ("source", "composefs:hideos"),
        ("metacopy", "on"),
        ("redirect_dir", "on"),
        ("verity", "require"),
    ] {
        fsconfig_set_string(&overlay, key, value).map_err(os(format!("overlay {key}={value}")))?;
    }
    fsconfig_set_fd(&overlay, "lowerdir+", &erofs_mount).map_err(os("overlay lowerdir+"))?;
    fsconfig_set_fd(&overlay, "datadir+", &objects_dir).map_err(os("overlay datadir+"))?;
    fsconfig_create(&overlay).map_err(os("creating the composefs mount"))?;
    let root = fsmount(
        &overlay,
        FsMountFlags::FSMOUNT_CLOEXEC,
        MountAttrFlags::MOUNT_ATTR_RDONLY,
    )
    .map_err(os("mounting composefs"))?;
    Ok(root)
}

/// Moves the pseudo-filesystems into the system, makes it `/`, and becomes
/// its init. The initramfs is left behind in memory; it is a few megabytes.
fn switch_root(init: &Path) -> Result<Infallible, BootError> {
    for target in ["/dev", "/proc", "/sys", "/run"] {
        let to = Path::new(SYSROOT).join(target.trim_start_matches('/'));
        mount_move(target, &to).map_err(os(format!("moving {target} into the system")))?;
    }
    std::env::set_current_dir(SYSROOT).map_err(io(format!("entering {SYSROOT}")))?;
    mount_move(".", "/").map_err(os("moving the system to /"))?;
    rustix::process::chroot(".").map_err(os("chroot"))?;
    std::env::set_current_dir("/").map_err(io("entering /"))?;
    say(&format!("hidestage: starting {}", init.display()));
    let error = Command::new(init).exec();
    Err(BootError::Exec(init.to_path_buf(), error))
}

/// The last resort. There is no shell in the initrd to offer, so: say what
/// failed, give a person time to read it, and reboot. The boot manager counts
/// that as a failed boot of this deployment.
pub fn emergency(message: &str) -> ! {
    say("");
    say("hidestage: this deployment cannot boot");
    for line in message.lines() {
        say(&format!("  {line}"));
    }
    say("hidestage: rebooting in 30 seconds");
    thread::sleep(Duration::from_secs(30));
    let _ = rustix::system::reboot(rustix::system::RebootCommand::Restart);
    // reboot(2) does not return when it works. If it did not, the kernel
    // will not let PID 1 exit quietly either: wait for a person.
    loop {
        thread::sleep(Duration::from_secs(3600));
    }
}

/// One line on the console. Not `eprintln!`, which panics when the write
/// fails: a console that cannot be written to is no reason not to boot.
pub fn say(line: &str) {
    let _ = std::io::stderr().write_all(format!("{line}\n").as_bytes());
}
