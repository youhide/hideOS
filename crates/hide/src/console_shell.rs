//! `hide console`: the shell on the console, which oxinit keeps running.
//! It is root's, and asks for no password.

use std::convert::Infallible;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result};

/// The desktop's target: where it is installed, a person signs in on the
/// screen.
const GRAPHICAL: &str = "/usr/lib/oxinit/units/graphical.toml";

/// Becomes the shell — or, where the console is the screen and the edition
/// has a login screen, does nothing for as long as it runs. The shell would
/// be on the login screen's own terminal: in front of whoever is at the
/// machine in the seconds before the login screen is up, on a disk the TPM
/// has already opened. A serial console, a virtual machine's console and
/// Minimal, which has no other way in, keep it.
pub fn run() -> Result<Infallible> {
    let stat = rustix::fs::fstat(rustix::stdio::stdin()).context("the console")?;
    let active = std::fs::read_to_string("/sys/class/tty/console/active").unwrap_or_default();
    let screen = hide::console::is_screen(
        rustix::fs::major(stat.st_rdev),
        rustix::fs::minor(stat.st_rdev),
        &active,
    );
    if screen && Path::new(GRAPHICAL).exists() {
        // Running, not gone: multi-user requires the console.
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }
    Err(Command::new("/usr/bin/zsh").arg("-l").exec()).context("running zsh")
}
