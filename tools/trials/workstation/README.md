# Trials in the Workstation

What a person would try by hand after logging in, for a build
`cargo xtask desktop-test --keep` has passed. They pull images from the
network and take minutes, so they are no part of that test.

Start `cargo xtask desktop-shell`, and once it says it is logged in, move
each file into `target/images/workstation-ARCH/desktop-shell/in` in turn; what it
printed appears in `out`. Move, not copy: a half-written file would be run.
No account in here is real: the registry and its password are made here.

| Step | What it is for |
|---|---|
| `01-keyring.person` | hideCore's set-up, then a login, push and pull with the password in the keyring and not in Docker's file |
| `02-machine.person` | A Linux machine, with the IDs `hide setup` gave and nothing asked; hideCore's daemon killed, and back with its containers |
| a file `poweroff`, then `desktop-shell` again | A real restart and a new login |
| `03-after-restart.person` | The password outlived the restart; with the keyring locked, a public image is still pulled, and a login asks |
| a file `screenshot`, at once | Whether COSMIC asks for the keyring's password |
| `04-end.person` | How that login ended with nobody answering. With no window that asks, hideCore waits a minute, says how to unlock it, and refuses |
| `poweroff`, `desktop-shell` | |
| `05-logout.person` | After a logout the pull is refused |
| `06-lock.person`, then `screenshot` | The screen locks by the command and by itself, and stays locked: the picture has to ask for the password |
