#!/usr/bin/env python3
"""Writes src/dcn_regs.rs: the display engine's registers that src/dcn*.rs and dmub.rs use.

    gen/dcn_regs.py DIR > src/dcn_regs.rs

DIR holds Linux's register headers (drivers/gpu/drm/amd/include/asic_reg/dcn,
MIT licensed). What a version does not have is listed on standard error.
"""
import os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
VERSIONS = ["1_0", "2_0_0", "2_1_0", "3_0_0", "3_0_1", "3_0_2", "3_0_3",
            "3_1_2", "3_1_4", "3_1_5", "3_1_6", "3_2_0", "3_2_1"]
# Left out of the headers; from Linux's dcn31_resource.h (segment, offset).
EXTRA = {"3_1_2": {"PHYPLLF_PIXCLK_RESYNC_CNTL": (1, 0x7e), "PHYPLLG_PIXCLK_RESYNC_CNTL": (1, 0x5f)}}
SOURCES = ["dcn.rs", "dcn_out.rs", "dmub.rs"]


def used():
    """The registers the macros name, with every word that may be a field."""
    regs = {}
    for name in SOURCES:
        s = re.sub(r"//.*", "", open(os.path.join(HERE, "../src", name)).read())
        for m in re.finditer(r"\b(?:set|put|nth|get|rd|wr|wait|has|addr)!\(\s*[\w.]+,\s*([A-Z]\w+)\[", s):
            at, depth = m.end(), 1
            while depth:
                depth += {"(": 1, ")": -1}.get(s[at], 0)
                at += 1
            regs.setdefault(m[1], set()).update(re.findall(r"\b[A-Z][A-Za-z0-9_]{1,}\b", s[m.end():at]))
    return dict(sorted(regs.items()))


def headers(d, v):
    off, seg, fields = {}, {}, {}
    for l in open(f"{d}/dcn_{v}_offset.h"):
        m = re.match(r"#define (?:mm|reg)(\w+?)(_BASE_IDX)?\s+(\w+)", l)
        if m:
            (seg if m[2] else off)[m[1]] = int(m[3], 0)
    for l in open(f"{d}/dcn_{v}_sh_mask.h"):
        m = re.match(r"#define (\w+?)__(\w+?)(__SHIFT|_MASK)\s+(\w+)", l)
        if m:
            f = fields.setdefault(m[1], {}).setdefault(m[2], [0, 0])
            f[m[3] == "_MASK"] = int(m[4].rstrip("L"), 16)
    for r, (s, o) in EXTRA.get(v, {}).items():
        seg[r], off[r] = s, o
    return off, seg, fields


def instances(r):
    if "DDC1_" in r:
        return [r.replace("DDC1_", f"DDC{i}_", 1) for i in range(1, 7)]
    if r.startswith("PHYPLLA_"):
        return ["PHYPLL" + c + r[7:] for c in "ABCDEFG"]
    if r.startswith("CURSOR0_0_"):
        return [f"CURSOR0_{i}_{r[10:]}" for i in range(12)]
    if "0" in r:
        a, b = r.split("0", 1)
        return [f"{a}{i}{b}" for i in range(12)]
    return [r]


def main():
    d, regs = sys.argv[1], used()
    heads = {v: headers(d, v) for v in VERSIONS}
    out, slots = [], []
    for i, (r, words) in enumerate(regs.items()):
        known = [f for f in sorted(words) if any(f in h[2].get(r, {}) for h in heads.values())]
        body = [f"    pub const REG: usize = {i};"]
        for f in known:
            body.append(f"    pub const {f}: usize = {len(slots)};")
            slots.append((r, f))
        out.append(f"pub mod {r} {{\n" + "\n".join(body) + "\n}")
    print("//! The registers of AMD's display engine (DCN) that `dcn.rs`, `dcn_out.rs`\n"
          "//! and `dmub.rs` use, in each version. Written by gen/dcn_regs.py from Linux's register\n"
          "//! headers (MIT licensed): do not edit.\n\n"
          "#![allow(non_snake_case, non_upper_case_globals)]\n\n"
          "/// One version of the display engine.\npub struct Version {\n"
          "    pub name: &'static str,\n"
          "    /// Each register's instances: base segment << 24 | offset, 0 for none.\n"
          "    pub regs: [&'static [u32]; REGS],\n"
          "    /// Each field: shift | width << 8, 0 for none.\n    pub fields: [u16; FIELDS],\n}\n")
    print(f"pub const REGS: usize = {len(regs)};\npub const FIELDS: usize = {len(slots)};\n")
    print("\n".join(out))
    for v in VERSIONS:
        off, seg, fields = heads[v]
        rows, none = [], []
        for r in regs:
            l = [(seg[n] << 24 | off[n]) if n in off else 0 for n in instances(r)]
            while l and not l[-1]:
                l.pop()
            if not l:
                none.append(r)
            rows.append("&[" + ", ".join(f"{x:#x}" for x in l) + "]")
        vals = []
        for r, f in slots:
            s, m = fields.get(r, {}).get(f, (0, 0))
            if m and bin(m >> s).count("1") != (m >> s).bit_length():
                sys.exit(f"{v} {r}.{f}: odd mask {m:#x}")
            if not m and r not in none:
                none.append(f"{r}.{f}")
            vals.append(s | bin(m).count("1") << 8)
        print(f"\npub static DCN_{v}: Version = Version {{\n    name: \"{v.replace('_', '.')}\",\n    regs: [")
        print("\n".join(f"        {x}," for x in rows))
        print("    ],\n    fields: [")
        for i in range(0, len(vals), 16):
            print("        " + ", ".join(hex(x) for x in vals[i:i + 16]) + ",")
        print("    ],\n};")
        print(f"{v} has no: {' '.join(none)}\n", file=sys.stderr)


main()
