# hideOS

The operating system built around [COSMIC](https://system76.com/cosmic).
A Linux workstation OS, built from source, with
[oxinit](https://github.com/youhide/oxinit) as PID 1.

COSMIC is protected against crashing because it is written in Rust. hideOS
takes that from the desktop down to the boot: Rust underneath, a sealed system
that cannot be corrupted, and updates that roll themselves back when they fail.

**Pre-alpha.** hideOS builds itself from source, installs itself on a disk,
and boots it sealed — UEFI, hideBoot, a kernel image carrying the
system's digest, a read-only root checked by fs-verity — under oxinit, in
QEMU: Minimal to a shell, Workstation to the COSMIC desktop, with Flatpak
and Flathub, and `hide shell` for development tools in rootless Podman
containers. The Workstation comes with [hideTerm](https://youhide.github.io/hideTerm/)
as its terminal, [hideGit](https://youhide.github.io/hideGit/) and
[hideCore](https://youhide.github.io/hideCore/), which is Docker and Linux
machines without root. It installs from its own installer and sets itself up at the
first start as a Mac does — language, keyboard, Wi-Fi, time zone, the
account, the disk's passphrase and recovery key — enrolls its own Secure Boot
keys, opens an encrypted disk with the TPM, updates whole from
ghcr.io/youhide/hideos and rolls back by itself, with a hardware watchdog
for a boot that hangs. It installs beside Windows — on a disk of its own
or in the free space of Windows's, warning about BitLocker, keeping the
clock as Windows does — with a Startup Disk to restart in Windows, and
NVIDIA's driver comes as a signed system extension that each update brings
along. Not yet for daily use; see [ROADMAP.md](ROADMAP.md). To try it in a
virtual machine, x86_64 or ARM, there are
[installers to download](docs/wiki/Install-and-recover.md#in-a-virtual-machine).
Site and wiki: <https://youhide.github.io/hideOS/>.

![hideOS Workstation: the COSMIC desktop in hideOS's Dracula theme, its menu bar laid out like a Mac's, a terminal showing `hide status` — the running deployment, the disk, and updates from ghcr.io/youhide/hideos:workstation-edge](docs/images/workstation-desktop.png)

![Settings → System → Updates: updates from the edge channel with "Update now", the deployment that runs, and going back to the previous one](docs/images/workstation-updates.png)

![First-boot setup, full screen: Welcome to hideOS, choose your language](docs/images/workstation-setup.png)

![cosmic-greeter in Dracula's colours, asking for the password of hide](docs/images/workstation-greeter.png)

The desktop's default theme, and the terminal's colours, are
[Dracula](https://draculatheme.com)'s, by Zeno Rocha and contributors (MIT),
computed by COSMIC's own theme builder (`tools/cosmic-dracula`); Settings →
Appearance changes them.

![hideOS Minimal booted in QEMU: os-release, uname, oxctl list and the merged /usr layout on the console](docs/images/minimal-console.png)

That screenshot is not a mock-up: `cargo xtask screenshot` boots the image
hideforge built and types those commands at its console.

```bash
cargo xtask builder build   # the Linux build environment, once
cargo xtask image           # build hideOS Minimal from source
cargo xtask boot            # boot it in QEMU, from RAM
cargo xtask install         # install it on a disk image, as on a machine
cargo xtask boot --disk     # boot that disk through UEFI
cargo xtask seal-test       # try to break the seal, under Secure Boot
```

The Workstation is the same with `--edition workstation`; it boots only
from its disk, in a window, and the development disk's account is `hide`,
password `hide`. Its first build is most of a day on a 2018 laptop: LLVM,
Mesa and twenty COSMIC components.

The first `image` bootstraps a toolchain and the whole system from source,
about two hours on a 2018 laptop; after that, only what changed rebuilds.

## The idea

hideOS works like macOS, on Linux:

- **The system is sealed.** It is one signed, read-only image, verified on every
  read. Nothing — root included — can change it.
- **Updates replace the whole image.** The old one stays on disk. If the new one
  does not boot, the machine goes back by itself.
- **Your things live elsewhere.** `/home`, settings and data are never touched by
  an update. Applications come from Flatpak, development tools from containers.

Two editions, from the same tree: **Minimal**, a terminal and nothing else,
and **Workstation**, which is Minimal with the COSMIC desktop on top.
Switching between them is an update, not a reinstall.

Under that: Rust wherever this project writes code, the COSMIC desktop, glibc,
btrfs on LUKS2 with TPM2 unlock, x86_64 and aarch64, AMD, Intel and NVIDIA
graphics.

```mermaid
flowchart LR
    FW[UEFI] --> UKI[signed kernel image]
    UKI --> HS[hidestage: verify + unlock]
    HS --> OX[oxinit]
    OX --> DE[COSMIC]
```

## Read next

- [ARCHITECTURE.md](ARCHITECTURE.md) — how it is built and why.
- [ROADMAP.md](ROADMAP.md) — what exists and what comes next.
- [The wiki](https://youhide.github.io/hideOS/wiki/) — building, testing,
  and how each part works, kept with the code in `docs/wiki/`.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
