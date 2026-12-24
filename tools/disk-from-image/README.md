# A disk of a published image

`make.sh` turns an image hideOS has published into a raw disk that UEFI
firmware starts, for trying hideOS in a virtual machine without building it.
It is what `hide install` writes: a GPT, an ESP with hideBoot and the UKI, and
the sealed root on btrfs.

It is for trials, not for a computer in use: the account's password is on a
command line, and the disk starts only with Secure Boot off, because hideBoot
is built here and not signed, and the UKI's command line is changed.

## Use

From the root of the repository, with Docker or hideCore, on x86_64:

```sh
docker build --platform linux/amd64 --tag hideos-disk --file tools/disk-from-image/Containerfile tools/disk-from-image

docker run --rm --platform linux/amd64 \
    --volume "$PWD":/src --volume hideos-disk:/work --volume "$PWD/..":/out \
    --env HIDEOS_USER=trial --env HIDEOS_PASSWORD=trial \
    hideos-disk tools/disk-from-image/make.sh workstation /out/hideos.raw
```

The container needs no privileges: nothing is mounted. The install runs in
QEMU, on hideOS's own kernel, because the disk's files are sealed with
fs-verity by the kernel that writes them. With `--device /dev/kvm`, where
there is one, it is faster; without, QEMU emulates the processor.

`HIDEOS_CONSOLE` says where `/dev/console` is, with its messages and a root
shell **that asks for no password**: `tty0`, the screen, or `hvc0`, a virtual
machine's virtio console. The kernel writes its messages to both.
`HIDEOS_CHANNEL` and `HIDEOS_SIZE` are in the script.

The image is as published. The first update the disk takes brings a UKI with
its own command line, so what `HIDEOS_CONSOLE` said ends there.
