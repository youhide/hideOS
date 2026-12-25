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
case "$user$password" in
    *[!a-z0-9]*) echo "small letters and digits only: they go through a kernel command line" >&2; exit 1 ;;
esac
[ ! -e "$disk" ] || { echo "$disk is there already" >&2; exit 1; }
mkdir -p "$work"

. "$(dirname "$0")/published.sh"
fetch minimal
fetch "$edition"
boot_manager
payload "$console"
minimal_in_memory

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
