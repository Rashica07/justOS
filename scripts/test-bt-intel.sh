#!/bin/sh
# Intel Bluetooth firmware loading without Intel hardware: boots the image
# with scripts/btemu.py as an Intel AX210 (8087:0032) that starts in its
# bootloader. Checks that btusb reads the TLV version, picks
# intel/ibt-0041-0041.sfi, sends it with secure send on the bulk endpoint
# (the emulator compares every header and the command buffer with the
# file), boots it with the file's boot address, applies the DDC settings
# and hands the controller to the kernel, which then finds the emulated
# devices.
#
# This proves the driver against an emulation written from Linux's btintel:
# the real chip can only be confirmed on real hardware.
#
# Usage: scripts/test-bt-intel.sh <image>
# VERBOSE=1 prints the session and the emulator's log.
set -u
IMAGE=${1:?usage: test-bt-intel.sh <image>}
HERE=$(dirname "$0")
WORK=$(mktemp -d)
EMU=
trap '[ -n "$EMU" ] && kill $EMU 2>/dev/null; rm -rf "$WORK"' EXIT
SOCK=$WORK/bt.sock
FW=$HERE/../rootfs/system/firmware/intel/ibt-0041-0041.sfi

python3 "$HERE/btemu.py" --socket "$SOCK" --firmware "$HERE/../rootfs/system/firmware/rtl_bt" --intel "$FW" > "$WORK/emu.log" 2>&1 &
EMU=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do
    [ -S "$SOCK" ] && break
    sleep 0.5
done
[ -S "$SOCK" ] || { echo "the emulator did not start:"; cat "$WORK/emu.log"; exit 2; }

cat > "$WORK/bt.txt" <<'EOT'
@sleep 25
bt
bt scan 4
@sleep 6
shutdown
EOT
QEMU_TIMEOUT=${QEMU_TIMEOUT:-150} "$HERE/test.sh" "$IMAGE" "$WORK/bt.txt" -vga none \
    -device qemu-xhci,id=u -chardev socket,id=btc,path="$SOCK" -device usb-redir,chardev=btc,bus=u.0 > "$WORK/out.txt" 2>&1
STATUS=$?
cat "$WORK/emu.log" >> "$WORK/out.txt"

SIZE=$(wc -c < "$FW" | tr -d ' ')
missing=
check() {
    grep -q -- "$1" "$WORK/out.txt" || missing="$missing
  [no \"$1\"]"
}
check "btemu: device connected: 8087:0032"
check "Intel Bluetooth: loading intel/ibt-0041-0041.sfi ($SIZE bytes"
check "btemu: Intel: firmware accepted: $SIZE bytes"
check "btemu: Intel: reset, boot address 0x100800 (right)"
check "btemu: Intel: firmware running"
check "btemu: Intel: DDC settings written"
check "Intel Wi-Fi 6E AX210/AX211: firmware running"
check "0A:1B:2C:3D:4E:01  Tastiera Emu"
grep -q "WRONG" "$WORK/out.txt" && missing="$missing
  [the emulator saw something wrong]"
[ $STATUS -ne 0 ] && missing="$missing
  [kernel stopped]"
if [ -z "$missing" ]; then
    echo "  ok    bluetooth (emulated Intel AX210: bootloader, firmware, scan)"
    [ "${VERBOSE:-0}" = 1 ] && cat "$WORK/out.txt"
    exit 0
fi
echo "  FAIL  bluetooth intel:$missing"
[ "${VERBOSE:-0}" = 1 ] && cat "$WORK/out.txt"
exit 1
