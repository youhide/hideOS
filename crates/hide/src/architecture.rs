//! Which images are for this machine's processor. The registry has a tag
//! for each architecture (`channel`), but `hide update --image` takes any
//! image: one built for another processor is refused before it is fetched,
//! by what its configuration says, and before anything commits, by its
//! kernel. Installed, it would be three boots the firmware refuses, and
//! then the way back.

/// This machine's architecture, as Rust and hideforge write it.
pub const THIS: &str = std::env::consts::ARCH;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("this image is for {image}, and this machine is {machine}")]
pub struct OtherArchitecture {
    pub image: String,
    pub machine: String,
}

/// Checks an OCI image configuration's `architecture` against `machine`.
/// A configuration without one passes: its kernel is asked later.
pub fn check_config(config: &str, machine: &str) -> Result<(), OtherArchitecture> {
    let config: serde_json::Value = serde_json::from_str(config).unwrap_or_default();
    match config.get("architecture").and_then(|a| a.as_str()) {
        Some(named) => check(from_oci(named), machine),
        None => Ok(()),
    }
}

/// Checks the machine a kernel image — a PE file — was made for. What is
/// no PE file passes: it is not for this to say what else is wrong with it.
pub fn check_kernel(pe: &[u8], machine: &str) -> Result<(), OtherArchitecture> {
    match pe_machine(pe) {
        Some(0x8664) => check("x86_64", machine),
        Some(0xaa64) => check("aarch64", machine),
        Some(other) => check(&format!("PE machine {other:#06x}"), machine),
        None => Ok(()),
    }
}

/// OCI names architectures as Go does.
fn from_oci(name: &str) -> &str {
    match name {
        "amd64" => "x86_64",
        "arm64" => "aarch64",
        other => other,
    }
}

fn check(image: &str, machine: &str) -> Result<(), OtherArchitecture> {
    if image == machine {
        return Ok(());
    }
    Err(OtherArchitecture {
        image: image.to_owned(),
        machine: machine.to_owned(),
    })
}

/// The PE header's machine: at 0x3c the header's offset, and there `PE\0\0`
/// with the machine right after it.
fn pe_machine(pe: &[u8]) -> Option<u16> {
    let at: [u8; 4] = pe.get(0x3c..0x40)?.try_into().ok()?;
    let at = usize::try_from(u32::from_le_bytes(at)).ok()?;
    let header = pe.get(at..at.checked_add(6)?)?;
    let machine = header.strip_prefix(b"PE\0\0")?;
    Some(u16::from_le_bytes(machine.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pe(machine: u16) -> Vec<u8> {
        let mut file = vec![0u8; 0x40];
        file[0x3c] = 0x40;
        file.extend_from_slice(b"PE\0\0");
        file.extend_from_slice(&machine.to_le_bytes());
        file
    }

    #[test]
    fn a_kernel_for_the_other_processor_is_refused() {
        assert_eq!(check_kernel(&pe(0x8664), "x86_64"), Ok(()));
        assert_eq!(check_kernel(&pe(0xaa64), "aarch64"), Ok(()));
        assert_eq!(
            check_kernel(&pe(0x8664), "aarch64")
                .unwrap_err()
                .to_string(),
            "this image is for x86_64, and this machine is aarch64"
        );
        assert!(check_kernel(&pe(0x014c), "x86_64").is_err());
        assert_eq!(check_kernel(b"MZ", "x86_64"), Ok(()));
        assert_eq!(check_kernel(&[0xff; 0x40], "x86_64"), Ok(()));
    }

    #[test]
    fn so_is_an_image_that_says_so_itself() {
        let arm = r#"{"architecture":"arm64","os":"linux"}"#;
        assert_eq!(check_config(arm, "aarch64"), Ok(()));
        assert!(check_config(arm, "x86_64").is_err());
        assert!(check_config(r#"{"architecture":"amd64"}"#, "aarch64").is_err());
        assert_eq!(check_config("{}", "aarch64"), Ok(()));
        assert_eq!(check_config("not json", "aarch64"), Ok(()));
    }
}
