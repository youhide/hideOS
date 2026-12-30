# Install and recover

How hideOS gets onto a disk, how it is reinstalled without losing `/home`,
and what is left when nothing on the disk starts. The design is
[ARCHITECTURE.md, "The installer medium"](../../ARCHITECTURE.md#the-installer-medium)
and ["Recovery"](../../ARCHITECTURE.md#recovery). All of it is exercised by
`cargo xtask installer-test`; see [[Testing]].

## In a virtual machine

The Workstation's installer is a download, from the edge channel:
[installer-workstation-x86_64-vm.img.zst](https://github.com/youhide/hideOS/releases/tag/installer-edge-140)
for x86_64, and
[installer-workstation-aarch64-vm.img.zst](https://github.com/youhide/hideOS/releases/tag/installer-edge-168)
for ARM, Apple silicon included. The rest of this is the x86_64 one; the
other wants the same, as [below](#on-arm).
It wants UEFI with Secure Boot off, 4 GiB of memory, and an empty
disk of 32 GB or more **before** it on the virtio bus. With QEMU and OVMF,
as Debian and Ubuntu install them:

```sh
zstd -d installer-workstation-x86_64-vm.img.zst
qemu-img create -f qcow2 hideos.qcow2 64G
cp /usr/share/OVMF/OVMF_VARS_4M.fd hideos.vars

qemu-system-x86_64 -M q35 -accel kvm -cpu host -smp 4 -m 4G \
    -drive if=pflash,format=raw,unit=0,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,unit=1,file=hideos.vars \
    -drive if=virtio,format=qcow2,file=hideos.qcow2 \
    -drive if=virtio,format=raw,readonly=on,file=installer-workstation-x86_64-vm.img \
    -vga none -device virtio-vga -device qemu-xhci -device usb-kbd -device usb-tablet \
    -nic user,model=virtio-net-pci -serial none
```

Enter takes what it offers, and it turns the machine off when it is done.
The same command without the installer's line starts hideOS at its
first-boot setup.

- `-serial none` is there for a reason: the images published today give a
  root shell, with no password, to whoever has the machine's serial port.
- Nothing signs the file yet. What is published beside it, the
  [manifest](https://youhide.github.io/hideOS/installer/edge/workstation-x86_64.json),
  has its sizes and SHA-256: that says the download is complete, not who
  made it.
- NVIDIA's driver is not in it.

### On ARM

The virtual machine is QEMU's `virt`, with the firmware Debian and Ubuntu
have in `qemu-efi-aarch64`. On a Mac `-accel hvf` takes the place of
`-accel kvm`.

```sh
zstd -d installer-workstation-aarch64-vm.img.zst
qemu-img create -f qcow2 hideos.qcow2 64G
cp /usr/share/AAVMF/AAVMF_VARS.fd hideos.vars

qemu-system-aarch64 -M virt -accel kvm -cpu host -smp 4 -m 4G \
    -drive if=pflash,format=raw,unit=0,readonly=on,file=/usr/share/AAVMF/AAVMF_CODE.fd \
    -drive if=pflash,format=raw,unit=1,file=hideos.vars \
    -device virtio-blk-pci,drive=disk -drive if=none,id=disk,format=qcow2,file=hideos.qcow2 \
    -device virtio-blk-pci,drive=medium \
    -drive if=none,id=medium,format=raw,readonly=on,file=installer-workstation-aarch64-vm.img \
    -device virtio-gpu-pci -device qemu-xhci -device usb-kbd -device usb-tablet \
    -nic user,model=virtio-net-pci -serial none
```

There is no Secure Boot and no NVIDIA driver on ARM. Its
[manifest](https://youhide.github.io/hideOS/installer/edge/workstation-aarch64.json)
is beside the other.

## The installer medium

```sh
cargo xtask installer                        # Minimal
cargo xtask installer --edition workstation
```

Writes `target/images/installer-EDITION-ARCH.img`, a whole-disk image for a
USB stick rather than an ISO:

| Partition | Contents |
|---|---|
| `hideos-installer` (ESP) | hideBoot as `EFI/BOOT/BOOTX64.EFI`; the installer's UKI in `EFI/Linux`; the recovery system the installer will copy to the disk it installs |
| `hideos-payload` | The edition's `payload.tar`, written raw |

The payload is raw because a tar archive reads the same from a block
device as from a file, and a file on FAT could not be over 4 GiB.

The installer's UKI is Minimal's kernel with Minimal's whole root as a
zstd-compressed initramfs, starting `hide installer` as its init. The
installer is always Minimal's, whichever edition it installs.

### Before booting it: Secure Boot

hideBoot and the installer are signed with hideOS's own keys, not
Microsoft's, so a PC with Secure Boot on and its factory keys refuses them
before anything of hideOS appears; the firmware's own message ("Secure
Boot Violation", "Invalid signature detected") is all there is. In the
firmware's setup, before booting the stick, either:

- **put Secure Boot in setup mode** — "Clear Secure Boot keys", "Delete
  all Secure Boot variables", or the key management's "Reset to Setup
  Mode" — and leave it on: the installer enrolls hideOS's keys with
  Microsoft's beside them, so Windows, and a discrete GPU's firmware,
  keep starting; or
- **turn Secure Boot off**, install, and enroll later with
  `hide secureboot enroll` after putting the firmware in setup mode.

With BitLocker on a Windows beside it, Windows asks once for its recovery
key after the keys change: have it at hand. ARCHITECTURE, "Secure Boot
with hideOS's own keys", has the reasons; a Microsoft-signed shim, for
firmware that cannot be put in setup mode, may come later.

## The installer

[crates/hide/src/installer.rs](../../crates/hide/src/installer.rs). On the
console it asks:

1. which disk, from a numbered list; Enter takes the only disk, or the only
   empty one;
2. `erase` typed out to confirm, or only Enter when the disk is empty;
3. whether to encrypt it.

A disk is empty when it has a GPT without partitions, or no GPT and nothing
but zeros in its first and last MiB. An old partition table or a file system
on the whole disk is "data of an unknown kind", and takes the word.

When it is done, or has failed, it waits for Enter and turns the machine
off. The console is the screen on a machine without a serial port, whatever
the kernel's command line says.

That is all for the Workstation, as for a Mac: the rest is the first
start's. The installer writes the disk, and an encrypted one gets a random
setup key, kept on the ESP until setup replaces it — hidestage opens the
disk with it, asking nothing. Minimal, which has no screen to set itself up
on, asks for a passphrase, twice, and the first account's login name and
password, and shows the recovery key once.

It installs with the same code as `hide install` (the code `cargo xtask
install` runs to make development disks). See [[Disk and encryption]].

## From the program that runs a virtual machine

With a virtio serial port named `os.hide.Install1`, the installer takes the
disk and whether to encrypt it from the program that made the machine, tells
it how far it is and how it ended, and turns the machine off. The lines are
in [ARCHITECTURE.md, "Installing from the host"](../../ARCHITECTURE.md#installing-from-the-host).
In QEMU:

```sh
-device virtio-serial-pci \
-chardev socket,id=host,path=install.sock,server=on,wait=off \
-device virtserialport,chardev=host,name=os.hide.Install1
```

`cargo xtask installer --edition workstation --no-extensions` writes the
medium for it, `installer-workstation-x86_64-vm.img`: the same images without
NVIDIA's driver.

## Beside Windows

As Boot Camp Assistant does (ARCHITECTURE.md, "Beside Windows"). The
installer lists each disk with what it holds — `Windows`, `Windows,
BitLocker on`, `Windows data`, `hideOS`, `empty` — read from the partition
types and the NTFS boot sectors
([crates/hide/src/disks.rs](../../crates/hide/src/disks.rs)).

- **A disk of its own** is erased and installed on, as above. Windows on
  another disk is left alone.
- **A disk with Windows** offers its largest free space when it is large
  enough — the system twice over, a swap file as large as memory, and
  16 GiB — and installs there with an ESP of its own, adding partitions to
  the table and changing none (`hide install --beside`). When there is
  not enough, the installer says how to make room — Disk Management,
  Shrink Volume, in Windows — and stops; erasing the disk, Windows
  included, takes typing `windows`. A hideOS installed beside Windows
  before is replaced in place, its partitions only.
- **The firmware's boot order**: every install writes a `Boot####` entry,
  "hideOS", for hideBoot on its ESP, and puts it first, reusing the one an
  earlier install made ([crates/hide/src/bootentry.rs](../../crates/hide/src/bootentry.rs)).
  Without it a PC keeps starting Windows Boot Manager.
- **BitLocker**: with a BitLocker volume on any disk, before Secure Boot's
  keys change, the installer says that Windows will ask once for its
  recovery key, and offers to leave Secure Boot for later
  (`hide secureboot enroll`).
- **The clock**: with Windows anywhere on the machine, the installer writes
  `/etc/hide/clock.conf` with `hardware-clock = local`; `hide setup` then
  reads the hardware clock as local time at every boot, before NTP starts,
  and the kernel writes it back the same way
  ([crates/hide/src/clock.rs](../../crates/hide/src/clock.rs)).
- **NVIDIA**: the Workstation's medium carries the extensions published
  for its image (a `hideos-extensions` partition); on a machine with an
  NVIDIA GPU that NVIDIA's open modules drive — Turing, RTX 20 and GTX 16,
  and newer — the installer adds `nvidia` to the new system, so its first
  start is drawn by it. An older NVIDIA GPU is said so.

### Startup Disk

Which system starts when no key is held, as on a Mac:

```sh
hide startup-disk                  # which starts, and whether hideBoot found Windows
hide startup-disk windows          # Windows from now on
hide startup-disk hideos           # hideOS again
hide startup-disk windows --once   # Windows at the next start only
```

hideBoot finds Windows Boot Manager on any ESP and lists it as "Windows";
the choice is systemd-boot's variables, `LoaderEntryDefault` and
`LoaderEntryOneShot`, which hideBoot reads
([crates/hide/src/startup.rs](../../crates/hide/src/startup.rs)). Settings
→ System → Updates shows a Startup disk section beside Windows, with
"Restart in Windows"; hideupd sets it (`SetStartupDisk`, polkit action
`os.hide.update.startup-disk`).

## First-boot setup

On a Workstation no one has set up, greetd shows `hidesetup` instead of the
login screen: full screen, in the greeter's compositor, as the greeter's
user. A page at a time, as a Mac's Setup Assistant:

1. the language — the one the session speaks, and the clock it reads: 24
   hours but where the region uses AM and PM;
2. the keyboard layout, from xkeyboard-config's list;
3. a Wi-Fi network, skipped when a cable is connected;
4. the time zone, from tzdata's `zone1970.tab`;
5. the account: the full name, a login suggested from it, the password —
   an administrator;
6. on an encrypted disk: the password becomes the disk's passphrase, a
   recovery key is made and shown once, and the setup key is taken out of
   the disk and off the ESP. On a machine without a TPM, as a Mac's virtual
   machines are, setup says that the password is asked at every start.

hidesetup changes nothing itself. Each page is a call to hideupd's
`os.hide.Setup1`, which answers only the greeter's user and root, and only
until `/var/lib/hide/setup-done` exists; the last page writes it, and the
login screen comes up. A machine restarted halfway through starts setup
again, and an account the unfinished setup made is taken back so it can be
made again. Development disks, made with an account, have the mark.

## Reinstalling, keeping `/home`

Pointed at a disk that already holds hideOS, the installer offers to
reinstall rather than erase. It opens the disk with its passphrase or
recovery key and keeps the partitions, the LUKS2 keyslots and `@home`;
everything else is made anew — the ESP, `@store`, `@etc`, `@var`, and
`@swap`, since a kept swap file could hold a hibernated system that is no
longer there to resume. What is replaced is the whole system and its
configuration. The account is asked for again, and a home with its name is
that account's again. It ends with `hideOS is installed. /home is as it
was.`

## The recovery system

`\EFI\Recovery\hideos-recovery.efi` on the ESP: Minimal's kernel and its
whole root as an initramfs, starting `hide recovery`
([crates/hide/src/recovery_system.rs](../../crates/hide/src/recovery_system.rs)).
It runs from memory, so nothing on the disk has to work for it to.

```text
hideOS recovery

  1) Choose the system that starts next
  2) Open a shell, with the disk at /mnt
  3) Restart
  4) Turn off
```

- **Choose the system that starts next** lists the deployments on the ESP;
  the one chosen is marked good and every one that would start before it is
  marked out of attempts — the same renames the boot counter makes. It is a
  rollback a person picks. Nothing is deleted: each stays in hideBoot's
  menu.
- **Open a shell** opens the disk (asking for its passphrase when it is
  encrypted), mounts it at `/mnt` with its subvolumes `@home`, `@etc`,
  `@var` and `@store` inside, and starts zsh. Leaving the shell comes back
  to the menu.

It does not reinstall: it carries no payload, and the store on the disk is
the thing that might be broken. Reinstalling is the installer's.

## hideBoot's menu

Nothing is shown on a normal boot. Holding a key as hideBoot starts opens
the menu: the entries in `\EFI\Linux` newest first, each with what its boot
counter says — being tried, failed to boot, or nothing for a good one —
then the recovery system. Up and Down or the entry's number, then Enter.

The recovery system boots by itself only when no entry in `\EFI\Linux`
will start. It never counts its attempts and is never the default. See
[[Boot chain]] and [youhide/hideBoot](https://github.com/youhide/hideBoot).
