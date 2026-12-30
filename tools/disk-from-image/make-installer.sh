#!/bin/bash
# An installer medium from published images and this checkout's installer:
# what `cargo xtask installer --no-extensions` makes, without building
# hideOS. For a virtual machine with Secure Boot off. See README.md here.
#
# Usage: make-installer.sh EDITION DIRECTORY
#   writes installer-EDITION-x86_64-vm.img, its .img.zst and its .json
#   HIDEOS_CHANNEL   edge, beta or stable; edge without it
#   HIDEOS_CONSOLE   the installed system's console, tty0 without it
#   HIDEOS_PACK      no: only the raw image
#   WORK             where downloads and builds are kept between runs
set -euo pipefail

edition=${1:?usage: make-installer.sh EDITION DIRECTORY}
directory=${2:?usage: make-installer.sh EDITION DIRECTORY}
channel=${HIDEOS_CHANNEL:-edge}
console=${HIDEOS_CONSOLE:-tty0}
work=${WORK:-/work}
root=$(cd "$(dirname "$0")/../.." && pwd)
name=installer-$edition-x86_64-vm.img
[ ! -e "$directory/$name" ] || { echo "$directory/$name is there already" >&2; exit 1; }
mkdir -p "$work" "$directory"

. "$(dirname "$0")/published.sh"
fetch minimal
fetch "$edition"
boot_manager
minimal_in_memory

# The installer in the published Minimal may be older than this checkout's.
(cd "$root" && CARGO_TARGET_DIR=$work/target cargo build --release --locked --package hide)
stage=$work/medium
rm -rf "$stage" && mkdir -p "$stage/root"
(cd "$stage/root" && cpio --extract --make-directories --quiet --no-absolute-filenames < "$work/installer.cpio")
install -m 755 "$work/target/release/hide" "$stage/root/usr/bin/hide"
(cd "$stage/root" && find . -print0 | cpio --null --create --format=newc --quiet) \
    | zstd -q -19 -T0 -o "$stage/root.cpio.zst"
for role in installer recovery; do
    ukify build --linux="$work/vmlinuz" --initrd="$stage/root.cpio.zst" \
        --stub=/usr/lib/systemd/boot/efi/linuxx64.efi.stub \
        --os-release="@$stage/root/usr/lib/os-release" \
        --cmdline="console=ttyS0 console=hvc0 console=tty0 rdinit=/usr/bin/hide panic=10 -- $role" \
        --output="$stage/$role.efi" > /dev/null
done
rm -rf "$stage/root" "$stage/root.cpio.zst"

payload "$console"
payload=$work/$edition/payload.tar

# Laid out as INSTALLER_SCRIPT in crates/xtask/src/main.rs does.
mib() { echo $(( ($(stat -c %s "$1") + 1048575) / 1048576 )); }
esp_mib=$(( $(mib "$stage/installer.efi") + $(mib "$stage/recovery.efi") + 65 ))
payload_mib=$(( $(mib "$payload") + 1 ))
esp=$stage/esp
mkfs.vfat -C -F 32 -n HIDEOS "$esp" $(( esp_mib * 1024 )) > /dev/null
mmd -i "$esp" ::EFI ::EFI/BOOT ::EFI/Linux ::EFI/hideos ::loader
mcopy -i "$esp" "$work/hideboot.efi" ::EFI/BOOT/BOOTX64.EFI
mcopy -i "$esp" "$stage/installer.efi" ::EFI/Linux/hideos-installer.efi
mcopy -i "$esp" "$stage/recovery.efi" ::EFI/hideos/recovery.efi
printf 'timeout 0\n' > "$stage/loader.conf"
mcopy -i "$esp" "$stage/loader.conf" ::loader/loader.conf
part=$directory/$name.part
rm -f "$part"
truncate -s $(( 1 + esp_mib + payload_mib + 1 ))M "$part"
sgdisk --clear \
    --new=1:1M:+${esp_mib}M --typecode=1:ef00 --change-name=1:hideos-installer \
    --new=2:0:+${payload_mib}M --typecode=2:8300 --change-name=2:hideos-payload \
    "$part" > /dev/null
dd if="$esp" of="$part" bs=1M seek=1 conv=notrunc status=none
dd if="$payload" of="$part" bs=1M seek=$(( 1 + esp_mib )) conv=notrunc status=none
rm -rf "$stage" "$payload"
mv "$part" "$directory/$name"
echo "$directory/$name"
[ "${HIDEOS_PACK:-yes}" != no ] || exit 0

# Packed, with the manifest hideCore reads. The installer and the recovery
# system are nearly the same bytes, 110 MB apart: --long=27 looks that far
# back, and is as far as zstd unpacks without being told to.
version=$(tar -xOf "$work/oci-$edition/blobs/sha256/$(sed 's/.*"layers":\[{[^}]*"digest":"sha256:\([0-9a-f]*\)".*/\1/' \
    "$work/oci-$edition/blobs/sha256/$(sed 's/.*"digest":"sha256:\([0-9a-f]*\)".*/\1/' "$work/oci-$edition/index.json")")" \
    -z --occurrence=1 usr/lib/os-release | sed -n 's/^IMAGE_VERSION="\{0,1\}\([^"]*\)"\{0,1\}$/\1/p')
zstd -q -f -"${HIDEOS_LEVEL:-19}" --long=27 -T0 -o "$directory/$name.zst" "$directory/$name"
size() { stat -c %s "$1"; }
sum() { sha256sum "$1" | cut -d' ' -f1; }
cat > "$directory/${name%.img}.json" <<JSON
{
  "version": "$version",
  "architecture": "x86_64",
  "edition": "$edition",
  "channel": "$channel",
  "url": "$name.zst",
  "packed": $(size "$directory/$name.zst"),
  "packed_sha256": "$(sum "$directory/$name.zst")",
  "size": $(size "$directory/$name"),
  "sha256": "$(sum "$directory/$name")"
}
JSON
cat "$directory/${name%.img}.json"
