//! The screen as the console of what runs from memory — the installer and
//! the recovery system — on a machine without the console the kernel was
//! told of. hidestage does the same for the system on a disk, and neither
//! of these passes through it.

use rustix::fs::{Mode, OFlags};

const SCREEN: &str = "/dev/tty1";

/// Puts the screen in the place of a console that cannot be written to.
///
/// `console=ttyS0` names a serial port whether or not the machine has one:
/// `/dev/console` opens, and every write to it fails. The questions would
/// be asked of nobody, and the first `println!` would panic, which in PID 1
/// is the end of the kernel too. What fails here is left as it was.
pub fn use_it_without_a_console() {
    // An empty line, because only a write tells.
    if rustix::io::write(rustix::stdio::stdout(), b"\n") != Err(rustix::io::Errno::IO) {
        return;
    }
    let Ok(screen) = rustix::fs::open(SCREEN, OFlags::RDWR | OFlags::NOCTTY, Mode::empty()) else {
        return;
    };
    if rustix::io::write(&screen, b"\n").is_err() {
        return;
    }
    // Over the node as well: the recovery system's shell opens it by name.
    let _ = rustix::mount::mount_bind(SCREEN, "/dev/console");
    let _ = rustix::stdio::dup2_stdin(&screen);
    let _ = rustix::stdio::dup2_stdout(&screen);
    let _ = rustix::stdio::dup2_stderr(&screen);
}
