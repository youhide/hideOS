//! A session's place in the cgroup hierarchy, and what of it is its user's.
//!
//! ```text
//! hidelogin.slice/            the controllers oxinit hands down, handed on
//!   session-ID/               the user's; no process of its own
//!     leader/                 the leader, and what it starts
//!     user-manager/           `oxinit --user`, which start-cosmic puts here
//! ```
//!
//! The leader is in a leaf because a cgroup that holds processes cannot hand
//! controllers to its children: with it in the session's own, no service of
//! the person's could have a memory limit, and `oxinit --user`, refused the
//! controllers it saw, would run without cgroups at all.

use std::fs;
use std::io;
use std::os::unix::fs::chown;
use std::path::Path;

/// The leaf the session's leader starts in.
const LEADER: &str = "leader";

/// Hands every controller `dir` has to its children. One at a time: a
/// controller the kernel refuses here does not take the others with it.
/// Not an error either way — a session without limits is still a session.
fn hand_down(dir: &Path) {
    let controllers = fs::read_to_string(dir.join("cgroup.controllers")).unwrap_or_default();
    for controller in controllers.split_whitespace() {
        if let Err(error) = fs::write(dir.join("cgroup.subtree_control"), format!("+{controller}"))
        {
            eprintln!(
                "hidelogin: {}: handing down {controller}: {error}",
                dir.display()
            );
        }
    }
}

/// The cgroup every session is under.
pub fn make_slice(slice: &Path) -> io::Result<()> {
    fs::create_dir_all(slice)?;
    hand_down(slice);
    Ok(())
}

/// Makes a session's cgroup, moves its leader into the leaf, and gives both
/// to the user as cgroup v2 delegates: the directory and the files that move
/// processes and enable controllers, not the ones that hold limits, which
/// stay the system's.
pub fn open(session: &Path, leader: u32, uid: u32, gid: u32) -> io::Result<()> {
    let leaf = session.join(LEADER);
    fs::create_dir_all(&leaf)?;
    hand_down(session);
    fs::write(leaf.join("cgroup.procs"), leader.to_string())?;
    for dir in [session, &leaf] {
        chown(dir, Some(uid), Some(gid))?;
        for file in ["cgroup.procs", "cgroup.threads", "cgroup.subtree_control"] {
            // Older kernels lack one or another.
            let _ = chown(dir.join(file), Some(uid), Some(gid));
        }
    }
    Ok(())
}

/// Removes a session's cgroup and those the person's services left in it.
/// One that still holds a process stays, and so does what it is in.
pub fn remove(session: &Path) {
    if let Ok(entries) = fs::read_dir(session) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove(&entry.path());
            }
        }
    }
    let _ = fs::remove_dir(session);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    /// A directory that stands in for a cgroup: the kernel would make the
    /// files itself.
    fn stand_in(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hidelogin-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("cgroup.controllers"), "memory pids\n").unwrap();
        dir
    }

    #[test]
    fn the_leader_goes_to_a_leaf_and_the_session_hands_controllers_down() {
        let session = stand_in("open");
        let own = fs::metadata(&session).unwrap();
        open(&session, 42, own.uid(), own.gid()).unwrap();
        assert_eq!(
            fs::read_to_string(session.join("leader/cgroup.procs")).unwrap(),
            "42"
        );
        // A process here would keep the controllers from the children.
        assert!(!session.join("cgroup.procs").exists());
        // The last one written; a real cgroup adds them up.
        assert_eq!(
            fs::read_to_string(session.join("cgroup.subtree_control")).unwrap(),
            "+pids"
        );
        fs::remove_dir_all(session).unwrap();
    }

    #[test]
    fn a_session_goes_with_the_cgroups_left_in_it() {
        let session = std::env::temp_dir().join(format!("hidelogin-gone-{}", std::process::id()));
        fs::create_dir_all(session.join("user-manager/oxinit.slice/a.service")).unwrap();
        fs::create_dir_all(session.join("leader")).unwrap();
        remove(&session);
        assert!(!session.exists());
    }
}
