#!/bin/sh
# What an installed justOS downloads from a GitHub release to update itself
# (system/kernel/src/update.rs): the system slot, the System volume's own
# files, and the list of the two with their SHA-256 and size.
#
#   scripts/pack-update.sh <version> <live root> <slot> <folder>
#
# Left out: firmware (138 MB; it changes with an installation from a stick)
# and system/startup, which is the owner's to write.
set -eu
v=$1 root=$2 slot=$3 out=$4
mkdir -p "$out"
cp "$slot" "$out/justos-$v.slot"
tar -C "$root" --exclude=system/firmware --exclude=system/startup \
    --sort=name --owner=0 --group=0 --numeric-owner -cf - apps store system |
    gzip -9n > "$out/justos-$v-files.tar.gz"
cd "$out"
for f in "justos-$v.slot" "justos-$v-files.tar.gz"; do
    echo "$(sha256sum "$f" | cut -d' ' -f1) $(stat -c %s "$f") $f"
done > justos-update.txt
cat justos-update.txt
