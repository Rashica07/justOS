#!/usr/bin/env python3
"""Sneak-peek videos of justOS features, 9:16, 60 fps, no audio (add a sound on TikTok).

Each scene is an HTML page in this folder (bar.html, apps.html, theme.html) that
draws one frame for a given time; Chromium (Playwright) screenshots it and
ffmpeg encodes. Frames with fast motion get real motion blur: the average of
several sub-frames, as many as the page asks for in subframes(t).

Usage: python3 tools/assets/sneakpeek/scenes/video.py <pointer|bar|apps|theme> [out.mp4]
Env:   FRAMES=1.0,2.5  write those frames as PNG and stop
       WALL=enrosadira  wallpaper (rootfs/system/gui/wallpapers)
"""
import io, json, os, re, struct, subprocess, sys, tempfile
import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "../../../.."))
sys.path.insert(0, os.path.join(ROOT, "tools/assets"))
import qoi  # noqa: E402

W, H, FPS = 1080, 1920, 60
ICONS = os.path.join(ROOT, "tools/assets/src/ticly-sequoia")
SHOTS = os.path.join(ROOT, "docs/screenshots/readme")


def url(p):
    return "file://" + os.path.abspath(p)


def icon(n):
    return url(os.path.join(ICONS, f"justos-{n}.png"))


def shot(n):
    return url(os.path.join(SHOTS, n))


def lucide_table():
    src = open(os.path.join(ROOT, "system/libs/arcc-core/src/ui/icons.rs")).read()
    return {n: int(c, 16) for n, c in re.findall(r'\("([a-z0-9-]+)", \'\\u\{([0-9a-f]+)\}\'\)', src)}


SCENES = {
    "pointer": dict(duration=16.0, caption=["The pointer", "becomes the edge."], captionTop=200, urlTop=1720,
                    t={"caption": .10, "url": .9}),
    "bar": dict(duration=16.0, caption=["One bar.", "It becomes everything."], captionTop=330, urlTop=1350,
                t={"caption": .10, "url": .9},
                dock=[icon(n) for n in ["files", "notes", "calendar", "photos", "music", "store", "settings", "trash"]],
                launcher=icon("launcher"), notes=icon("notes")),
    "apps": dict(duration=16.0, caption=["It runs the apps", "you already use"], captionTop=300, urlTop=1530,
                 t={"caption": .10, "url": .9},
                 apps=[{"src": shot("app-firefox.jpg"), "name": "Firefox", "sub": "Preinstalled"},
                       {"src": shot("app-excel.jpg"), "name": "Microsoft Excel", "sub": "Windows app, through Wine"},
                       {"src": shot("app-gimp.jpg"), "name": "GIMP", "sub": "From the Store"},
                       {"src": shot("app-blender.jpg"), "name": "Blender", "sub": "From the Store"}]),
    "theme": dict(duration=16.0, caption=["Light or dark.", "Your call."], captionTop=330, urlTop=1500,
                  t={"caption": .10, "url": .9},
                  pairs=[{"dark": shot("calendar.jpg"), "light": shot("calendar-light.jpg"), "name": "Calendar"},
                         {"dark": shot("store.jpg"), "light": shot("store-light.jpg"), "name": "Store"},
                         {"dark": shot("split-view.jpg"), "light": shot("split-view-light.jpg"),
                          "name": "Settings and Files"}]),
}


def wallpaper(tmp):
    name = os.environ.get("WALL", "enrosadira")
    w, h, rgba = qoi.decode(open(os.path.join(ROOT, f"rootfs/system/gui/wallpapers/{name}.qoi"), "rb").read())
    p = os.path.join(tmp, "wall.png")
    Image.frombytes("RGBA", (w, h), bytes(rgba)).convert("RGB").save(p)
    return url(p)


def run_node(payload):
    env = dict(os.environ, NODE_PATH=subprocess.run(["npm", "root", "-g"], capture_output=True, text=True).stdout.strip())
    p = subprocess.Popen(["node", os.path.join(HERE, "shots.js")], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)
    p.stdin.write(json.dumps(payload).encode())
    p.stdin.close()
    return p


def main():
    scene = sys.argv[1]
    out = sys.argv[2] if len(sys.argv) > 2 else os.path.join(ROOT, f"justos-{scene}.mp4")
    cfg = dict(SCENES[scene], wall=wallpaper(tempfile.mkdtemp()), url="justos.dev", lucide=lucide_table())
    page = url(os.path.join(HERE, f"{scene}.html"))
    debug = os.environ.get("FRAMES")
    times = [float(x) for x in debug.split(",")] if debug else [i / FPS for i in range(int(cfg["duration"] * FPS))]

    p = run_node({"cfg": cfg, "page": page, "times": times, "plan": True})
    counts = json.loads(p.stdout.read())
    p.wait()
    shutter = 0.5 / FPS
    plan = [[t] if n <= 1 else [t - shutter / 2 + shutter * (j + .5) / n for j in range(n)]
            for t, n in zip(times, counts)]
    p = run_node({"cfg": cfg, "page": page, "times": [x for s in plan for x in s]})

    def grab():
        n = struct.unpack("<I", p.stdout.read(4))[0]
        return np.asarray(Image.open(io.BytesIO(p.stdout.read(n))).convert("RGB"), np.float32)

    enc = None
    if not debug:
        enc = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24",
                                "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-c:v", "libx264", "-preset", "slow",
                                "-crf", "14", "-pix_fmt", "yuv420p", "-movflags", "+faststart", out],
                               stdin=subprocess.PIPE)
    for t, sub in zip(times, plan):
        img = (sum(grab() for _ in sub) / len(sub) + .5).astype(np.uint8)
        if debug:
            Image.fromarray(img).save(f"{out}.{t:05.2f}.png")
        else:
            enc.stdin.write(img.tobytes())
    p.wait()
    if enc:
        enc.stdin.close()
        enc.wait()
    print("wrote", out, f"({sum(map(len, plan))} screenshots)")


if __name__ == "__main__":
    main()
