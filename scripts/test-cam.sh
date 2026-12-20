#!/bin/sh
# USB webcams without a webcam: boots the image with scripts/uvcemu.py, a
# UVC camera on QEMU's USB through usbredir. Checks that the uvc driver
# reads it, that "camera grab" starts it (probe, commit, alternate 1, the
# isochronous stream), that a whole 160 x 120 YUY2 picture comes through
# and is converted right (red, green, blue and white stripes), and that the
# camera is stopped again once nobody watches it.
#
# With "mjpeg-bulk" the camera sends Motion JPEG over a bulk endpoint
# instead: the stream starts at commit and stops with a clear halt, and the
# pictures go through the kernel's JPEG decoder.
#
# Usage: scripts/test-cam.sh <image> [mjpeg-bulk]
# VERBOSE=1 prints the session and the emulator's log.
set -u
IMAGE=${1:?usage: test-cam.sh <image> [mjpeg-bulk]}
MODE=${2:-}
EMUARGS=
[ "$MODE" = mjpeg-bulk ] && EMUARGS="--mjpeg --bulk"
HERE=$(dirname "$0")
WORK=$(mktemp -d)
EMU=
trap '[ -n "$EMU" ] && kill $EMU 2>/dev/null; rm -rf "$WORK"' EXIT
SOCK=$WORK/cam.sock

python3 "$HERE/uvcemu.py" --socket "$SOCK" $EMUARGS > "$WORK/emu.log" 2>&1 &
EMU=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do
    [ -S "$SOCK" ] && break
    sleep 0.5
done
[ -S "$SOCK" ] || { echo "the emulator did not start:"; cat "$WORK/emu.log"; exit 2; }

cat > "$WORK/cam.txt" <<'EOT'
@sleep 15
camera
camera grab 1
@sleep 12
shutdown
EOT
QEMU_TIMEOUT=${QEMU_TIMEOUT:-150} "$HERE/test.sh" "$IMAGE" "$WORK/cam.txt" -vga none \
    -device qemu-xhci,id=u -chardev socket,id=camc,path="$SOCK" -device usb-redir,chardev=camc,bus=u.0 > "$WORK/out.txt" 2>&1
STATUS=$?
cat "$WORK/emu.log" >> "$WORK/out.txt"

missing=
check() {
    grep -q -- "$1" "$WORK/out.txt" || missing="$missing
  [no \"$1\"]"
}
check "uvcemu: device connected: 1d6b:0102"
check "1 Webcam Emu"
check "uvcemu: commit: format 1, frame 1, interval 400000 (right)"
if [ "$MODE" = mjpeg-bulk ]; then
    check "camera 1: UVC 1.10, formats \[Mjpeg\], bulk endpoint 0x82"
    check "streaming 160x120 (Mjpeg) over bulk endpoint 0x82"
    check "uvcemu: bulk stream started"
    check "uvcemu: bulk stream stopped (clear halt)"
    WHAT="Motion JPEG over bulk: commit, stream, picture, clear halt"
else
    check "camera 1: UVC 1.10, formats \[Yuy2\]"
    check "uvcemu: alternate 1 (the isochronous endpoint)"
    check "streaming 160x120 (Yuy2) on alternate 1"
    check "uvcemu: isochronous stream started"
    check "uvcemu: alternate 0 (no bandwidth)"
    WHAT="probe, commit, isochronous stream, picture"
fi
# The four stripes: red, green, blue and white, give or take the rounding.
LINE=$(grep -o "camera 1: 160x120, #[0-9a-f]* #[0-9a-f]* #[0-9a-f]* #[0-9a-f]*" "$WORK/out.txt" | head -1)
if [ -z "$LINE" ]; then
    missing="$missing
  [no picture from camera 1]"
elif ! python3 -I -c '
import sys
want = [(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255)]
got = [tuple(int(c[i:i + 2], 16) for i in (1, 3, 5)) for c in sys.argv[1].split()[3:7]]
sys.exit(0 if all(abs(a - b) <= 24 for g, w in zip(got, want) for a, b in zip(g, w)) else 1)
' "$LINE"; then
    missing="$missing
  [colours wrong: $LINE]"
fi
grep -q "WRONG" "$WORK/out.txt" && missing="$missing
  [the emulator saw something wrong]"
[ $STATUS -ne 0 ] && missing="$missing
  [kernel stopped]"
if [ -z "$missing" ]; then
    echo "  ok    webcam (emulated UVC camera: $WHAT)"
    [ "${VERBOSE:-0}" = 1 ] && cat "$WORK/out.txt"
    exit 0
fi
echo "  FAIL  webcam${MODE:+ ($MODE)}:$missing"
[ "${VERBOSE:-0}" = 1 ] && cat "$WORK/out.txt"
exit 1
