#!/usr/bin/env python3
"""Draws the icon of this version of justOS (Info sistema, the updates): the
system's wallpaper (Enrosadira, the Dolomites at sunset) on a tile, and the
version's number (from system/Cargo.toml, without a last .0: 0.19, 0.19.1; "beta"
under it when it is one)
over it in dark glass, as just UI's panels are: what is behind blurred and
more saturated, a dark tint, a thin light edge. To run again when the version
changes, with gen_pixicons.py after it.

Output: tools/assets/src/ticly-sequoia/justos-update.png, 256 px as the
others there. Usage: tools/assets/gen_update_icon.py [output]
"""
import math
import os
import re
import sys

from PIL import Image, ImageChops, ImageDraw, ImageEnhance, ImageFilter, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import qoi  # noqa: E402

GUI = os.path.join(HERE, "..", "..", "rootfs", "system", "gui")
OUT = 256
K = 5                       # drawn at K times the size, then reduced
N = OUT * K
TILE = 208 * K              # as the other icons
VIEW = (330, 0, 600)        # what of the wallpaper is seen: left, top, side
WIDTH = 174 * K             # of the number, at most
HEIGHT = 92 * K             # of its digits, at most


def load(name):
    w, h, px = qoi.decode(open(os.path.join(GUI, name), "rb").read())
    return Image.frombytes("RGBA" if len(px) == w * h * 4 else "RGB", (w, h), bytes(px))


def squircle(side):
    """The tile's shape (a superellipse near Apple's corners), full size."""
    m = Image.new("L", (N, N))
    pts = []
    for i in range(1440):
        t = math.tau * i / 1440
        c, s = math.cos(t), math.sin(t)
        pts.append(tuple(N / 2 + side / 2 * math.copysign(abs(v) ** (2 / 5.2), v) for v in (c, s)))
    ImageDraw.Draw(m).polygon(pts, fill=255)
    return m


def number():
    """The version in Allo, centred."""
    version = re.search(r'^version = "(.+?)"', open(os.path.join(HERE, "..", "..", "system", "Cargo.toml")).read(), re.M)[1]
    version, _, pre = version.partition("-")
    version = re.sub(r"^(\d+\.\d+)\.0$", r"\1", version)
    m = Image.new("L", (N * 3, N))
    font = ImageFont.truetype(os.path.join(HERE, "fonts", "Allo.ttf"), 100 * K)
    axes = font.get_variation_axes()
    font.set_variation_by_axes([800 if a["maximum"] > 500 else a["maximum"] for a in axes])
    ImageDraw.Draw(m).text((N * 3 // 2, N // 2), version, font=font, fill=255, anchor="mm")
    if pre:
        small = font.font_variant(size=50 * K)
        small.set_variation_by_axes([800 if a["maximum"] > 500 else a["maximum"] for a in axes])
        ImageDraw.Draw(m).text((N * 3 // 2, N // 2 + 68 * K), pre.split(".")[0], font=small, fill=255, anchor="mm")
    m = m.crop(m.getbbox())
    k = min(HEIGHT * (1.6 if pre else 1) / m.height, WIDTH / m.width)
    size = (round(m.width * k), round(m.height * k))
    out = Image.new("L", (N, N))
    out.paste(m.resize(size, Image.LANCZOS), ((N - size[0]) // 2, (N - size[1]) // 2))
    return out


def rim(mask, width, dx, dy):
    """The edge of `mask` that faces (`dx`, `dy`)."""
    return ImageChops.subtract(mask, ImageChops.offset(mask, -dx * width, -dy * width)).filter(ImageFilter.GaussianBlur(K * .35))


def lay(im, colour, mask, amount):
    im.paste(Image.new("RGB", im.size, colour), (0, 0), mask.point(lambda v: round(v * amount)))


def main():
    x, y, side = VIEW
    off = (N - TILE) // 2
    photo = load("wallpapers/enrosadira.qoi").convert("RGB").crop((x, y, x + side, y + side)).resize((TILE, TILE), Image.LANCZOS)
    im = Image.new("RGB", (N, N))
    im.paste(photo, (off, off))
    im = ImageEnhance.Color(im).enhance(1.15)
    tile, mark = squircle(TILE), number()

    # The glass: its shadow, what is behind it, the tint, the light on it.
    shadow = ImageChops.offset(mark, 0, 3 * K).filter(ImageFilter.GaussianBlur(5 * K))
    lay(im, (20, 10, 25), shadow, .4)
    behind = Image.new("RGB", (N, N))
    behind.paste(photo, (off, off))
    behind = ImageEnhance.Color(behind.filter(ImageFilter.GaussianBlur(9 * K))).enhance(1.9)
    im.paste(behind, (0, 0), mark)
    lay(im, (16, 18, 26), mark, .68)
    shine = Image.linear_gradient("L").resize((N, N)).point(lambda v: 255 - v)
    lay(im, (255, 255, 255), ImageChops.multiply(mark, shine), .12)
    lay(im, (255, 255, 255), rim(mark, 2 * K, 0, -1), .55)
    for dx, dy in ((-1, 0), (1, 0), (0, 1)):
        lay(im, (255, 255, 255), rim(mark, K, dx, dy), .22)

    # The tile's own edge, as the satin ones have: light above, dark below.
    lay(im, (255, 255, 255), rim(tile, 2 * K, 0, -1), .35)
    lay(im, (0, 0, 0), rim(tile, 2 * K, 0, 1), .30)
    im.putalpha(tile)
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "src", "ticly-sequoia", "justos-update.png")
    im.resize((OUT, OUT), Image.LANCZOS).save(out)


if __name__ == "__main__":
    main()
