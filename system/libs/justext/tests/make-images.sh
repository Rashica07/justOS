#!/bin/sh
# Makes the test images in data/ with mkfs.ext4 and mkfs.ext2 (e2fsprogs),
# gzipped. No root needed: the files are put in with `mkfs -d`.
set -e
cd "$(dirname "$0")/data"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
root="$tmp/root"
mkdir -p "$root/Documenti/Lettere importanti" "$root/Vuota" "$root/molti"
printf 'Ciao da Linux!\n' > "$root/LEGGIMI.TXT"
printf 'Cara nonna,\n' > "$root/Documenti/Lettere importanti/perché così.txt"
# A large file, and one with a hole in the middle.
i=0
while [ $i -lt 40 ]; do printf 'riga %05d del file grande..........................................\n' $i; i=$((i + 1)); done > "$tmp/piece"
i=0
while [ $i -lt 120 ]; do cat "$tmp/piece"; i=$((i + 1)); done > "$root/grande.bin"
printf 'inizio' > "$root/buco.bin"
printf 'fine' | dd of="$root/buco.bin" bs=1 seek=300000 conv=notrunc status=none
# Enough names for a folder of several blocks, with its index.
i=0
while [ $i -lt 300 ]; do : > "$root/molti/file-con-un-nome-piuttosto-lungo-$i"; i=$((i + 1)); done
ln -s LEGGIMI.TXT "$root/corto"
ln -s "Documenti/Lettere importanti/../Lettere importanti/../../Documenti/Lettere importanti/perché così.txt" "$root/lungo"
find "$root" -exec touch -h -d '2026-03-04 05:06:07 UTC' {} +

rm -f "$tmp/ext4.img" "$tmp/ext2.img"
mkfs.ext4 -q -b 4096 -L "Disco Linux" -d "$root" "$tmp/ext4.img" 8M
mkfs.ext2 -q -b 1024 -L "Vecchio" -d "$root" "$tmp/ext2.img" 4M
# Folders with their hash index, as Linux makes them.
e2fsck -fyD "$tmp/ext4.img" > /dev/null || true
e2fsck -fyD "$tmp/ext2.img" > /dev/null || true
for n in ext4 ext2; do gzip -9nc "$tmp/$n.img" > "$n.img.gz"; done
