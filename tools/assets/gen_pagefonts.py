#!/usr/bin/env python3
"""Packs the typefaces of web pages: Allo, Liberation Serif and DejaVu Sans Mono.

Point draws them itself at any size (justfont). Needs fontTools and brotli.

Usage: tools/assets/gen_pagefonts.py [folder]
"""
import os
import sys

from fontTools import subset

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fonts")
FACES = [
    ("sans", os.path.join(HERE, "Allo.ttf")),
    ("serif", os.path.join(HERE, "LiberationSerif-Regular.ttf")),
    ("serif-bold", os.path.join(HERE, "LiberationSerif-Bold.ttf")),
    ("mono", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"),
]
# Latin, Greek and Cyrillic, punctuation, signs, arrows, lines and boxes.
LETTERS = [*range(0x20, 0x530), *range(0x1E00, 0x2000), *range(0x2000, 0x2800), *range(0xFB00, 0xFB07), 0xFFFD]


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join("rootfs", "system", "gui", "page")
    os.makedirs(out, exist_ok=True)
    for name, path in FACES:
        o = subset.Options()
        o.hinting = False
        o.flavor = "woff2"
        o.layout_features = ["ccmp", "liga", "kern", "rlig"]
        o.name_IDs = [0, 1, 2]
        o.notdef_outline = True
        font = subset.load_font(path, o)
        s = subset.Subsetter(o)
        s.populate(unicodes=LETTERS)
        s.subset(font)
        to = os.path.join(out, name + ".woff2")
        subset.save_font(font, to, o)
        print(to, os.path.getsize(to), "bytes")


if __name__ == "__main__":
    main()
