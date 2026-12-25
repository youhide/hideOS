# What make.sh and make-installer.sh both do: fetch published images, and
# turn them back into what `hide install` reads. Sourced, with $root, $work,
# $channel and $edition set.

[ "$(uname -m)" = x86_64 ] || { echo "x86_64 only: no other image is published" >&2; exit 1; }

# The images, as published. The installer is Minimal, whatever is installed.
fetch() {
    [ -e "$work/oci-$1/index.json" ] && return
    rm -rf "$work/oci-$1.part"
    skopeo copy "docker://ghcr.io/youhide/hideos:$1-$channel" "oci:$work/oci-$1.part:image"
    mv "$work/oci-$1.part" "$work/oci-$1"
}

# The boot manager is on the ESP and not in the image: hideBoot, at the
# commit and checksum of hideOS's own recipe. It is not signed, so what is
# made of it needs Secure Boot off.
boot_manager() {
    local recipe=$root/recipes/system/boot/hideboot.toml
    value() { sed -n "s/^$1 = \"\(.*\)\"$/\1/p" "$recipe"; }
    [ ! -e "$work/hideboot.efi" ] || return 0
    curl -sSfL -o "$work/hideboot.tar.gz" "$(value url)"
    echo "$(value sha256)  $work/hideboot.tar.gz" | sha256sum -c --quiet
    rm -rf "$work/hideboot" && mkdir "$work/hideboot"
    tar -xzf "$work/hideboot.tar.gz" -C "$work/hideboot" --strip-components=1
    (cd "$work/hideboot" && CARGO_TARGET_DIR=$work/target \
        cargo build --release --locked --package hideboot --target x86_64-unknown-uefi)
    cp "$work/target/x86_64-unknown-uefi/release/hideboot.efi" "$work/hideboot.efi"
}

# What the installer unpacks: the image, turned back into its store, in
# $work/$edition/payload.tar. $1 is the installed system's console.
payload() {
    (cd "$root" && CARGO_TARGET_DIR=$work/target cargo build --release --locked --package hideforge)
    rm -rf "${work:?}/$edition" && mkdir "$work/$edition"
    "$work/target/release/hideforge" payload "$work/oci-$edition:image" \
        "$work/hideboot.efi" "$work/$edition" "$1"
}

# The installer: Minimal's own kernel and root, in memory. Without firmware
# and modules, which a virtual machine's disks do not need.
minimal_in_memory() {
    [ ! -e "$work/installer.cpio" ] || return 0
    local oci=$work/oci-minimal manifest layer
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
}
