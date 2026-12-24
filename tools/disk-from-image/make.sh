#!/bin/bash
# A raw disk with a published hideOS on it, for a virtual machine: what
# `hide install` writes, without building hideOS. See README.md here.
#
# Usage: make.sh EDITION OUTPUT.raw
#   EDITION          minimal or workstation
#   HIDEOS_USER      the account's name and its password. They are on the
#   HIDEOS_PASSWORD  installer's command line: for a trial's disk only
#   HIDEOS_CHANNEL   edge, beta or stable; edge without it
#   HIDEOS_CONSOLE   the console, tty0 without it: the screen. hvc0 is a virtual
#                    machine's virtio console, with a root shell on it
#   HIDEOS_SIZE      the disk's size, 32G without it; sparse
#   WORK             where downloads and builds are kept between runs
set -euo pipefail

edition=${1:?usage: make.sh EDITION OUTPUT.raw}
disk=${2:?usage: make.sh EDITION OUTPUT.raw}
user=${HIDEOS_USER:?the name of the account to make}
password=${HIDEOS_PASSWORD:?its password}
channel=${HIDEOS_CHANNEL:-edge}
console=${HIDEOS_CONSOLE:-tty0}
size=${HIDEOS_SIZE:-32G}
work=${WORK:-/work}
root=$(cd "$(dirname "$0")/../.." && pwd)
[ "$(uname -m)" = x86_64 ] || { echo "x86_64 only: no other image is published" >&2; exit 1; }
case "$user$password" in
    *[!a-z0-9]*) echo "small letters and digits only: they go through a kernel command line" >&2; exit 1 ;;
esac
[ ! -e "$disk" ] || { echo "$disk is there already" >&2; exit 1; }
mkdir -p "$work"

# The images, as published. The installer is Minimal, whatever is installed.
fetch() {
    [ -e "$work/oci-$1/index.json" ] && return
    rm -rf "$work/oci-$1.part"
    skopeo copy "docker://ghcr.io/youhide/hideos:$1-$channel" "oci:$work/oci-$1.part:image"
    mv "$work/oci-$1.part" "$work/oci-$1"
}
fetch minimal
fetch "$edition"

# The boot manager is on the ESP and not in the image: hideBoot, at the
# commit and checksum of hideOS's own recipe. It is not signed, so the disk
# needs Secure Boot off.
recipe=$root/recipes/system/boot/hideboot.toml
value() { sed -n "s/^$1 = \"\(.*\)\"$/\1/p" "$recipe"; }
if [ ! -e "$work/hideboot.efi" ]; then
    curl -sSfL -o "$work/hideboot.tar.gz" "$(value url)"
    echo "$(value sha256)  $work/hideboot.tar.gz" | sha256sum -c --quiet
    rm -rf "$work/hideboot" && mkdir "$work/hideboot"
    tar -xzf "$work/hideboot.tar.gz" -C "$work/hideboot" --strip-components=1
    (cd "$work/hideboot" && CARGO_TARGET_DIR=$work/target \
        cargo build --release --locked --package hideboot --target x86_64-unknown-uefi)
    cp "$work/target/x86_64-unknown-uefi/release/hideboot.efi" "$work/hideboot.efi"
fi

# What the installer unpacks: the image, turned back into its store.
(cd "$root" && CARGO_TARGET_DIR=$work/target cargo build --release --locked --package hideforge)
rm -rf "$work/$edition" && mkdir "$work/$edition"
"$work/target/release/hideforge" payload "$work/oci-$edition:image" \
    "$work/hideboot.efi" "$work/$edition" "$console"

# The installer: Minimal's own kernel and root, in memory. Without firmware
# and modules, which a virtual machine's disks do not need.
if [ ! -e "$work/installer.cpio" ]; then
    oci=$work/oci-minimal
    manifest=$(sed 's/.*"digest":"sha256:\([0-9a-f]*\)".*/\1/' "$oci/index.json")
    layer=$(sed 's/.*"layers":\[{[^}]*"digest":"sha256:\([0-9a-f]*\)".*/\1/' "$oci/blobs/sha256/$manifest")
    rm -rf "$work/installer" && mkdir "$work/installer"
    tar -xf "$oci/blobs/sha256/$layer" -z -C "$work/installer" --exclude='usr/lib/firmware/*'
    mv "$work"/installer/usr/lib/modules/*/vmlinuz "$work/vmlinuz"
    rm -rf "$work"/installer/usr/lib/modules/*
    (cd "$work/installer" && find . -print0 | cpio --null --create --format=newc --quiet) \
        > "$work/installer.cpio.part"
    mv "$work/installer.cpio.part" "$work/installer.cpio"
    rm -rf "$work/installer"
fi

# KVM where there is one; QEMU's own emulation is slower and does as well.
accel=tcg
[ -w /dev/kvm ] && accel=kvm
truncate -s "$size" "$disk"
log=$work/$edition/install.log
echo "installing hideOS $edition with $accel; the console is in $log"
qemu-system-x86_64 -M q35 -accel "$accel" -cpu max -smp "$(nproc)" -m "${HIDEOS_MEMORY:-3G}" \
    -display none -monitor none -no-reboot -nic none -serial "file:$log" \
    -kernel "$work/vmlinuz" -initrd "$work/installer.cpio" \
    -append "console=ttyS0 rdinit=/usr/bin/hide panic=-1 -- install --payload /dev/vdb --disk /dev/vda --poweroff --swap 0 --user $user --password $password" \
    -drive "if=virtio,format=raw,file=$disk,discard=unmap" \
    -drive "if=virtio,format=raw,readonly=on,file=$work/$edition/payload.tar"
grep -a "hide install:" "$log" || true
if ! grep -qa "hide install: installed" "$log"; then
    echo "the install failed: $log" >&2
    mv "$disk" "$disk.failed"
    exit 1
fi
rm "$work/$edition/payload.tar"
echo "$disk"
