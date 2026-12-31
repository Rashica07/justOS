#!/usr/bin/env python3
"""Writes src/tables.rs and src/regs.rs from the Linux v6.12 ath9k headers.

usage: python3 -I gen.py <dir with the downloaded ath9k headers> <driver dir>

The headers are only read as text. `tables.rs` is the initvals arrays of the
chips the driver handles; `regs.rs` is the value of every `AR_*` or `ATH9K_*`
constant the Rust sources use (names written `r::NAME`).
"""
import ast
import os
import re
import sys

HEADERS = ["reg.h", "../reg.h", "phy.h", "ar9002_phy.h", "mac.h", "hw.h", "eeprom.h", "calib.h", "ar9002_mac.c", "ar9002_calib.c"]

TABLES = [
    "ar9280PciePhy_clkreq_always_on_L1_9280",
    "ar9285Modes_9285_1_2",
    "ar9285Common_9285_1_2",
    "ar9285Modes_high_power_tx_gain_9285_1_2",
    "ar9285Modes_original_tx_gain_9285_1_2",
    "ar9285Modes_XE2_0_normal_power",
    "ar9285Modes_XE2_0_high_power",
    "ar9287Modes_9287_1_1",
    "ar9287Common_9287_1_1",
    "ar9287Common_normal_cck_fir_coeff_9287_1_1",
    "ar9287Common_japan_2484_cck_fir_coeff_9287_1_1",
    "ar9287Modes_tx_gain_9287_1_1",
    "ar9287Modes_rx_gain_9287_1_1",
]


def little_endian(text):
    """Takes the `#else` branch of the `#ifdef __BIG_ENDIAN...` blocks."""
    return re.sub(r"#\s*ifdef __BIG_ENDIAN\w*\n(?:(?!#\s*endif|#\s*else).)*?#\s*else[^\n]*\n(.*?)#\s*endif", r"\1", text, flags=re.S)


def strip_comments(text):
    return re.sub(r"/\*.*?\*/", " ", text, flags=re.S)


def notice(path):
    return open(path).read().split("*/")[0] + "*/"


def tables(src, out):
    text = strip_comments(open(os.path.join(src, "ar9002_initvals.h")).read())
    with open(out, "w") as f:
        f.write("//! Register initialisation tables of the AR9002 family, converted by\n")
        f.write("//! `tools/gen.py` from ath9k's ar9002_initvals.h (Linux v6.12). The\n")
        f.write("//! notice of that file:\n//!\n")
        for line in notice(os.path.join(src, "ar9002_initvals.h")).split("\n"):
            line = line.strip().strip("*/").strip()
            f.write(("//! " + line).rstrip() + "\n")
        for name in TABLES:
            m = re.search(r"static const u32 %s\[\]\[(\d+)\] = \{(.*?)\n\};" % name, text, re.S)
            cols, body = int(m.group(1)), m.group(2)
            rows = re.findall(r"\{([^{}]*)\}", body)
            f.write("\n#[rustfmt::skip]\n")
            f.write("pub static %s: [[u32; %d]; %d] = [\n" % (name.upper(), cols, len(rows)))
            for row in rows:
                vals = [int(v.strip(), 0) for v in row.split(",") if v.strip()]
                assert len(vals) == cols, (name, row)
                f.write("    [%s],\n" % ", ".join("0x%08x" % v for v in vals))
            f.write("];\n")
            print(name, len(rows), cols)


def defines(src):
    found = {}
    for h in HEADERS:
        text = little_endian(strip_comments(open(os.path.join(src, h)).read())).replace("\\\n", " ")
        for m in re.finditer(r"^[ \t]*#[ \t]*define[ \t]+(\w+)(?![\w(])[ \t]*(.*)$", text, re.M):
            found.setdefault(m.group(1), m.group(2).strip())
        # `#define X(_ah) (cond ? a : b)`: the constants that depend on the
        # chip; AR9002 chips take the pre-AR9003, non-SoC branch.
        for m in re.finditer(r"^[ \t]*#[ \t]*define[ \t]+(\w+)\(_?ah\)[ \t]+(.*)$", text, re.M):
            found.setdefault(m.group(1), m.group(2).strip())
        for m in re.finditer(r"enum[ \t\w]*\{(.*?)\}", text, re.S):
            value = None
            for item in m.group(1).split(","):
                item = item.strip()
                e = re.match(r"^(\w+)(?:\s*=\s*(.+))?$", item, re.S)
                if not e:
                    value = None
                    continue
                if e.group(2):
                    value = " ".join(e.group(2).split())
                elif value is not None:
                    value = "(%s)+1" % value
                else:
                    value = "0"
                found.setdefault(e.group(1), value)
    return found


def pick_old_chip(body):
    """Resolves `AR_SREV_xxx(ah) ? a : b` ternaries with every test false."""
    while "?" in body:
        q = body.rindex("?")
        depth, colon = 0, None
        for i in range(q + 1, len(body)):
            c = body[i]
            if c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
            elif c == ":" and depth == 0:
                colon = i
                break
        end, depth = colon + 1, 0
        while end < len(body) and not (body[end] == ")" and depth == 0):
            depth += {"(": 1, ")": -1}.get(body[end], 0)
            end += 1
        start, depth = q - 1, 0
        while start >= 0 and not (body[start] == "(" and depth == 0):
            depth += {")": 1, "(": -1}.get(body[start], 0)
            start -= 1
        body = body[: start + 1] + body[colon + 1 : end] + body[end:]
    return body


def evaluate(name, found, seen=()):
    if name in seen or name not in found:
        raise KeyError(name)
    body = pick_old_chip(found[name])
    body = re.sub(r"\b(\w+)\(_?ah\)", r"\1", body)
    body = re.sub(r"\bBIT\((\w+)\)", r"(1<<(\1))", body)
    body = re.sub(r"\b(0[xX][0-9a-fA-F]+|\d+)[uUlL]+\b", r"\1", body)
    body = re.sub(r"\b[A-Za-z_]\w*\b", lambda m: str(evaluate(m.group(0), found, seen + (name,))), body)
    tree = ast.parse(body, mode="eval")
    allowed = (ast.Expression, ast.BinOp, ast.UnaryOp, ast.Constant, ast.operator, ast.unaryop)
    assert all(isinstance(n, allowed) for n in ast.walk(tree)), (name, body)
    return eval(compile(tree, name, "eval"))


def regs(src, drv, out):
    found = defines(src)
    used = set()
    for root, _, files in os.walk(os.path.join(drv, "src")):
        for fn in files:
            if fn.endswith(".rs") and fn not in ("regs.rs", "tables.rs"):
                used |= set(re.findall(r"\br::([A-Z0-9_a-z]+)", open(os.path.join(root, fn)).read()))
    with open(out, "w") as f:
        f.write("//! Register addresses and bits, written by `tools/gen.py` from the ath9k\n")
        f.write("//! headers of Linux v6.12 (ath/reg.h, ath9k/reg.h, phy.h, ar9002_phy.h,\n")
        f.write("//! mac.h, hw.h, eeprom.h, calib.h). Their notice:\n//!\n")
        for line in notice(os.path.join(src, "reg.h")).split("\n"):
            line = line.strip().strip("*/").strip()
            f.write(("//! " + line).rstrip() + "\n")
        f.write("\n// The names are those of the C headers.\n#![allow(non_upper_case_globals)]\n\n")
        for name in sorted(used):
            value = evaluate(name, found) & 0xFFFFFFFF
            f.write("pub const %s: u32 = 0x%x;\n" % (name, value))
            if name + "_S" in found and value:
                shift = evaluate(name + "_S", found)
                real = (value & -value).bit_length() - 1
                if shift != real:
                    print("shift differs:", name, shift, real)
    print(len(used), "constants")


if __name__ == "__main__":
    src, drv = sys.argv[1], sys.argv[2]
    tables(src, os.path.join(drv, "src", "tables.rs"))
    regs(src, drv, os.path.join(drv, "src", "regs.rs"))
