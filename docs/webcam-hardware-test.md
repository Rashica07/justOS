# Webcam (UVC) hardware checklist

Status: the `uvc` driver and `/dev/videoN` (V4L2, read() only) compile and
pass unit tests (`cargo test -p justdk`). QEMU has no USB webcam, so nothing
here has run against a real camera.

1. Plug a UVC webcam into an xHCI port; the log must show `uvc: ...` with the
   formats found (YUY2, NV12 or MJPEG) and the camera named in Fotocamera.
2. Fotocamera shows live video for 60 s with no stall (isochronous errors in log).
3. Try a camera per format; note the VID:PID of each.
4. In a Linux program: `v4l2-ctl -d /dev/video0 --all` (QUERYCAP, G_FMT work),
   then `dd if=/dev/video0 bs=614400 count=1 | ffmpeg -f rawvideo -pix_fmt yuyv422 -s 640x480 -i - out.png`
   (adjust size to G_FMT). Programs that need mmap buffers (ffmpeg v4l2, Chrome) fail: not implemented.
5. Unplug while streaming: no panic; /dev/video0 disappears.
Report: VID:PID, format, log, pass/fail per step.
