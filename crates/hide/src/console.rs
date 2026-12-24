//! Which device the console is. Policy only: what `hide console` decides
//! by, testable anywhere.

/// Whether the console is the screen — one of the kernel's virtual
/// terminals — rather than a serial port or a virtual machine's.
///
/// `major` and `minor` are standard input's device, and `active` is
/// /sys/class/tty/console/active: every console, `/dev/console` last. A
/// descriptor on /dev/console has that node's own number, 5:1, and only
/// `active` says what is behind it; one on the terminal itself, which is
/// what hidestage gives when the kernel's console is not there, says so.
pub fn is_screen(major: u32, minor: u32, active: &str) -> bool {
    match (major, minor) {
        // Virtual terminals are 4:0 to 4:63; serial ports follow, at 4:64.
        (4, minor) => minor < 64,
        (5, 1) => active
            .split_whitespace()
            .next_back()
            .and_then(|name| name.strip_prefix("tty"))
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::is_screen;

    #[test]
    fn a_virtual_terminal_is_the_screen() {
        // hidestage's: the terminal itself, whatever the kernel chose.
        assert!(is_screen(4, 1, "tty0 ttyS0\n"));
        assert!(is_screen(5, 1, "ttyS0 tty0\n"));
    }

    #[test]
    fn a_serial_port_or_a_virtual_machines_console_is_not() {
        assert!(!is_screen(4, 64, "tty0 ttyS0\n"));
        assert!(!is_screen(5, 1, "tty0 ttyS0\n"));
        assert!(!is_screen(5, 1, "tty0 ttyAMA0\n"));
        assert!(!is_screen(5, 1, "tty0 hvc0\n"));
        assert!(!is_screen(5, 1, ""));
        // Not a terminal at all: a pipe, /dev/null.
        assert!(!is_screen(1, 3, "tty0\n"));
    }
}
