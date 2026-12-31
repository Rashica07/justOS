#!/usr/bin/env python3
"""9:16 "icon reveal" loop: a 5x4 grid of justOS icons that drops in from a
blurred close-up, springs past its size and settles, under a caption set in
Allo, with justos.dev underneath. One cycle is 8 beats at 120 BPM.

Rendering notes (why it looks smooth):
  * one damped spring drives the whole zoom, so speed never jumps;
  * every icon is drawn with a float affine transform from a mip level,
    so size and position change continuously (no integer stepping);
  * real motion blur: fast frames are the average of several sub-frames.

Usage: python3 tools/assets/sneakpeek/infinity.py [out.mp4]
Env:   CAPTION="line one|line two"  URL=justos.dev  CYCLES=2  FRAMES=0.1,0.5 (debug PNGs)
"""
import math, os, subprocess, sys
from multiprocessing import Pool
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../.."))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "justos-icons-reveal.mp4")
W, H, FPS = 1080, 1920, 60
CYCLE = 4.0
CYCLES = int(os.environ.get("CYCLES", "2"))
CAPTION = os.environ.get("CAPTION", "A first look at the|new justOS icons").split("|")
URL = os.environ.get("URL", "justos.dev")
ALLO = os.path.join(ROOT, "tools/assets/fonts/Allo.ttf")
INK = (17, 17, 17)

ICON_DIR = os.path.join(ROOT, "tools/assets/src/ticly-sequoia")
GRID = ["files", "calendar", "photos", "music", "store",
        "notes", "settings", "terminal", "calculator", "clock",
        "paint", "magnifier", "recorder", "activity", "reminders",
        "info", "disks", "snipping", "text-editor", "emoji"]
COLS, ROWS = 5, 4
CELL, ICON = 186, 140
CX, CY = W / 2, 1050


# --------------------------------------------------------------------------- icons + mips
def build_mips(im):
    mips, s = [], im.width
    cur = im
    while s >= 12:
        mips.append(cur)
        s = int(s * 0.8)
        cur = im.resize((s, s), Image.LANCZOS)
    return mips[::-1]  # small -> big


MIPS = [build_mips(Image.open(os.path.join(ICON_DIR, f"justos-{n}.png")).convert("RGBA")) for n in GRID]


def pick_mip(k, size):
    for m in MIPS[k]:
        if m.width >= size:
            return m
    return MIPS[k][-1]


# --------------------------------------------------------------------------- motion
def clamp(x, a=0.0, b=1.0):
    return max(a, min(b, x))


def ease_expo(t):
    t = clamp(t)
    return 1.0 if t >= 1 else 1 - 2 ** (-10 * t)


Z0 = 3.4          # start: camera close to the grid
ZETA = 0.5        # damping: ~0.63 undershoot, ~1.06 overshoot
PERIOD = 1.04     # s, damped period -> deepest point at ~0.52 s
T0 = 0.06         # tiny white lead-in, like the reference


def spring_zoom(u):
    """Damped spring from Z0 to 1, starting at rest. u = seconds since start."""
    if u <= 0:
        return Z0
    wd = 2 * math.pi / PERIOD
    wn = wd / math.sqrt(1 - ZETA ** 2)
    a = ZETA * wn
    return 1 + (Z0 - 1) * math.exp(-a * u) * (math.cos(wd * u) + a / wd * math.sin(wd * u))


def icon_state(k, lt):
    """Centre x, y, size, alpha, defocus blur for icon k at cycle time lt."""
    r, c = divmod(k, COLS)
    dx = (c - (COLS - 1) / 2) * CELL
    dy = (r - (ROWS - 1) / 2) * CELL
    d = math.hypot(dx, dy) / math.hypot(2 * CELL, 1.5 * CELL)   # 0 centre .. 1 corners
    u = lt - T0 - 0.075 * d                                       # ripple: centre lands first
    if u < 0:
        return None
    z = spring_zoom(u)
    far = clamp((z - 1) / (Z0 - 1))                               # 1 at start, 0 once in place
    spread = 1 + 0.55 * far * d                                   # outer icons trail further out
    x = CX + dx * z * spread
    y = CY + dy * z * spread
    size = ICON * z * (1 + 0.25 * far * d)
    alpha = ease_expo(u / 0.32)
    blur = 22 * far ** 1.3 * min(z, 2.2) / 2.2 + 6 * far * d
    return x, y, size, alpha, blur


def draw_icon(canvas, k, x, y, size, alpha, blur):
    if size < 3 or alpha <= 0.003:
        return
    pad = int(math.ceil(blur * 2.6)) + 2
    x0, y0 = x - size / 2 - pad, y - size / 2 - pad
    X0, Y0 = math.floor(x0), math.floor(y0)
    pw, ph = int(math.ceil(size)) + 2 * pad + 2, int(math.ceil(size)) + 2 * pad + 2
    if X0 > W or Y0 > H or X0 + pw < 0 or Y0 + ph < 0:
        return
    src = pick_mip(k, size)
    sc = size / src.width
    ox, oy = X0 - (x - size / 2), Y0 - (y - size / 2)  # patch origin relative to icon top-left
    patch = src.transform((pw, ph), Image.AFFINE, (1 / sc, 0, ox / sc, 0, 1 / sc, oy / sc), Image.BICUBIC)
    if blur > 0.25:
        patch = patch.filter(ImageFilter.GaussianBlur(blur))
    if alpha < 0.999:
        patch.putalpha(patch.getchannel("A").point(lambda v: int(v * alpha + 0.5)))
    cx0, cy0 = max(0, -X0), max(0, -Y0)
    cx1, cy1 = min(pw, W - X0), min(ph, H - Y0)
    if cx1 > cx0 and cy1 > cy0:
        canvas.alpha_composite(patch.crop((cx0, cy0, cx1, cy1)), (X0 + cx0, Y0 + cy0))


# --------------------------------------------------------------------------- type (Allo)
def allo(size, weight):
    f = ImageFont.truetype(ALLO, size)
    f.set_variation_by_axes([32, weight])  # opsz, wght
    return f


def word_strip(text, f, tracking, color):
    """Render a word with letter-spacing; returns (image, pad, width)."""
    pad = 60
    adv = [f.getlength(text[:i]) + i * tracking for i in range(len(text) + 1)]
    w = adv[-1] - tracking
    asc, desc = f.getmetrics()
    im = Image.new("RGBA", (int(w) + 2 * pad, asc + desc + 2 * pad), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    for i, ch in enumerate(text):
        d.text((pad + adv[i], pad), ch, font=f, fill=color + (255,))
    return im, pad, w


CAP_SIZE, CAP_W = 80, 800
CAP_FONT = allo(CAP_SIZE, CAP_W)
CAP_TRACK = -0.02 * CAP_SIZE
CAP_LINE = 92
URL_FONT = allo(46, 600)


def layout_caption():
    words = []  # (img, pad, x, y, order)
    top = CY - ROWS * CELL / 2 - 120 - CAP_LINE * len(CAPTION)
    space = CAP_FONT.getlength(" ") + CAP_TRACK
    n = 0
    for li, line in enumerate(CAPTION):
        strips = [word_strip(w, CAP_FONT, CAP_TRACK, INK) for w in line.split()]
        total = sum(s[2] for s in strips) + space * (len(strips) - 1)
        x = W / 2 - total / 2
        for im, pad, w in strips:
            words.append((im, pad, x, top + li * CAP_LINE, n))
            x += w + space
            n += 1
    return words


CAP_WORDS = layout_caption()
URL_IMG = word_strip(URL, URL_FONT, -0.01 * 46, (120, 120, 120))
URL_Y = CY + ROWS * CELL / 2 + 70


def place(canvas, im, x, y, alpha=1.0, blur=0.0):
    if alpha <= 0.003:
        return
    if blur > 0.25:
        im = im.filter(ImageFilter.GaussianBlur(blur))
    X, Y = math.floor(x), math.floor(y)
    fx, fy = x - X, y - Y
    if fx > 0.004 or fy > 0.004:
        im = im.transform((im.width + 1, im.height + 1), Image.AFFINE, (1, 0, -fx, 0, 1, -fy), Image.BICUBIC)
    if alpha < 0.999:
        im = im.copy()
        im.putalpha(im.getchannel("A").point(lambda v: int(v * alpha + 0.5)))
    canvas.alpha_composite(im, (X, Y))


def text_in(t, start, dur=0.9, rise=34, blur0=14):
    e = ease_expo((t - start) / dur)
    a = clamp((t - start) / (dur * 0.45))
    return a * a * (3 - 2 * a), rise * (1 - e), blur0 * (1 - e)


# --------------------------------------------------------------------------- frame
def draw_scene(t):
    lt = t % CYCLE
    first = t < CYCLE
    c = Image.new("RGBA", (W, H), (255, 255, 255, 255))
    for k in range(len(GRID)):
        s = icon_state(k, lt)
        if s:
            draw_icon(c, k, *s)
    # caption + url enter once, then stay
    for im, pad, x, y, n in CAP_WORDS:
        if first:
            a, dy, b = text_in(t, 0.10 + n * 0.06)
        else:
            a, dy, b = 1, 0, 0
        place(c, im, x - pad, y - pad + dy, a, b)
    im, pad, w = URL_IMG
    a, dy, b = text_in(t, 0.95, 0.8, 18, 8) if first else (1, 0, 0)
    place(c, im, W / 2 - w / 2 - pad, URL_Y - pad + dy, a, b)
    return c


def speed(lt):
    """|d zoom/dt| of the centre icon, to decide how many motion-blur sub-frames."""
    h = 1 / 240
    return abs(spring_zoom(lt - T0 + h) - spring_zoom(lt - T0 - h)) / (2 * h)


SHUTTER = 0.5 / FPS  # 180 degree shutter


def frame(i):
    t = i / FPS
    v = speed(t % CYCLE)
    n = 1 if v < 0.15 else min(10, 2 + int(v * 1.6))
    if n == 1:
        return draw_scene(t).convert("RGB").tobytes()
    acc = np.zeros((H, W, 3), np.float32)
    for j in range(n):
        tj = t - SHUTTER / 2 + SHUTTER * (j + 0.5) / n
        acc += np.asarray(draw_scene(tj).convert("RGB"), np.float32)
    return (acc / n + 0.5).astype(np.uint8).tobytes()


def main():
    n = int(CYCLE * CYCLES * FPS)
    if os.environ.get("FRAMES"):
        for t in map(float, os.environ["FRAMES"].split(",")):
            Image.frombytes("RGB", (W, H), frame(int(round(t * FPS)))).save(f"{OUT}.{t:05.2f}.png")
        return
    p = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24",
                          "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-c:v", "libx264", "-preset", "slow",
                          "-crf", "14", "-pix_fmt", "yuv420p", "-movflags", "+faststart", OUT],
                         stdin=subprocess.PIPE)
    with Pool() as pool:
        for b in pool.imap(frame, range(n), chunksize=4):
            p.stdin.write(b)
    p.stdin.close()
    p.wait()
    print("wrote", OUT)


if __name__ == "__main__":
    main()
