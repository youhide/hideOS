#!/bin/bash
# An installer medium packed for download, with the manifest hideCore reads.
#
# Usage: pack-installer.sh IMAGE.img EDITION ARCHITECTURE VERSION CHANNEL
#   writes IMAGE.img.zst and IMAGE.json beside it
#   HIDEOS_LEVEL     zstd's level, 19 without it
set -euo pipefail

usage="usage: pack-installer.sh IMAGE.img EDITION ARCHITECTURE VERSION CHANNEL"
image=${1:?$usage}
edition=${2:?$usage}
arch=${3:?$usage}
version=${4:?$usage}
channel=${5:?$usage}
name=$(basename "$image")

# The installer and the recovery system are nearly the same bytes, 110 MB
# apart: --long=27 looks that far back, and is as far as zstd unpacks without
# being told to.
zstd -q -f -"${HIDEOS_LEVEL:-19}" --long=27 -T0 -o "$image.zst" "$image"
size() { stat -c %s "$1"; }
sum() { sha256sum "$1" | cut -d' ' -f1; }
cat > "${image%.img}.json" <<JSON
{
  "version": "$version",
  "architecture": "$arch",
  "edition": "$edition",
  "channel": "$channel",
  "url": "$name.zst",
  "packed": $(size "$image.zst"),
  "packed_sha256": "$(sum "$image.zst")",
  "size": $(size "$image"),
  "sha256": "$(sum "$image")"
}
JSON
cat "${image%.img}.json"
