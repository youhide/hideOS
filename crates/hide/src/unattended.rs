//! What the installer and the program that runs its virtual machine say to
//! each other, one JSON object a line, on the virtio port named [`PORT`]:
//! hideCore makes the machine and its disk, has asked the person already,
//! and wants no questions on the machine's screen. See ARCHITECTURE.md,
//! "Installing from the host".
//!
//! Only the words and what is allowed; the port is the binary's.

use serde::{Deserialize, Serialize};

/// The port's name, versioned as hideOS's D-Bus names are.
pub const PORT: &str = "os.hide.Install1";
/// The longest line taken from the host.
pub const LONGEST: usize = 4096;

/// A disk, as the host is told of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Disk {
    pub path: String,
    pub bytes: u64,
    pub empty: bool,
}

/// What the installer says.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Say {
    /// The disks there are: the host may answer with a [`Request`] now.
    Asking {
        version: u32,
        edition: String,
        disks: Vec<Disk>,
    },
    /// No answer came, or this edition has questions only a person can
    /// answer: the screen asks, and the host's answer is no longer taken.
    Screen,
    /// Between 0 and 1.
    Installing {
        progress: f32,
    },
    /// Installed, and on the disk.
    Done,
    Failed {
        why: String,
    },
}

impl Say {
    /// The line for the port, its end included.
    pub fn line(&self) -> String {
        let mut line = serde_json::to_string(self).unwrap_or_default();
        line.push('\n');
        line
    }
}

/// What the host asks for. A field this does not know is an error, not a
/// wish passed over in silence.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub disk: String,
    pub encrypt: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    install: Request,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("the host's answer is not one this installer knows: {0}")]
    Unknown(String),
    #[error("there is no disk {0}")]
    NoDisk(String),
    #[error("{0} is not empty: only a person at the screen can have it erased")]
    NotEmpty(String),
}

/// The host's answer, if it may be done: only an empty disk is installed on
/// without a person who saw what it holds.
pub fn request(line: &str, disks: &[Disk]) -> Result<Request, Refused> {
    let Answer { install } =
        serde_json::from_str(line).map_err(|e| Refused::Unknown(e.to_string()))?;
    let disk = disks
        .iter()
        .find(|d| d.path == install.disk)
        .ok_or_else(|| Refused::NoDisk(install.disk.clone()))?;
    if !disk.empty {
        return Err(Refused::NotEmpty(install.disk));
    }
    Ok(install)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disks() -> Vec<Disk> {
        vec![
            Disk {
                path: "/dev/vda".into(),
                bytes: 64 << 30,
                empty: true,
            },
            Disk {
                path: "/dev/vdb".into(),
                bytes: 1 << 30,
                empty: false,
            },
        ]
    }

    #[test]
    fn the_lines_are_what_a_host_reads() {
        let asking = Say::Asking {
            version: 1,
            edition: "workstation".into(),
            disks: disks().into_iter().take(1).collect(),
        };
        assert_eq!(
            asking.line(),
            "{\"state\":\"asking\",\"version\":1,\"edition\":\"workstation\",\"disks\":\
             [{\"path\":\"/dev/vda\",\"bytes\":68719476736,\"empty\":true}]}\n"
        );
        assert_eq!(Say::Screen.line(), "{\"state\":\"screen\"}\n");
        assert_eq!(
            Say::Installing { progress: 0.5 }.line(),
            "{\"state\":\"installing\",\"progress\":0.5}\n"
        );
        assert_eq!(Say::Done.line(), "{\"state\":\"done\"}\n");
        // One line, whatever the error has in it.
        let failed = Say::Failed { why: "a\nb".into() }.line();
        assert_eq!(failed, "{\"state\":\"failed\",\"why\":\"a\\nb\"}\n");
    }

    #[test]
    fn an_empty_disk_is_installed_on() {
        assert_eq!(
            request(
                r#"{"install":{"disk":"/dev/vda","encrypt":true}}"#,
                &disks()
            ),
            Ok(Request {
                disk: "/dev/vda".into(),
                encrypt: true
            })
        );
    }

    #[test]
    fn nothing_else_is() {
        assert_eq!(
            request(
                r#"{"install":{"disk":"/dev/vdb","encrypt":true}}"#,
                &disks()
            ),
            Err(Refused::NotEmpty("/dev/vdb".into()))
        );
        assert_eq!(
            request(
                r#"{"install":{"disk":"/dev/vdc","encrypt":true}}"#,
                &disks()
            ),
            Err(Refused::NoDisk("/dev/vdc".into()))
        );
        for line in [
            "",
            "{}",
            // Whether to encrypt is said, not guessed.
            r#"{"install":{"disk":"/dev/vda"}}"#,
            r#"{"install":{"disk":"/dev/vda","encrypt":true,"user":"x"}}"#,
        ] {
            assert!(matches!(request(line, &disks()), Err(Refused::Unknown(_))));
        }
    }
}
