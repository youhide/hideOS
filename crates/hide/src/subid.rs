//! Subordinate user and group IDs: the ranges `/etc/subuid` and
//! `/etc/subgid` give each person, which rootless containers map their
//! users into — `hide shell` cannot start without one. `hide setup` gives a
//! range at every boot to each person who has none, so that an account
//! made anywhere — the installer, Settings — has one by its next login.
//!
//! The range holds more than containers need. hideCore's Linux machines
//! have 65,536 IDs each, on top of its containers', and elsewhere it has the
//! person run `usermod` as root for them. hideOS has no `usermod`: accounts
//! are hide's, and so are their IDs, so they are there from the start.

use std::ops::RangeInclusive;

/// The first ID a range may start at: useradd's.
pub const START: u32 = 100_000;
/// What a distribution in a container, or in a machine, expects to have.
/// It was also all that hideOS gave a person at first.
pub const BLOCK: u32 = 65_536;
/// A block for containers and one for each of 64 machines, which is what
/// hideCore asks for.
pub const COUNT: u32 = 65 * BLOCK;
/// The user IDs of people, as opposed to system users and `nobody`.
pub const PEOPLE: RangeInclusive<u32> = 1000..=59_999;

/// The lines to append to `subid` — the contents of `/etc/subuid` or
/// `/etc/subgid` — so that every person in `passwd` has `COUNT` IDs. Each
/// new range is the first at or above `START`, in steps of `BLOCK`, that
/// overlaps none already there.
///
/// Who has a single range of one `BLOCK` gets the rest as a second one, and
/// what is on their disk keeps its IDs: the first range stays, and stays
/// first. Any other range was set by hand and is the machine's own.
pub fn additions(passwd: &str, subid: &str) -> String {
    let mut taken: Vec<(u64, u64)> = Vec::new();
    let mut given: Vec<(&str, u64)> = Vec::new();
    for line in subid.lines() {
        let mut fields = line.trim().split(':');
        let (Some(name), Some(start), Some(count)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if let (Ok(start), Ok(count)) = (start.parse::<u64>(), count.parse::<u64>()) {
            taken.push((start, start.saturating_add(count)));
            given.push((name, count));
        }
    }
    let mut out = String::new();
    for line in passwd.lines() {
        let mut fields = line.split(':');
        let (Some(name), Some(uid)) = (fields.next(), fields.nth(1)) else {
            continue;
        };
        let Ok(uid) = uid.parse::<u32>() else {
            continue;
        };
        if !PEOPLE.contains(&uid) {
            continue;
        }
        // By name or by number: newuidmap takes either.
        let number = uid.to_string();
        let mut theirs = given
            .iter()
            .filter(|(whose, _)| *whose == name || *whose == number)
            .map(|&(_, count)| count);
        let size = match (theirs.next(), theirs.next()) {
            (None, _) => u64::from(COUNT),
            (Some(count), None) if count == u64::from(BLOCK) => u64::from(COUNT - BLOCK),
            _ => continue,
        };
        let mut start = u64::from(START);
        while taken.iter().any(|&(a, b)| start < b && a < start + size) {
            start += u64::from(BLOCK);
        }
        // The last 32-bit ID is no ID: it means "none" to the kernel.
        if start + size > u64::from(u32::MAX) {
            continue;
        }
        taken.push((start, start + size));
        out.push_str(&format!("{name}:{start}:{size}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0::/root:/usr/bin/zsh\n\
                          polkitd:x:102:102::/:/usr/bin/nologin\n\
                          youri:x:1000:1000::/home/youri:/usr/bin/zsh\n\
                          ana:x:1001:1001::/home/ana:/usr/bin/zsh\n\
                          nobody:x:65534:65534::/:/usr/bin/nologin\n";

    #[test]
    fn each_person_gets_a_range_in_turn() {
        assert_eq!(
            additions(PASSWD, ""),
            "youri:100000:4259840\nana:4359840:4259840\n"
        );
    }

    #[test]
    fn a_range_set_by_hand_stays_and_the_rest_avoid_it() {
        let subid = "youri:100000:200000\n";
        assert_eq!(additions(PASSWD, subid), "ana:362144:4259840\n");
        // By number too, and small.
        let subid = "1000:100000:1000\n";
        assert_eq!(additions(PASSWD, subid), "ana:165536:4259840\n");
        let subid = "other:150000:10\n";
        assert_eq!(
            additions(PASSWD, subid),
            "youri:165536:4259840\nana:4425376:4259840\n"
        );
    }

    #[test]
    fn who_has_the_one_block_of_before_gets_the_rest_beside_it() {
        let before = "youri:100000:65536\nana:165536:65536\n";
        let added = additions(PASSWD, before);
        assert_eq!(added, "youri:231072:4194304\nana:4425376:4194304\n");
        // Once: with it there is nothing more to give.
        assert_eq!(additions(PASSWD, &format!("{before}{added}")), "");
    }

    #[test]
    fn nothing_to_add_when_everyone_has_one() {
        let subid = additions(PASSWD, "");
        assert_eq!(additions(PASSWD, &subid), "");
    }

    #[test]
    fn no_range_goes_past_the_last_id() {
        let subid = "other:100000:4294000000\n";
        assert_eq!(additions(PASSWD, subid), "");
    }
}
