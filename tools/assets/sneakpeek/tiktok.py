#!/usr/bin/env python3
"""Vertical (9:16) sneak-peek of the justOS icons, cut to a 120 BPM grid so a
trending TikTok sound can be laid on top.

Usage: python3 tools/assets/sneakpeek/tiktok.py [out.mp4]
Needs Pillow, numpy and ffmpeg. The video has no audio track on purpose.
"""
import math, os, subprocess, sys
from multiprocessing import Pool
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../.."))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "justos-icons-tiktok.mp4")
W, H, FPS = 1080, 1920, 60
CX, CY = W / 2, H / 2
INK = (17, 17, 17)
ORANGE = (255, 90, 31)
WHITE = (255, 255, 255)
FONT = "/usr/share/fonts/opentype/inter/InterDisplay-Medium.otf"
BEAT = 0.5  # 120 BPM

# --------------------------------------------------------------------------- assets
ICON_DIR = os.path.join(ROOT, "tools/assets/src/ticly-sequoia")


def icon(n):
    return Image.open(os.path.join(ICON_DIR, f"justos-{n}.png")).convert("RGBA")


GRID = ["files", "settings", "terminal", "photos",
        "music", "calendar", "notes", "store",
        "calculator", "clock", "paint", "magnifier",
        "recorder", "text-editor", "activity", "info",
        "disks", "snipping", "reminders", "emoji"]
CUTS = ["files", "settings", "terminal", "photos", "music", "calendar",
        "notes", "store", "paint", "clock", "calculator", "magnifier"]
DOCK = ["files", "photos", "music", "terminal", "store", "notes", "settings"]
NAMES = {"text-editor": "Text Editor", "snipping": "Snipping Tool", "magnifier": "Magnifier"}
ICONS = {n: icon(n) for n in set(GRID + CUTS + DOCK)}


def label(n):
    return NAMES.get(n, n.replace("-", " ").title())


def load_wordmark():
    b = np.array(Image.open(os.path.join(ROOT, "docs/brand/justos-banner.png")).convert("RGB")).astype(float)
    b = b[236:430, 480:990]
    a = np.clip((b.max(2) - 20) / 200.0, 0, 1)
    orange = (b[..., 0] - b[..., 2]) > 90
    rgb = np.empty_like(b)
    rgb[:] = INK
    rgb[orange] = ORANGE
    return Image.fromarray(np.dstack([rgb, a * 255]).astype(np.uint8), "RGBA")


WORDMARK = load_wordmark()  # in banner pixels: left edge at x=480, top at y=236
BANNER_TILE, BANNER_MARK_L, BANNER_MARK_T = 68.0, 307.0, 251.0


def make_gray_bg():
    y, x = np.mgrid[0:H, 0:W].astype(float)
    v = 150 + 65 * np.exp(-((x - 0.45 * W) / (0.32 * W)) ** 2)        # light column
    v += 20 * (y / H)                                                     # lighter towards bottom
    v -= 55 * np.exp(-(((x - 0.9 * W) / 180) ** 2 + ((y - 0.07 * H) / 220) ** 2))  # dark blob
    v += 25 * np.exp(-(((x - 0.15 * W) / 260) ** 2 + ((y - 0.85 * H) / 300) ** 2))
    img = np.clip(np.dstack([v - 1, v - 2, v]), 0, 255).astype(np.uint8)
    return Image.fromarray(img, "RGB").filter(ImageFilter.GaussianBlur(30)).convert("RGBA")


GRAY_BG = make_gray_bg()
WHITE_BG = Image.new("RGBA", (W, H), WHITE + (255,))


# --------------------------------------------------------------------------- easing
def clamp(x, a=0.0, b=1.0):
    return max(a, min(b, x))


def lerp(a, b, t):
    return a + (b - a) * t


def ease_out(t):
    t = clamp(t)
    return 1 - (1 - t) ** 3


def ease_in(t):
    t = clamp(t)
    return t ** 3


def ease_expo(t):
    t = clamp(t)
    return 1.0 if t >= 1 else 1 - 2 ** (-10 * t)


def ease_io(t):
    t = clamp(t)
    return 4 * t ** 3 if t < .5 else 1 - (-2 * t + 2) ** 3 / 2


def spring(t, damp=8.0, freq=1.9):
    if t <= 0:
        return 0.0
    return 1 - math.exp(-damp * t) * math.cos(2 * math.pi * freq * t)


def stepper(t, keys, dur=0.28, ease=None):
    """keys: [(time, value)] -> value eased from the previous key at each time."""
    v = keys[0][1]
    for i in range(1, len(keys)):
        tk, val = keys[i]
        if t < tk:
            break
        v = lerp(v, val, (ease or ease_io)((t - tk) / dur))
    return v


def mix(c1, c2, t):
    return tuple(int(round(lerp(a, b, t))) for a, b in zip(c1, c2))


# --------------------------------------------------------------------------- drawing
_tile_cache = {}


def tile_img(kind, s, color):
    s = max(2, int(round(s)))
    key = (kind, s, color)
    if key in _tile_cache:
        return _tile_cache[key]
    k = 4
    S = s * k
    m = Image.new("L", (S, S), 0)
    d = ImageDraw.Draw(m)
    r_small = max(1, int(S * 0.14))
    if kind == "circle":
        d.ellipse((0, 0, S - 1, S - 1), fill=255)
    else:
        d.rounded_rectangle((0, 0, S - 1, S - 1), radius=r_small, fill=255)
        if kind == "tl":   # quarter disc, round corner top-left
            d.rectangle((0, 0, S, S), fill=0)
            d.pieslice((0, 0, 2 * S - 1, 2 * S - 1), 180, 270, fill=255)
        elif kind == "br":  # quarter disc, round corner bottom-right
            d.rectangle((0, 0, S, S), fill=0)
            d.pieslice((-S, -S, S - 1, S - 1), 0, 90, fill=255)
    m = m.resize((s, s), Image.LANCZOS)
    im = Image.new("RGBA", (s, s), color + (255,))
    im.putalpha(m)
    if len(_tile_cache) > 4000:
        _tile_cache.clear()
    _tile_cache[key] = im
    return im


KINDS = ["tl", "sq", "circle", "br"]           # TL, TR, BL, BR
KIND_COLOR = [INK, INK, ORANGE, INK]


def draw_tile(c, kind, x, y, s, color, alpha=1.0):
    if s < 1 or alpha <= 0:
        return
    im = tile_img(kind, s, color)
    if alpha < 1:
        im = im.copy()
        im.putalpha(im.getchannel("A").point(lambda v: int(v * alpha)))
    place_sub(c, im, x - im.width / 2, y - im.height / 2)


def mark_positions(cx, cy, s):
    o = s * 0.54
    return [(cx - o, cy - o), (cx + o, cy - o), (cx - o, cy + o), (cx + o, cy + o)]


def paste(c, img, x, y, size, alpha=1.0, rot=0.0):
    if size < 2 or alpha <= 0:
        return
    im = img.resize((int(size), int(size * img.height / img.width)), Image.LANCZOS)
    if rot:
        im = im.rotate(rot, resample=Image.BICUBIC, expand=True)
    if alpha < 1:
        im.putalpha(im.getchannel("A").point(lambda v: int(v * alpha)))
    place_sub(c, im, x - im.width / 2, y - im.height / 2)


_font_cache = {}
_word_cache = {}


def font(size):
    if size not in _font_cache:
        _font_cache[size] = ImageFont.truetype(FONT, size)
    return _font_cache[size]


def word_img(text, size, color):
    key = (text, size, color)
    if key not in _word_cache:
        f = font(size)
        pad = 90  # room for the blur so it never gets clipped
        w = int(f.getlength(text)) + 2 * pad
        im = Image.new("RGBA", (w, size * 2 + 2 * pad), (0, 0, 0, 0))
        ImageDraw.Draw(im).text((pad, pad + size), text, font=f, fill=color + (255,), anchor="lm")
        _word_cache[key] = (im, pad)
    return _word_cache[key]


def draw_word(c, text, size, color, x_left, cy, alpha=1.0, blur=0.0, dy=0.0):
    if alpha <= 0.01:
        return
    im, pad = word_img(text, size, color)
    if blur > 0.3:
        im = im.filter(ImageFilter.GaussianBlur(blur))
    if alpha < 1:
        im = im.copy()
        im.putalpha(im.getchannel("A").point(lambda v: int(v * alpha)))
    place_sub(c, im, x_left - pad, cy + dy - pad - size)


def place_sub(c, im, x, y):
    """Composite at a fractional position so slow moves glide instead of stepping."""
    ix, iy = math.floor(x), math.floor(y)
    fx, fy = x - ix, y - iy
    if fx > 0.01 or fy > 0.01:
        im = im.transform((im.width + 1, im.height + 1), Image.AFFINE, (1, 0, -fx, 0, 1, -fy), Image.BILINEAR)
    c.alpha_composite(im, (ix, iy))


def text_w(words, size):
    f = font(size)
    sp = f.getlength(" ")
    return sum(f.getlength(w) for w, _ in words) + sp * (len(words) - 1)


CURSOR_PTS = [(0, 0), (0, 46), (11, 36), (19, 55), (27, 51), (19, 33), (33, 33)]


def cursor_img(scale):
    k = 4
    s = 1.45 * scale * k
    pts = [(x * s + 8 * k, y * s + 8 * k) for x, y in CURSOR_PTS]
    size = (int(60 * s / k * k) + 16 * k, int(70 * s / k * k) + 16 * k)
    im = Image.new("RGBA", size, (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.polygon(pts, fill=(0, 0, 0, 255), outline=(255, 255, 255, 255), width=int(3.2 * k * scale))
    sh = Image.new("RGBA", size, (0, 0, 0, 0))
    ImageDraw.Draw(sh).polygon([(x + 3 * k, y + 5 * k) for x, y in pts], fill=(0, 0, 0, 70))
    sh = sh.filter(ImageFilter.GaussianBlur(4 * k))
    sh.alpha_composite(im)
    return sh.resize((size[0] // k, size[1] // k), Image.LANCZOS)


def draw_cursor(c, x, y, scale=1.0, alpha=1.0):
    if alpha <= 0:
        return
    im = cursor_img(scale)
    if alpha < 1:
        im.putalpha(im.getchannel("A").point(lambda v: int(v * alpha)))
    c.alpha_composite(im, (int(x - 8), int(y - 8)))


def frame_blur(img, r):
    if r < 0.5:
        return img
    small = img.resize((W // 2, H // 2), Image.BILINEAR).filter(ImageFilter.GaussianBlur(r / 2))
    return small.resize((W, H), Image.BILINEAR)


# perspective -----------------------------------------------------------------
FOCAL = 2000.0


def project(px, py, rx, ry, scale, ox=0.0, oy=0.0):
    x, y = (px - CX) * scale, (py - CY) * scale
    z = 0.0
    cy_, sy_ = math.cos(ry), math.sin(ry)
    x, z = x * cy_ + z * sy_, -x * sy_ + z * cy_
    cx_, sx_ = math.cos(rx), math.sin(rx)
    y, z = y * cx_ - z * sx_, y * sx_ + z * cx_
    f = FOCAL / (FOCAL + z)
    return CX + ox + x * f, CY + oy + y * f


def coeffs(dst, src):
    A, B = [], []
    for (x, y), (X, Y) in zip(dst, src):
        A.append([x, y, 1, 0, 0, 0, -X * x, -X * y])
        A.append([0, 0, 0, x, y, 1, -Y * x, -Y * y])
        B += [X, Y]
    return np.linalg.solve(np.array(A, float), np.array(B, float)).tolist()


def warp(layer, rx, ry, scale, ox=0.0, oy=0.0):
    src = [(0, 0), (W, 0), (W, H), (0, H)]
    dst = [project(x, y, rx, ry, scale, ox, oy) for x, y in src]
    return layer.transform((W, H), Image.PERSPECTIVE, coeffs(dst, src), Image.BICUBIC)


# --------------------------------------------------------------------------- headline scenes
TEXT = 82
PADX, PADY = 64, 118
BR = 20  # bracket size
LEAD = 0.14  # frame and layout start moving a little before each word lands


class Line:
    def __init__(self, words, t_in, t_out):
        self.words = words  # [(text, color, t)]
        self.t_in, self.t_out = t_in, t_out

    def widths(self):
        return [text_w([(w, c) for w, c, _ in self.words[:k]], TEXT) for k in range(1, len(self.words) + 1)]

    def draw(self, c, t, cy=CY):
        if t < self.t_in or t > self.t_out + 0.35:
            return
        ws = self.widths()
        keys = [(self.words[0][2] - LEAD, ws[0])] + [(self.words[k][2] - LEAD, ws[k]) for k in range(1, len(ws))]
        tw = stepper(t, keys, 0.6, ease_expo)
        x = CX - tw / 2
        f = font(TEXT)
        out = ease_io((t - self.t_out) / 0.35)
        for w, col, tw_in in self.words:
            if t >= tw_in:
                e = ease_expo((t - tw_in) / 0.7)
                draw_word(c, w, TEXT, col, x, cy, alpha=clamp(e * 1.15) * (1 - out),
                          blur=16 * (1 - e) + 18 * out, dy=22 * (1 - e) - 8 * out)
            x += f.getlength(w) + f.getlength(" ")


def bracket_rect_w(lines, t):
    keys = []
    for ln in lines:
        for k, wd in enumerate(ln.widths()):
            keys.append((ln.words[k][2] - LEAD, wd))
    return stepper(t, keys, 0.6, ease_expo) + 2 * PADX


def bracket_corners(wd, cy=CY):
    return [(CX - wd / 2, cy - PADY), (CX + wd / 2, cy - PADY),
            (CX - wd / 2, cy + PADY), (CX + wd / 2, cy + PADY)]


# Timeline (s) ----------------------------------------------------------------
T_TEXT = 1.5
L1 = Line([("Every", INK, 1.50), ("icon", INK, 2.00)], 1.5, 2.72)
L2 = Line([("drawn", INK, 3.00), ("by hand.", ORANGE, 3.50)], 3.0, 4.35)
T_GRID, T_CUTS, T_DOCK, T_END = 4.75, 9.0, 13.0, 17.0
L_END = Line([("Coming", INK, 17.45), ("2027.", ORANGE, 17.95)], 17.45, 19.15)
DURATION = 21.5
MARK_S = 104          # tile size of the big mark
LOGO_TILE = 74        # tile size in the final lock-up


def scene_intro(t):
    """0 - 4.75: mark builds, tiles become brackets, two headlines."""
    c = WHITE_BG.copy()
    wd = bracket_rect_w([L1, L2], max(t, 1.5))
    corners = bracket_corners(wd)
    home = mark_positions(CX, CY, MARK_S)
    for i, kind in enumerate(KINDS):
        tin = 0.15 + i * 0.25  # one tile per half-beat
        s = spring(t - tin, damp=7, freq=2.0)
        if t < tin:
            continue
        m = ease_io((t - 1.1) / 0.4)  # morph into brackets
        x = lerp(home[i][0], corners[i][0], m)
        y = lerp(home[i][1], corners[i][1], m)
        size = lerp(MARK_S * s, BR, m)
        col = mix(KIND_COLOR[i], INK, m)
        # brackets leave at the end of the scene
        out = ease_in((t - 4.4) / 0.35)
        x += (x - CX) * 1.6 * out
        y += (y - CY) * 3.5 * out
        draw_tile(c, kind, x, y, size, col, alpha=1 - out)
    L1.draw(c, t)
    L2.draw(c, t)
    if t > 4.5:  # fade to the grey stage
        c = Image.blend(c, GRAY_BG, ease_io((t - 4.5) / 0.25))
    return c


GRID_COLS, GRID_CELL, GRID_ICON = 4, 222, 178
SETTINGS_IDX = GRID.index("settings")


def grid_pos(i):
    r, k = divmod(i, GRID_COLS)
    rows = math.ceil(len(GRID) / GRID_COLS)
    return (CX + (k - (GRID_COLS - 1) / 2) * GRID_CELL,
            CY + (r - (rows - 1) / 2) * GRID_CELL)


def scene_grid(t):
    """4.75 - 9.0: icons pop onto a tilted plane, cursor clicks Settings, zoom through."""
    lt = t - T_GRID
    layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    click = 2.75  # local time of the click
    for i, n in enumerate(GRID):
        r, k = divmod(i, GRID_COLS)
        tin = 0.05 + (r + k) * 0.09
        s = spring(lt - tin, damp=7.5, freq=2.1)
        if lt < tin:
            continue
        x, y = grid_pos(i)
        y += math.sin(lt * 2.4 + i) * 5
        if i == SETTINGS_IDX:
            p = lt - click
            if 0 <= p < 0.6:
                s *= 1 - 0.14 * math.sin(math.pi * clamp(p / 0.16)) if p < 0.16 else spring(p - 0.16 + 0.35)
        paste(layer, ICONS[n], x, y, GRID_ICON * s)
    # camera: tilted, slowly settling, then a fast push into Settings
    rx = math.radians(lerp(28, 14, ease_out(lt / 3.0)))
    ry = math.radians(lerp(-15, -6, ease_out(lt / 3.0)))
    sc = lerp(0.9, 1.0, ease_out(lt / 3.0))
    sx, sy = grid_pos(SETTINGS_IDX)
    push = ease_in((lt - 3.45) / 0.8)
    sc *= 1 + 4.0 * push
    ox = (CX - sx) * sc * push * 0.95
    oy = (CY - sy) * sc * push * 0.95
    c = GRAY_BG.copy()
    c.alpha_composite(warp(layer, rx, ry, sc, ox, oy))
    # cursor
    tx, ty = project(sx + 30, sy + 30, rx, ry, sc, ox, oy)
    a = ease_out((lt - 1.6) / 0.3) * (1 - ease_in((lt - 3.3) / 0.3))
    mv = ease_io((lt - 1.6) / 1.05)
    cx_ = lerp(W + 80, tx, mv) + math.sin(mv * math.pi) * -60
    cy_ = lerp(H * 0.82, ty, mv)
    p = lt - click
    cs = 1 - 0.18 * math.sin(math.pi * clamp(p / 0.18)) if 0 <= p < 0.18 else 1.0
    draw_cursor(c, cx_, cy_, cs, a)
    blur = 26 * push
    return frame_blur(c, blur)


def scene_cuts(t):
    """9.0 - 13.0: one icon per beat, then per half-beat."""
    lt = t - T_CUTS
    if lt < 2.0:
        k, slot, t0 = int(lt // BEAT), BEAT, (lt // BEAT) * BEAT
    else:
        k, slot, t0 = 4 + int((lt - 2.0) // (BEAT / 2)), BEAT / 2, 2.0 + ((lt - 2.0) // (BEAT / 2)) * (BEAT / 2)
    k = min(k, len(CUTS) - 1)
    p = lt - t0
    n = CUTS[k]
    c = WHITE_BG.copy()
    s = lerp(0.78, 1.0, spring(p * (1.6 if slot < BEAT else 1.0), damp=9, freq=2.2))
    rot = (1 - ease_out(p / 0.25)) * (8 if k % 2 else -8)
    paste(c, ICONS[n], CX, CY - 60, 380 * s, rot=rot)
    # label + brackets around it
    fw = font(64).getlength(label(n))
    e = ease_expo(p / 0.35)
    draw_word(c, label(n), 64, INK, CX - fw / 2, CY + 230, alpha=e, blur=10 * (1 - e))
    half_w, top, bot = 290, CY - 300, CY + 330
    for i, (x, y) in enumerate([(CX - half_w, top), (CX + half_w, top), (CX - half_w, bot), (CX + half_w, bot)]):
        draw_tile(c, KINDS[i], x, y, BR, INK)
    # counter, small
    cnt = f"{k + 1:02d}/{len(CUTS):02d}"
    draw_word(c, cnt, 34, (150, 150, 150), CX - font(34).getlength(cnt) / 2, H - 260)
    intro = clamp(1 - lt / 0.18)
    return frame_blur(c, 22 * intro)


DOCK_ICON, DOCK_GAP, DOCK_Y = 108, 18, 1130


def scene_dock(t):
    """13.0 - 17.0: a dock slides up, headline, cursor sweeps with magnification."""
    lt = t - T_DOCK
    c = WHITE_BG.copy()
    n = len(DOCK)
    up = ease_out(lt / 0.45)
    dy = (1 - up) * 500
    # cursor x drives magnification
    a = ease_out((lt - 1.3) / 0.25) * (1 - ease_in((lt - 3.5) / 0.25))
    sweep = ease_io((lt - 1.35) / 2.1)
    base_w = n * DOCK_ICON + (n - 1) * DOCK_GAP
    mx = lerp(CX - base_w / 2 - 60, CX + base_w / 2 + 60, sweep)
    scales = []
    for i in range(n):
        xi = CX - base_w / 2 + DOCK_ICON / 2 + i * (DOCK_ICON + DOCK_GAP)
        scales.append(1 + 0.62 * math.exp(-((xi - mx) / 140) ** 2) * a)
    widths = [DOCK_ICON * s for s in scales]
    total = sum(widths) + (n - 1) * DOCK_GAP
    # dock plate
    pw, ph = total + 52, DOCK_ICON + 44
    plate = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    d = ImageDraw.Draw(plate)
    d.rounded_rectangle((CX - pw / 2, DOCK_Y + dy - ph / 2 + 18, CX + pw / 2, DOCK_Y + dy + ph / 2 + 18),
                        radius=46, fill=(0, 0, 0, 40))
    plate = plate.filter(ImageFilter.GaussianBlur(26))
    d = ImageDraw.Draw(plate)
    d.rounded_rectangle((CX - pw / 2, DOCK_Y + dy - ph / 2, CX + pw / 2, DOCK_Y + dy + ph / 2),
                        radius=46, fill=(244, 244, 246, 255), outline=(228, 228, 230, 255), width=2)
    c.alpha_composite(plate)
    x = CX - total / 2
    for i, nme in enumerate(DOCK):
        tin = 0.2 + i * 0.07
        s = spring(lt - tin, damp=8, freq=2.2)
        wdt = widths[i]
        lift = (scales[i] - 1) * DOCK_ICON * 0.5
        paste(c, ICONS[nme], x + wdt / 2, DOCK_Y + dy - lift, wdt * s)
        x += wdt + DOCK_GAP
    # headline above
    for ln_words, cy, tin in ((["Your", "old", "PC,"], 770, 0.5), (["brand", "new."], 880, 1.0)):
        cols = [INK] * len(ln_words) if tin < 1 else [ORANGE] * len(ln_words)
        fw = text_w([(w, None) for w in ln_words], 92)
        xx = CX - fw / 2
        for j, w in enumerate(ln_words):
            e = ease_expo((lt - tin - j * 0.12) / 0.7)
            out = ease_io((lt - 3.6) / 0.4)
            draw_word(c, w, 92, cols[j], xx, cy, alpha=clamp(e * 1.15) * (1 - out),
                      blur=16 * (1 - e) + 18 * out, dy=22 * (1 - e) - 8 * out)
            xx += font(92).getlength(w) + font(92).getlength(" ")
    draw_cursor(c, mx, DOCK_Y + dy + 20 - 10 * math.sin(sweep * math.pi), 1.0, a)
    out = ease_in((lt - 3.65) / 0.35)
    if out > 0:
        # dock drops away
        c2 = WHITE_BG.copy()
        c = Image.blend(c, c2, out)
    return frame_blur(c, 18 * clamp(1 - lt / 0.15))


def scene_end(t):
    """17.0 - end: brackets frame "Coming 2027.", then collapse into the logo."""
    c = WHITE_BG.copy()
    wd = bracket_rect_w([L_END], max(t, L_END.t_in))
    corners = bracket_corners(wd)
    m = ease_io((t - 19.2) / 0.45)          # brackets -> mark
    lock = ease_io((t - 19.75) / 0.6)       # mark -> lock-up with wordmark
    f = LOGO_TILE / BANNER_TILE
    logo_w = (972 - 307) * f
    mark_l = CX - logo_w / 2
    tile = lerp(MARK_S, LOGO_TILE, lock)
    gap = tile * 0.08
    mcx = lerp(CX, mark_l + (2 * LOGO_TILE + LOGO_TILE * 0.08) / 2, lock)
    home = mark_positions(mcx, CY, tile)
    for i, kind in enumerate(KINDS):
        tin = 17.15 + i * 0.06
        if t < tin:
            continue
        s = spring(t - tin, damp=9, freq=2.2)
        x = lerp(corners[i][0], home[i][0], m)
        y = lerp(corners[i][1], home[i][1], m)
        size = lerp(BR * s, tile, m)
        draw_tile(c, kind, x, y, size, mix(INK, KIND_COLOR[i], m))
    L_END.draw(c, t)
    if lock > 0:
        wm_w = WORDMARK.width * f
        wl = mark_l + (480 - BANNER_MARK_L) * f
        wt = CY - LOGO_TILE * 1.04 + (236 - BANNER_MARK_T) * f
        wm = WORDMARK.resize((int(wm_w), int(WORDMARK.height * f)), Image.LANCZOS)
        e = ease_expo((t - 19.85) / 0.8)
        if e < 1:
            wm = wm.filter(ImageFilter.GaussianBlur(16 * (1 - e)))
            wm.putalpha(wm.getchannel("A").point(lambda v: int(v * e)))
        place_sub(c, wm, wl + 40 * (1 - e), wt)
        e2 = ease_expo((t - 20.35) / 0.7)
        cap = "justos.dev"
        draw_word(c, cap, 40, (140, 140, 140), CX - font(40).getlength(cap) / 2, CY + 210,
                  alpha=e2, blur=8 * (1 - e2))
    return c


def render(i):
    t = i / FPS
    if t < T_GRID:
        c = scene_intro(t)
    elif t < T_CUTS:
        c = scene_grid(t)
    elif t < T_DOCK:
        c = scene_cuts(t)
    elif t < T_END:
        c = scene_dock(t)
    else:
        c = scene_end(t)
    return c.convert("RGB").tobytes()


def main():
    n = int(DURATION * FPS)
    only = os.environ.get("FRAMES")
    if only:  # debug: dump a few frames as PNG
        for t in map(float, only.split(",")):
            Image.frombytes("RGB", (W, H), render(int(t * FPS))).save(f"{OUT}.{t:05.2f}.png")
        return
    p = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24",
                          "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-",
                          "-c:v", "libx264", "-preset", "slow", "-crf", "16", "-pix_fmt", "yuv420p",
                          "-movflags", "+faststart", OUT], stdin=subprocess.PIPE)
    with Pool() as pool:
        for b in pool.imap(render, range(n), chunksize=8):
            p.stdin.write(b)
    p.stdin.close()
    p.wait()
    print("wrote", OUT)


if __name__ == "__main__":
    main()
