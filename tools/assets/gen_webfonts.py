#!/usr/bin/env python3
"""Renders the faces of web pages: Allo at the sizes CSS asks for.

The system's atlas (gen_fonts.py) has the sizes of just UI only, up to 32. A
`canvas` of justScript places text at any size, so justscript reads this atlas
when a window draws one. The format is that of fonts.bin; each face's size
field is the pixel size, plus 0x1000 for bold (Fonts::double_sizes: text on a
screen with two pixels per unit comes from the face of twice the size, when
the atlas has it).
The file is compressed with gzip: a quarter of the size.

Usage: tools/assets/gen_webfonts.py [output]
"""
import gzip
import os
import struct
import sys

from PIL import Image, ImageDraw

from gen_fonts import DEJAVU, SANS, SERIF, SERIF_BOLD, TEXT, has, load

# Every size up to 18, then wider steps; 30, 34 and 52 are doubles.
SIZES = list(range(8, 19)) + [20, 22, 24, 26, 28, 30, 32, 34, 36, 40, 44, 48, 52, 56, 64, 72]
# The high bits of a face's size: Allo regular and bold, DejaVu Sans Mono for
# code, then Liberation Serif regular and bold, a page's default face.
WEIGHTS = [(0, SANS, 400), (0x1000, SANS, 600), (0x2000, DEJAVU, None), (0x4000, SERIF, None), (0x5000, SERIF_BOLD, None)]


# The serif also has every Western European letter, so that an accent does
# not change the face in the middle of a word.
SERIF_TEXT = TEXT + [chr(c) for c in range(0xA1, 0x100) if chr(c) not in TEXT and c != 0xAD]


def render(path, size, weight, text=TEXT):
    font = load(path, size, weight)
    ascent, descent = font.getmetrics()
    glyphs = []
    for ch in text:
        if not has(font, ch) and ch != " ":
            continue
        left, top, right, bottom = font.getbbox(ch, anchor="ls")
        advance = round(font.getlength(ch))
        if ch == " ":
            advance = max(advance, round(size * 0.24))
        w, h = max(0, right - left), max(0, bottom - top)
        if w == 0 or h == 0:
            glyphs.append((ord(ch), 0, 0, 0, 0, advance, b""))
            continue
        img = Image.new("L", (w, h), 0)
        ImageDraw.Draw(img).text((-left, -top), ch, font=font, fill=255, anchor="ls")
        glyphs.append((ord(ch), w, h, left, top, advance, img.tobytes()))
    return ascent, ascent + descent, sorted(glyphs)


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join("rootfs", "system", "gui", "web.bin.gz")
    faces = [(size, bit, path, weight) for bit, path, weight in WEIGHTS for size in SIZES]
    header = b"JFNT" + struct.pack("<HH", 1, len(faces))
    tables, data = bytearray(), bytearray()
    for size, bit, path, weight in faces:
        ascent, line, glyphs = render(path, size, weight, SERIF_TEXT if bit & 0x4000 else TEXT)
        tables += struct.pack("<HHhH", size | bit, line, ascent, len(glyphs))
        for code, w, h, x, y, adv, mask in glyphs:
            up = max(0, -128 - y)
            assert w < 256 and h < 256 and -128 <= x < 128 and -128 <= y + up < 128 and up < 256 and adv < 256, (size, chr(code))
            tables += struct.pack("<IBBbbBBI", code, w, h, x, y + up, adv, up, len(data))
            data += mask
    blob = header + bytes(tables) + bytes(data)
    with open(out, "wb") as f:
        f.write(gzip.compress(blob, 9, mtime=0))
    print(f"{out}: {len(faces)} faces, {len(blob)} bytes")


if __name__ == "__main__":
    main()
