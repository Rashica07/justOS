#!/usr/bin/env python3
"""Makes the README's picture: justOS's logo, as it is, and
"Dolomites" in letters of clear glass, over
the system's wallpaper (Enrosadira).

The logo is the brand banner's (docs/brand/justos-banner.png), "Dolomites"
is in Allo.

Usage: tools/assets/gen_banner.py [output]   (docs/brand/justos-dolomites.png)
"""
import os
import sys

from PIL import Image, ImageChops, ImageDraw, ImageEnhance, ImageFilter, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.join(HERE, "..", "..")
sys.path.insert(0, HERE)
import qoi  # noqa: E402

W, H = 1920, 1080             # 16:9
TOP = 0                         # the wallpaper's first row seen
LOGO = (300, 240, 980, 425)      # the logo in the brand banner
LOGO_W = 1080
GAP = 56                         # between the logo and the name
NAME = "Dolomites"
WEIGHT = 700
BLUR, LIGHT = 7, 1.25           # what is seen through the glass
TINT, AMOUNT = (255, 255, 255), .26
CREAM, ORANGE = (0xF2, 0xEF, 0xE6), (0xFF, 0x5A, 0x1F)


def sharp(mask, size):
    """`mask` enlarged with its edges still sharp."""
    k = size[0] / mask.width
    big = mask.resize((size[0] * 2, size[1] * 2), Image.BICUBIC).filter(ImageFilter.GaussianBlur(k))
    return big.point(lambda v: max(0, min(255, (v - 128) * 4 + 128))).resize(size, Image.LANCZOS)


def rounded(box, radius):
    """A mask of the picture's size with a rounded box."""
    m = Image.new("L", (W * 2, H * 2))
    ImageDraw.Draw(m).rounded_rectangle((box[0] * 2, box[1] * 2, box[2] * 2 - 1, box[3] * 2 - 1), radius * 2, fill=255)
    return m.resize((W, H), Image.LANCZOS)


def main():
    w, h, px = qoi.decode(open(os.path.join(ROOT, "rootfs/system/gui/wallpapers/enrosadira.qoi"), "rb").read())
    im = Image.frombytes("RGBA" if len(px) == w * h * 4 else "RGB", (w, h), bytes(px)).convert("RGB").crop((0, TOP, W, TOP + H))
    photo = im.copy()
    r, g, b = Image.open(os.path.join(ROOT, "docs/brand/justos-banner.png")).convert("RGB").crop(LOGO).split()
    span = lambda ch, lo, hi: ch.point(lambda v: max(0, min(255, round((v - lo) * 255 / (hi - lo)))))
    # Red tells the words from the background, blue the cream from the orange.
    every, cream = span(r, 0x14, 0xF2), span(b, 0x1F, 0xE6)
    box = every.point(lambda v: 255 * (v > 40)).getbbox()
    size = (LOGO_W, round(LOGO_W * (box[3] - box[1]) / (box[2] - box[0])))
    every, cream = sharp(every.crop(box), size), sharp(cream.crop(box), size)
    font = ImageFont.truetype(os.path.join(HERE, "fonts", "Allo.ttf"), 400)
    font.set_variation_by_axes([WEIGHT if a["maximum"] > 500 else a["maximum"] for a in font.get_variation_axes()])
    name = Image.new("L", (W * 2, H))
    ImageDraw.Draw(name).text((W, H // 2), NAME, font=font, fill=255, anchor="mm")
    name = name.crop(name.getbbox())
    # As wide as the logo.
    name = name.resize((LOGO_W, round(LOGO_W * name.height / name.width)), Image.LANCZOS)
    # The two lines together are in the middle of the picture.
    y = (H - size[1] - GAP - name.height) // 2
    logo, dot, glass = (Image.new("L", (W, H)) for _ in range(3))
    logo.paste(cream, ((W - size[0]) // 2, y))
    dot.paste(ImageChops.subtract(every, cream), ((W - size[0]) // 2, y))
    glass.paste(name, ((W - name.width) // 2, y + size[1] + GAP))

    # The glass: its shadow, what is behind it a little blurred, larger (as
    # through a lens) and more saturated, a tint, and the light on its edges.
    shadow = ImageChops.offset(glass, 0, 12).filter(ImageFilter.GaussianBlur(20))
    im.paste((14, 8, 18), (0, 0), shadow.point(lambda v: round(v * .55)))
    k = 1.12
    lens = photo.resize((round(W * k), round(H * k)), Image.LANCZOS).filter(ImageFilter.GaussianBlur(BLUR))
    x0, y0 = (lens.width - W) // 2, round((lens.height - H) * .5)
    lens = ImageEnhance.Color(lens.crop((x0, y0, x0 + W, y0 + H))).enhance(1.6)
    im.paste(ImageEnhance.Brightness(lens).enhance(LIGHT), (0, 0), glass)
    im.paste(TINT, (0, 0), glass.point(lambda v: round(v * AMOUNT)))
    top, bottom = glass.getbbox()[1], glass.getbbox()[3]
    shine = Image.new("L", (W, H))
    shine.paste(Image.linear_gradient("L").resize((W, bottom - top)).point(lambda v: round((255 - v) * .30)), (0, top))
    im.paste((255, 255, 255), (0, 0), ImageChops.multiply(shine, glass))
    # Inside the edge: bright above, softer below; and a thin line all round.
    for dy, blur, light in ((5, 2.5, .75), (-5, 3, .40)):
        rim = ImageChops.subtract(glass, ImageChops.offset(glass, 0, dy)).filter(ImageFilter.GaussianBlur(blur))
        im.paste((255, 255, 255), (0, 0), ImageChops.multiply(rim, glass).point(lambda v: round(v * light)))
    line = ImageChops.subtract(glass, glass.filter(ImageFilter.MinFilter(5)))
    im.paste((255, 255, 255), (0, 0), line.point(lambda v: round(v * .55)))

    # The logo, with a soft shadow.
    shadow = ImageChops.offset(ImageChops.lighter(logo, dot), 0, 6).filter(ImageFilter.GaussianBlur(24))
    im.paste((20, 10, 24), (0, 0), shadow.point(lambda v: round(v * .55)))
    im.paste(CREAM, (0, 0), logo)
    im.paste(ORANGE, (0, 0), dot)

    # Round corners, for the page's light and dark theme.
    im.putalpha(rounded((0, 0, W, H), 48))
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "docs/brand/justos-dolomites.png")
    im.save(out, optimize=True)


if __name__ == "__main__":
    main()
