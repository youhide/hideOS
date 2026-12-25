//! The installer's end of the virtio port `hide::unattended` describes.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use hide::unattended::{LONGEST, PORT, Say};

/// How long the kernel is given to find the ports of a virtio console it
/// has: it asks the host for them after the device is there.
const FIND: Duration = Duration::from_secs(2);
/// How long the host has to answer before the screen asks.
const ANSWER: Duration = Duration::from_secs(10);
/// How long a line waits for a host that does not read. An install does
/// not stop for one.
const TELL: Duration = Duration::from_secs(3);
const PAUSE: Duration = Duration::from_millis(50);

pub struct Host {
    port: fs::File,
    /// The last progress told, in hundredths.
    told: u32,
}

impl Host {
    /// The port, where the machine has it. No computer does, and one
    /// without a virtio console is not waited on.
    pub fn find() -> Option<Host> {
        let started = Instant::now();
        loop {
            if let Some(path) = port() {
                // Not blocking: a port whose host is not there would hold
                // every write.
                return fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
                    .open(path)
                    .ok()
                    .map(|port| Host { port, told: 0 });
            }
            if !has_virtio_console() || started.elapsed() > FIND {
                return None;
            }
            sleep(PAUSE);
        }
    }

    /// Asks, and returns the host's line; none when it says nothing in time.
    pub fn ask(&mut self, asking: &Say) -> Option<String> {
        let started = Instant::now();
        self.write(asking, ANSWER);
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        while started.elapsed() < ANSWER {
            match self.port.read(&mut byte) {
                Ok(1) if byte == *b"\n" => {
                    return Some(String::from_utf8_lossy(&line).into_owned());
                }
                Ok(1) if line.len() < LONGEST => line.extend(byte),
                // Longer than any answer there is: not one.
                Ok(1) => return Some(String::new()),
                // Nothing yet, or no host at the other end yet.
                _ => sleep(PAUSE),
            }
        }
        None
    }

    pub fn tell(&mut self, say: &Say) {
        self.write(say, TELL);
    }

    /// How far the install is, told once for each hundredth.
    pub fn progress(&mut self, progress: f32) {
        let hundredths = (progress.clamp(0.0, 1.0) * 100.0) as u32;
        if hundredths > self.told {
            self.told = hundredths;
            self.write(
                &Say::Installing {
                    progress: hundredths as f32 / 100.0,
                },
                Duration::ZERO,
            );
        }
    }

    /// One line in one write, which the port passes on whole or not at all.
    fn write(&mut self, say: &Say, patience: Duration) {
        let started = Instant::now();
        let line = say.line();
        loop {
            match self.port.write(line.as_bytes()) {
                Err(e) if e.kind() == ErrorKind::WouldBlock && started.elapsed() < patience => {
                    sleep(PAUSE);
                }
                // Told, or not to be told: the install goes on either way.
                _ => return,
            }
        }
    }
}

/// The port by its name. There is no udev here to make /dev/virtio-ports.
fn port() -> Option<PathBuf> {
    fs::read_dir("/sys/class/virtio-ports")
        .ok()?
        .flatten()
        .find(|entry| {
            fs::read_to_string(entry.path().join("name")).is_ok_and(|name| name.trim() == PORT)
        })
        .map(|entry| PathBuf::from("/dev").join(entry.file_name()))
}

fn has_virtio_console() -> bool {
    fs::read_dir("/sys/bus/virtio/drivers/virtio_console").is_ok_and(|entries| {
        entries
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("virtio"))
    })
}
