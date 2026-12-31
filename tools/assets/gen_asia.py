#!/usr/bin/env python3
"""The letters of Chinese, Japanese, Korean, Hebrew, Thai, Hindi and Bengali:
rootfs/system/gui/asia.bin, an atlas like those of gen_fonts.py, read from the
volume only when a text needs it.

Chinese, Japanese and Korean: the characters the catalogs use, plus kana,
punctuation and Hebrew's letters (not every character of those scripts).

Thai, Hindi and Bengali need shaping, which justOS does not have. Their
catalogs are written in tools/lang/complex/<code>.txt; each syllable is shaped
here (Pillow with libraqm) into one glyph at a private code point from
U+100000, and system/libs/justlang/src/<code>.txt is written with those
code points, with names.rs for the languages' own names. So the interface
reads right; text the owner types in these scripts does not.

Needs Debian's fonts-noto-core and fonts-noto-cjk. Run it after changing one
of these catalogs:  tools/assets/gen_asia.py
"""
import gzip
import os
import struct
import unicodedata

from PIL import Image, ImageDraw, ImageFont, features

import gen_fonts

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
SRC = os.path.join(ROOT, "system/libs/justlang/src")
COMPLEX = os.path.join(ROOT, "tools/lang/complex")
OUT = os.path.join(ROOT, "rootfs/system/gui/asia.bin")
NOTO = "/usr/share/fonts/truetype/noto/NotoSans{}-{}.ttf"
CJK = "/usr/share/fonts/opentype/noto/NotoSansCJK-{}.ttc"
FACE = {"ja": 0, "ko": 1, "zh": 2, "zh-tw": 3}
# Scripts that are shaped here: code, block, font, own name.
SHAPED = {
    "th": (0x0E00, 0x0E7F, "Thai", "ไทย", "NAME_TH"),
    "hi": (0x0900, 0x097F, "Devanagari", "हिन्दी", "NAME_HI"),
    "bn": (0x0980, 0x09FF, "Bengali", "বাংলা", "NAME_BN"),
}
CJK_NAMES = {"zh": "简体中文", "zh-tw": "繁體中文", "ja": "日本語", "ko": "한국어", "he": "עברית"}
VIRAMA = {"\u094d", "\u09cd"}
JOINERS = {"\u200c", "\u200d"}
PRIVATE = 0x100000


def entries(path):
    """(comment or blank line, None) and (Italian, translation) of a catalog."""
    lines = open(path, encoding="utf-8").read().split("\n")
    i = 0
    while i < len(lines):
        if not lines[i] or lines[i].startswith("#"):
            yield lines[i], None
            i += 1
        else:
            yield lines[i], lines[i + 1]
            i += 2


def syllables(text, low, high):
    """`text` in pieces: a syllable of the script, or any other character."""
    # The dandas, Devanagari's by number, end Bengali's sentences too.
    ours = lambda c: low <= ord(c) <= high or (low == 0x0980 and c in "\u0964\u0965")
    i = 0
    while i < len(text):
        if not ours(text[i]):
            yield text[i], False
            i += 1
            continue
        j = i + 1
        while j < len(text):
            c = text[j]
            # Marks, Thai's sara am, joiners, and the consonant a virama ties.
            if ours(c) and (unicodedata.category(c)[0] == "M" or c == "\u0e33"):
                j += 1
            elif c in JOINERS or (ours(c) and (text[j - 1] in VIRAMA or (text[j - 1] in JOINERS and j - 2 >= i and text[j - 2] in VIRAMA))):
                j += 1
            else:
                break
        yield text[i:j], True
        i = j


def encode(codes):
    """Writes the shaped languages' catalogs; returns code point to
    (syllable, font, language)."""
    glyphs, private, names = {}, {}, {}

    def code_point(syllable, script, lang):
        if syllable not in private:
            private[syllable] = chr(PRIVATE + len(private))
            glyphs[ord(private[syllable])] = (syllable, script, lang)
        return private[syllable]

    for lang, (low, high, script, own, const) in SHAPED.items():
        enc = lambda t: "".join(code_point(s, script, lang) if ours else s for s, ours in syllables(t, low, high))
        names[const] = enc(own)
        out = []
        for key, value in entries(os.path.join(COMPLEX, lang + ".txt")):
            if value is None:
                out.append(key)
            else:
                out += [key, enc(value)]
        with open(os.path.join(SRC, lang + ".txt"), "w", encoding="utf-8") as f:
            f.write("\n".join(out))
    with open(os.path.join(SRC, "names.rs"), "w", encoding="utf-8") as f:
        f.write("// Written by tools/assets/gen_asia.py: the names of the shaped languages.\n")
        for const, value in sorted(names.items()):
            escaped = "".join(f"\\u{{{ord(c):x}}}" for c in value)
            f.write(f'const {const}: &str = "{escaped}";\n')
    return glyphs


def plain():
    """The characters drawn as they are: character to CJK face."""
    chars = {}
    def add(text, lang):
        for c in text:
            o = ord(c)
            if 0x2E80 <= o <= 0x9FFF or 0xAC00 <= o <= 0xD7A3 or 0xF900 <= o <= 0xFAFF or 0xFF00 <= o <= 0xFFEF or 0x0590 <= o <= 0x05FF:
                chars.setdefault(c, lang)
    add("".join(map(chr, range(0x3040, 0x3100))), "ja")
    add("".join(map(chr, range(0x3000, 0x3040))), "zh")
    add("".join(map(chr, range(0xFF01, 0xFF5F))), "zh")
    add("".join(map(chr, range(0x05D0, 0x05EB))) + "\u05be\u05f3\u05f4", "he")
    # The forms of a shared character follow the first language that has it.
    for lang in ("zh", "ja", "zh-tw", "ko", "he"):
        add(CJK_NAMES[lang], lang)
        for _, value in entries(os.path.join(SRC, lang + ".txt")):
            add(value or "", lang)
    return chars


def render(chars, syll, size, bold):
    """code point -> (width, height, x, y, advance, mask)."""
    weight = "Bold" if bold else "Regular"
    cache, out = {}, {}

    def font(path, index, layout):
        key = (path, index, layout)
        if key not in cache:
            cache[key] = ImageFont.truetype(path, size, index=index, layout_engine=layout)
        return cache[key]

    def one(text, face, **kw):
        left, top, right, bottom = face.getbbox(text, anchor="ls", **kw)
        advance = round(face.getlength(text, **kw))
        w, h = max(0, right - left), max(0, bottom - top)
        if not w or not h:
            return (0, 0, 0, 0, advance, b"")
        img = Image.new("L", (w, h), 0)
        ImageDraw.Draw(img).text((-left, -top), text, font=face, fill=255, anchor="ls", **kw)
        # Sixteen shades: much smaller gzipped, and no one sees it.
        return (w, h, left, top, advance, bytes((v >> 4) * 17 for v in img.tobytes()))

    for c, lang in chars.items():
        if lang == "he":
            out[ord(c)] = one(c, font(NOTO.format("Hebrew", weight), 0, ImageFont.Layout.BASIC))
        else:
            out[ord(c)] = one(c, font(CJK.format(weight), FACE[lang], ImageFont.Layout.BASIC))
    for code, (text, script, lang) in syll.items():
        out[code] = one(text, font(NOTO.format(script, weight), 0, ImageFont.Layout.RAQM), language=lang)
    return out


def main():
    assert features.check("raqm"), "Pillow without libraqm cannot shape"
    syll = encode(SHAPED)
    chars = plain()
    data, rendered, tables = bytearray(), {}, bytearray()
    for path, size, face_chars, weight in gen_fonts.FONTS:
        if face_chars is not gen_fonts.TEXT:
            tables += struct.pack("<HHhH", size, size + 4, size, 0)
            continue
        # A few sizes stand for all, so that the atlas stays small.
        near = next(n for limit, n in ((13, 12), (15, 14), (18, 17), (24, 21), (99, 30)) if size <= limit)
        bold = (weight or 400) >= 500
        if (near, bold) not in rendered:
            table = []
            for code, (w, h, x, y, adv, mask) in sorted(render(chars, syll, near, bold).items()):
                assert w < 256 and h < 256 and -128 <= x < 128 and -128 <= y < 128 and adv < 256, (code, near)
                table.append(struct.pack("<IBBbbBBI", code, w, h, x, y, adv, 0, len(data)))
                data.extend(mask)
            rendered[near, bold] = b"".join(table), len(table)
        table, count = rendered[near, bold]
        tables += struct.pack("<HHhH", size, size + 4, size, count) + table
    blob = gzip.compress(b"JFNT" + struct.pack("<HH", 1, len(gen_fonts.FONTS)) + bytes(tables) + bytes(data), 9, mtime=0)
    with open(OUT, "wb") as f:
        f.write(blob)
    print(f"{OUT}: {len(chars)} characters, {len(syll)} syllables, {len(blob)} bytes, {len(data) >> 20} MiB unpacked")


if __name__ == "__main__":
    main()
