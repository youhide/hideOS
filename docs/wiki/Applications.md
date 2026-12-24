# Applications

The image is the system's; people do not install into it. Graphical
applications come from Flatpak, and command-line and development tools are
meant to live in containers. Three applications are in the image itself:
hideTerm, hideGit and hideCore. See
[ARCHITECTURE.md, "Applications and development"](../../ARCHITECTURE.md#applications-and-development).

Everything on this page is in hideOS **Workstation** only. The recipes are
in [recipes/system/apps](../../recipes/system/apps); ROADMAP H5 tracks what
is done.

## hideTerm, hideGit and hideCore

From [recipes/system/hide](../../recipes/system/hide), each from its own
project's release, compiled here without X11 and updated with the image. When
one says that a newer version is out, it comes with a later hideOS.

- **[hideTerm](https://youhide.github.io/hideTerm/)** is the terminal,
  also for "Open in Terminal". `cosmic-term` is not in the image.
- **[hideGit](https://youhide.github.io/hideGit/)**, with `git` and the ssh
  client it runs. Its GitHub token goes into the keyring.
- **[hideCore](https://youhide.github.io/hideCore/)** is Docker and Linux
  machines for a person, without root. Its daemon is a unit of the person's
  oxinit, starts with the session and is started again if it ends. The system
  its containers run in comes with it, from its release. `hide shell` does not
  use it.

What hideOS does for hideCore:

- **User IDs for its machines.** `hide setup` gives every person 65 blocks of
  65,536 in `/etc/subuid` and `/etc/subgid` at boot, enough for 64 machines,
  so `hidecore machine create` asks nothing. A range set by hand stays.
- **Docker's passwords in the keyring.** `hidecore set-up` has Docker keep them
  in oo7, which opens with the login. With the keyring locked a login to a
  registry is refused: hideOS has no window yet that asks for its password,
  and logging in again opens it.
- **Many connections.** oxinit lets a program open 524,288 files. With the
  kernel's 4,096 a published port died at about 700 connections at once.

`cargo xtask desktop-test` opens the three and runs a container with the
network. The rest is in
[tools/trials/workstation](../../tools/trials/workstation/README.md).

## Flatpak

[flatpak.toml](../../recipes/system/apps/flatpak.toml), Flatpak 1.18.

- **One system-wide installation**, in `/var/lib/flatpak` on `@var`, which
  members of `wheel` may change without a password (Flatpak's own polkit
  rules), through `flatpak-system-helper` on the system bus.
- **Flathub is preconfigured with nothing in `/etc`.** The recipe installs
  `flathub.flatpakrepo` into `/usr/share/flatpak/remotes.d`, and Flatpak
  applies every file there, with its GPG key, to the system installation
  the first time it opens it.
- **Sandboxes** are the system's bubblewrap and xdg-dbus-proxy, with
  Wayland's security-context protocol, which COSMIC supports. bubblewrap is
  not setuid: it uses unprivileged user namespaces, so the kernel has
  `CONFIG_USER_NS`.
- Applications are kept in libostree's content-addressed store; ostree is
  built only for that, with nothing for booting an ostree system.
- What a system without systemd does not use — Flatpak's systemd units, its
  environment generators, the `profile.d` script — is left out; the COSMIC
  session puts the exported applications in `XDG_DATA_DIRS` itself.

`cargo xtask desktop-test` checks that Flathub is configured, that its
signed summary downloads and verifies, and that bubblewrap makes a sandbox
for an unprivileged user. It does not install an application. See
[[Testing]].

### The launch helper

`flatpak-system-helper` is started on demand by dbus-daemon's setuid launch
helper, which hideOS installs `4755` rather than upstream's `4750
root:messagebus`. Why is in [[Development notes#the-dbus-launch-helper-is-4755]].

## The portals

How a sandboxed application opens a file, takes a screenshot, shares the
screen or sends a notification: by asking the desktop, over D-Bus, instead
of reaching around its sandbox.

- [xdg-desktop-portal](../../recipes/system/apps/xdg-desktop-portal.toml)
  1.22: the desktop-neutral half and the document portal, D-Bus activated
  on the session bus. Icons and sounds that applications hand it are checked
  in bubblewrap before they are shown or played. Built without geoclue and
  gudev, so there is no location or USB portal.
- [xdg-desktop-portal-cosmic](../../recipes/system/apps/xdg-desktop-portal-cosmic.toml)
  (COSMIC epoch 1.9): COSMIC's dialogs — the file chooser, screenshots,
  screen casting through PipeWire, and the settings applications read their
  theme from. xdg-desktop-portal picks it from `cosmic-portals.conf` when
  `XDG_CURRENT_DESKTOP` is `COSMIC`. Built without its systemd feature,
  whose only use is logging to journald; it logs to stderr.

## `hide shell`

Where compilers, language toolchains and package managers go: the image has
none, by design. [crates/hide/src/shell.rs](../../crates/hide/src/shell.rs)
runs rootless Podman as the person, toolbox-style.

```sh
hide shell                  # the container named `default`, made the first time
hide shell NAME             # another one
hide shell --remove NAME
```

The container shares the person's home, display, sound and session bus, the
host's network and `/dev/dri`, and keeps what is installed in it until it is
removed. Its image is `image =` in `/usr/lib/hide/shell.conf`, overridden in
`/etc/hide/shell.conf`. `sudo` in it asks for no password, and is root in the
container only. `desktop-test` enters one; see [[Testing]].
