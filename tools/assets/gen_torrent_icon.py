#!/usr/bin/env python3
"""The Torrent app's icon, a magnet, in the look of icone-satinate but drawn
flat with Pillow: no Blender needed. The tile's shape and soft light come
from another icon of the set.

Writes src/ticly-sequoia/justos-torrents.png, which gen_pixicons.py uses.
"""
import os

from PIL import Image, ImageChops, ImageDraw, ImageFilter

SRC = os.path.join(os.path.dirname(os.path.abspath(__file__)), "src", "ticly-sequoia")
N = 1024


def gradient(top, bottom):
    line = Image.new("RGB", (1, 2))
    line.putpixel((0, 0), top)
    line.putpixel((0, 1), bottom)
    return line.resize((N, N), Image.BILINEAR)


def satin(im, mask, top, bottom):
    """A soft body: its colour, light on the upper edge, shade on the lower,
    a shadow on the tile."""
    shadow = ImageChops.offset(mask, 0, 16).filter(ImageFilter.GaussianBlur(16)).point(lambda v: v * 30 // 100)
    im.paste((60, 20, 90), (0, 0), shadow)
    body = gradient(top, bottom)
    soft = mask.filter(ImageFilter.GaussianBlur(9))
    light = ImageChops.subtract(mask, ImageChops.offset(soft, 0, 14)).point(lambda v: v * 45 // 100)
    shade = ImageChops.subtract(mask, ImageChops.offset(soft, 0, -14)).point(lambda v: v * 22 // 100)
    body.paste((255, 255, 255), (0, 0), light)
    body.paste((40, 10, 60), (0, 0), shade)
    im.paste(body, (0, 0), mask)


def main():
    ref = Image.open(os.path.join(SRC, "justos-code.png")).convert("RGBA").resize((N, N), Image.LANCZOS)
    tile = ref.getchannel("A")
    im = gradient((122, 92, 255), (88, 44, 214)).convert("RGB")
    edge = ImageChops.subtract(tile, ImageChops.offset(tile.filter(ImageFilter.GaussianBlur(10)), 0, 12))
    im.paste((255, 255, 255), (0, 0), edge.point(lambda v: v * 30 // 100))
    # The magnet: a horseshoe open upwards, its two tips white.
    cx, cy, out, mid = N // 2, 560, 232, 104
    shoe = Image.new("L", (N, N), 0)
    d = ImageDraw.Draw(shoe)
    d.ellipse((cx - out, cy - out, cx + out, cy + out), fill=255)
    d.rounded_rectangle((cx - out, 280, cx + out, cy), 34, fill=255)
    d.ellipse((cx - mid, cy - mid, cx + mid, cy + mid), fill=0)
    d.rectangle((cx - mid, 200, cx + mid, cy), fill=0)
    # The tips' inner corners round too.
    shoe = shoe.filter(ImageFilter.GaussianBlur(12)).point(lambda v: max(0, min(255, (v - 110) * 8)))
    satin(im, shoe, (255, 255, 255), (226, 222, 244))
    red = Image.new("L", (N, N), 0)
    ImageDraw.Draw(red).rectangle((0, 420, N, N), fill=255)
    satin(im, ImageChops.multiply(shoe, red), (255, 118, 104), (240, 56, 74))
    out_im = im.convert("RGBA")
    out_im.putalpha(tile)
    out_im.resize((256, 256), Image.LANCZOS).save(os.path.join(SRC, "justos-torrents.png"))


main()
