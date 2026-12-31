#!/usr/bin/env python3
"""Render short sneak-peek videos of the justOS app icons.

Usage: python3 tools/assets/sneakpeek/render.py [out_dir]
Needs Pillow, numpy and ffmpeg.
"""
import glob, math, os, subprocess, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../.."))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "docs/brand/sneakpeek")
os.makedirs(OUT, exist_ok=True)
FPS = 60
BG = (20, 20, 20)
CREAM = (242, 239, 230)
FONT = "/usr/share/fonts/opentype/inter/Inter-Medium.otf"

# --- assets -----------------------------------------------------------------
ICON_DIR = os.path.join(ROOT, "tools/assets/src/ticly-sequoia")
ORDER = ["files", "settings", "terminal", "photos", "music", "calendar", "notes",
         "store", "calculator", "clock", "paint", "magnifier", "recorder",
         "text-editor", "activity", "info", "disks", "snipping", "reminders",
         "emoji", "link", "trash", "launcher"]
ICONS = [(n, Image.open(os.path.join(ICON_DIR, f"justos-{n}.png")).convert("RGBA")) for n in ORDER]
NAMES = {"text-editor": "Text Editor", "snipping": "Snipping Tool", "launcher": "Launcher"}


def label(n):
    return NAMES.get(n, n.replace("-", " ").title())


def load_logo():
    b = np.array(Image.open(os.path.join(ROOT, "docs/brand/justos-banner.png")).convert("RGB")).astype(float)
    b = b[240:425, 297:982]
    a = np.clip((b.max(2) - 20) / 200.0, 0, 1)
    rgb = np.clip((b - 20 * (1 - a[..., None])) / np.maximum(a[..., None], 1e-3), 0, 255)
    img = np.dstack([rgb, a * 255]).astype(np.uint8)
    return Image.fromarray(img, "RGBA")


LOGO = load_logo()                           # mark + wordmark
MARK = LOGO.crop((0, 0, 185, LOGO.height))   # just the four-tile mark


# --- easing -----------------------------------------------------------------
def clamp(x, a=0.0, b=1.0):
    return max(a, min(b, x))


def spring(t, damp=7.0, freq=2.2):
    """0 -> 1 with a little overshoot."""
    if t <= 0:
        return 0.0
    if t >= 2.5:
        return 1.0
    return 1 - math.exp(-damp * t) * math.cos(2 * math.pi * freq * t)


def ease_out(t):
    t = clamp(t)
    return 1 - (1 - t) ** 3


def ease_in_out(t):
    t = clamp(t)
    return 4 * t ** 3 if t < .5 else 1 - (-2 * t + 2) ** 3 / 2


# --- drawing helpers --------------------------------------------------------
def paste(canvas, img, cx, cy, size, alpha=1.0, rot=0.0):
    if size < 2 or alpha <= 0:
        return
    s = max(2, int(round(size * img.width / max(img.width, img.height))))
    h = max(2, int(round(size * img.height / max(img.width, img.height))))
    im = img.resize((s, h), Image.LANCZOS)
    if rot:
        im = im.rotate(rot, resample=Image.BICUBIC, expand=True)
    if alpha < 1:
        a = im.getchannel("A").point(lambda v: int(v * alpha))
        im.putalpha(a)
    canvas.alpha_composite(im, (int(cx - im.width / 2), int(cy - im.height / 2)))


def text(canvas, s, cx, cy, size, alpha=1.0, color=CREAM):
    if alpha <= 0:
        return
    f = ImageFont.truetype(FONT, size)
    layer = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    d = ImageDraw.Draw(layer)
    w = d.textlength(s, font=f)
    d.text((cx - w / 2, cy), s, font=f, fill=color + (int(255 * alpha),), anchor="lm")
    canvas.alpha_composite(layer)


def glow(w, h, cx, cy, r, color=(255, 90, 40), strength=0.18):
    y, x = np.ogrid[:h, :w]
    d = np.exp(-(((x - cx) ** 2 + (y - cy) ** 2) / (2 * r * r)))
    base = np.empty((h, w, 3), float)
    base[:] = BG
    base += d[..., None] * (np.array(color) - np.array(BG)) * strength
    return Image.fromarray(np.clip(base, 0, 255).astype(np.uint8), "RGB").convert("RGBA")


def encode(name, w, h, seconds, frame_fn):
    path = os.path.join(OUT, name)
    p = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24",
                          "-s", f"{w}x{h}", "-r", str(FPS), "-i", "-", "-c:v", "libx264",
                          "-preset", "slow", "-crf", "17", "-pix_fmt", "yuv420p",
                          "-movflags", "+faststart", path], stdin=subprocess.PIPE)
    n = int(seconds * FPS)
    for i in range(n):
        p.stdin.write(frame_fn(i / FPS).convert("RGB").tobytes())
    p.stdin.close()
    p.wait()
    print("wrote", path)


# --- 1. grid: icons pop in as a wave, gather, logo --------------------------
def grid_video():
    W = H = 1080
    cols, rows, cell = 5, 4, 188
    icons = ICONS[:20]
    ox = W / 2 - (cols - 1) * cell / 2
    oy = H / 2 - (rows - 1) * cell / 2
    bg = glow(W, H, W / 2, H / 2, 520, strength=0.10)

    def frame(t):
        c = bg.copy()
        gather = ease_in_out((t - 4.2) / 0.9)
        for i, (_, im) in enumerate(icons):
            r, k = divmod(i, cols)
            x, y = ox + k * cell, oy + r * cell
            delay = 0.25 + (r + k) * 0.11
            s = spring(t - delay)
            # gentle float while on screen
            y += math.sin(t * 2.0 + i * 0.7) * 4 * clamp(t - delay)
            # gather toward center and vanish
            x += (W / 2 - x) * gather
            y += (H / 2 - y) * gather
            size = 150 * s * (1 - gather)
            paste(c, im, x, y, size, alpha=clamp((t - delay) * 6) * (1 - gather ** 2))
        lt = t - 4.9
        if lt > 0:
            s = spring(lt * 0.9, damp=6, freq=1.6)
            paste(c, LOGO, W / 2, H / 2 - 20, 620 * (0.85 + 0.15 * s), alpha=clamp(lt * 3))
            text(c, "sneak peek", W / 2, H / 2 + 150, 40, alpha=clamp((lt - 0.5) * 2.5) * 0.7)
        return c

    encode("justos-icons-grid.mp4", W, H, 8.0, frame)


# --- 2. spotlight: one icon at a time with its name -------------------------
def spotlight_video():
    W = H = 1080
    pick = ["files", "settings", "terminal", "photos", "music", "calendar", "notes", "store", "paint", "clock"]
    icons = [(n, im) for n, im in ICONS if n in pick]
    icons.sort(key=lambda x: pick.index(x[0]))
    slot = 0.8
    intro = 0.4
    end = intro + slot * len(icons)
    bg = glow(W, H, W / 2, H / 2 - 40, 420, strength=0.13)

    def frame(t):
        c = bg.copy()
        k = int((t - intro) // slot)
        if 0 <= k < len(icons) and t < end:
            n, im = icons[k]
            lt = t - intro - k * slot
            s = spring(lt * 1.2, damp=6.5, freq=1.8)
            out = ease_in_out((lt - slot + 0.18) / 0.18)
            rot = (1 - s) * 18 * (1 if k % 2 else -1)
            paste(c, im, W / 2, H / 2 - 50 - out * 40, 340 * s * (1 - 0.3 * out), alpha=1 - out, rot=rot)
            text(c, label(n), W / 2, H / 2 + 200 + (1 - ease_out(lt * 4)) * 20, 56,
                 alpha=clamp(lt * 5) * (1 - out))
            # progress dots
            for j in range(len(icons)):
                d = ImageDraw.Draw(c)
                x = W / 2 + (j - (len(icons) - 1) / 2) * 26
                col = (255, 90, 40, 255) if j == k else (242, 239, 230, 70)
                d.ellipse((x - 5, H - 105, x + 5, H - 95), fill=col)
        lt = t - end
        if lt > 0:
            s = spring(lt * 0.9, damp=6, freq=1.6)
            paste(c, LOGO, W / 2, H / 2 - 20, 620 * (0.85 + 0.15 * s), alpha=clamp(lt * 3))
            text(c, "sneak peek", W / 2, H / 2 + 150, 40, alpha=clamp((lt - 0.5) * 2.5) * 0.7)
        return c

    encode("justos-icons-spotlight.mp4", W, H, end + 2.6, frame)


# --- 3. vertical marquee (9:16, loops seamlessly) ---------------------------
def marquee_video():
    W, H = 1080, 1920
    cols, cell, size = 4, 250, 200
    per = len(ICONS)
    loop = 8.0
    period = per * cell  # one full column cycle
    bg = Image.new("RGBA", (W, H), BG + (255,))
    # vertical fade mask at edges + darken behind logo
    y = np.linspace(0, 1, H)
    fade = np.clip(np.minimum(y, 1 - y) / 0.12, 0, 1)
    shade = 1 - 0.94 * np.exp(-(np.abs(y - 0.5) / 0.115) ** 4)  # flat dark band behind logo
    m = (fade * shade)[:, None].repeat(W, 1)
    over = Image.fromarray(np.dstack([np.full((H, W, 3), BG, np.uint8),
                                      ((1 - m) * 255).astype(np.uint8)]), "RGBA")

    def frame(t):
        c = bg.copy()
        for k in range(cols):
            x = W / 2 + (k - (cols - 1) / 2) * cell
            dirn = 1 if k % 2 else -1
            off = (dirn * period * t / loop) % period  # whole cycle per loop -> seamless
            start = (k * 7) % per
            for j in range(-1, H // cell + 2):
                yy = j * cell + (off % cell) - cell / 2
                idx = (start + j - int(off // cell)) % per
                paste(c, ICONS[idx][1], x, yy, size)
        c.alpha_composite(over)
        paste(c, LOGO, W / 2, H / 2, 700)
        return c

    encode("justos-icons-marquee-9x16.mp4", W, H, loop, frame)


if __name__ == "__main__":
    which = set(sys.argv[2:]) or {"grid", "spotlight", "marquee"}
    if "grid" in which:
        grid_video()
    if "spotlight" in which:
        spotlight_video()
    if "marquee" in which:
        marquee_video()
