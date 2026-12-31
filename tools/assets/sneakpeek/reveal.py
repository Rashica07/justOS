#!/usr/bin/env python3
"""9:16 icon reveal over the blurred justOS wallpaper, with the dynamic bar
growing into the dock. reveal.html draws each frame; this script steps the
time, screenshots with Chromium (Playwright) and encodes with ffmpeg.
Fast frames get real motion blur (average of several sub-frames).

Usage: python3 tools/assets/sneakpeek/reveal.py [out.mp4]
Env:   BAR=1 (show the dynamic bar growing into the dock; off by default)
       CAPTION="line one|line two"  URL=justos.dev  WALL=enrosadira  CYCLES=4
       FRAMES=0.2,1.5  (write those frames as PNG and stop)
"""
import io, json, math, os, subprocess, sys, tempfile
import numpy as np
from PIL import Image
import struct

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "../../.."))
sys.path.insert(0, os.path.join(ROOT, "tools/assets"))
import qoi  # noqa: E402

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "justos-icons-reveal.mp4")
W, H, FPS = 1080, 1920, 60
CYCLE, CYCLES = 4.0, int(os.environ.get("CYCLES", "4"))  # 4 x 4 s = 16 s
ICON_DIR = os.path.join(ROOT, "tools/assets/src/ticly-sequoia")
GRID = ["files", "calendar", "photos", "music", "store",
        "notes", "settings", "terminal", "calculator", "clock",
        "link", "magnifier", "recorder", "activity", "reminders",
        "info", "disks", "trash", "text-editor", "launcher"]
DOCK = ["files", "text-editor", "notes", "calendar", "photos", "music", "settings"]

# spring used by reveal.html (kept in sync) - only to pick motion-blur sub-frames
Z0, ZETA, PERIOD, T_ICONS = 3.2, 0.52, 1.0, 0.06


def spring_zoom(u):
    if u <= 0:
        return Z0
    wd = 2 * math.pi / PERIOD
    a = ZETA * wd / math.sqrt(1 - ZETA ** 2)
    return 1 + (Z0 - 1) * math.exp(-a * u) * (math.cos(wd * u) + a / wd * math.sin(wd * u))


def subframes(t):
    lt = t % CYCLE
    h = 1 / 240
    v = abs(spring_zoom(lt - T_ICONS + h) - spring_zoom(lt - T_ICONS - h)) / (2 * h)
    return 1 if v < 0.12 else min(10, 2 + int(v * 1.8))


def wallpaper_png(tmp):
    name = os.environ.get("WALL", "enrosadira")
    w, h, rgba = qoi.decode(open(os.path.join(ROOT, f"rootfs/system/gui/wallpapers/{name}.qoi"), "rb").read())
    path = os.path.join(tmp, "wall.png")
    Image.frombytes("RGBA", (w, h), bytes(rgba)).convert("RGB").save(path)
    return path


def file_url(p):
    return "file://" + os.path.abspath(p)


def main():
    tmp = tempfile.mkdtemp()
    cell, icon = 174, 186  # icon PNGs have ~10% transparent margin: visible size ~150, gap ~24
    cfg = {
        "cycle": CYCLE,
        "caption": os.environ.get("CAPTION", "A first look at the|new justOS icons").split("|"),
        "url": os.environ.get("URL", "justos.dev"),
        "wall": file_url(wallpaper_png(tmp)),
        "icons": [file_url(os.path.join(ICON_DIR, f"justos-{n}.png")) for n in GRID],
        "dock": [file_url(os.path.join(ICON_DIR, f"justos-{n}.png")) for n in DOCK],
        "grid": {"cols": 5, "rows": 4, "cell": cell, "icon": icon, "cx": W / 2, "cy": 930},
        "bar": {"k": 1.3, "w": 900, "bottomY": 1440},
        "showBar": os.environ.get("BAR", "0") == "1",
        "urlTop": 1500 if os.environ.get("BAR", "0") == "1" else 1325,
        "t": {"icons": T_ICONS, "caption": 0.10, "bar": 0.95, "url": 1.7 if os.environ.get("BAR", "0") == "1" else 1.15},
    }
    debug = os.environ.get("FRAMES")
    times = [float(x) for x in debug.split(",")] if debug else [i / FPS for i in range(int(CYCLE * CYCLES * FPS))]
    shutter = 0.5 / FPS
    plan = []  # per output frame: list of sub-frame times
    for t in times:
        n = subframes(t)
        plan.append([t] if n == 1 else [t - shutter / 2 + shutter * (j + 0.5) / n for j in range(n)])
    flat = [x for sub in plan for x in sub]
    env = dict(os.environ, NODE_PATH=subprocess.run(["npm", "root", "-g"], capture_output=True, text=True).stdout.strip())
    node = subprocess.Popen(["node", os.path.join(HERE, "reveal-shots.js")], stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE, env=env)
    node.stdin.write(json.dumps({"cfg": cfg, "page": file_url(os.path.join(HERE, "reveal.html")),
                                 "times": flat}).encode())
    node.stdin.close()

    def shot():
        n = struct.unpack("<I", node.stdout.read(4))[0]
        return np.asarray(Image.open(io.BytesIO(node.stdout.read(n))).convert("RGB"), np.float32)

    enc = None
    if not debug:
        enc = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24",
                                "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-c:v", "libx264", "-preset", "slow",
                                "-crf", "14", "-pix_fmt", "yuv420p", "-movflags", "+faststart", OUT],
                               stdin=subprocess.PIPE)
    for t, sub in zip(times, plan):
        img = sum(shot() for _ in sub) / len(sub)
        img = (img + .5).astype(np.uint8)
        if debug:
            Image.fromarray(img).save(f"{OUT}.{t:05.2f}.png")
        else:
            enc.stdin.write(img.tobytes())
    node.wait()
    if enc:
        enc.stdin.close()
        enc.wait()
    print("wrote", OUT)


if __name__ == "__main__":
    main()
