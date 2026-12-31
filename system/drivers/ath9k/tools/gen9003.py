#!/usr/bin/env python3
"""Writes src/ar9003/tables.rs and src/ar9003/regs.rs from the Linux v7.0
ath9k headers.

usage: python3 -I gen9003.py <dir with the ath9k headers> <driver dir>

Same rules as gen.py (whose functions it uses), with the names written
`a::NAME` and the constants that depend on the chip resolved for the AR9485,
or for the AR9565 if written `a::NAME_9565` (the AR9462 has the same ones).
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gen

HEADERS = ["reg.h", "../reg.h", "ar9003_phy.h", "phy.h", "mac.h", "hw.h", "eeprom.h", "calib.h", "ar9003_mac.h", "ar9003_eeprom.h", "ar9003_calib.c", "ar9003_eeprom.c", "reg_mci.h"]

# The chip tests of the headers that hold for an AR9485 1.1.
TRUE = {"AR_SREV_9300_20_OR_LATER", "AR_SREV_9485", "AR_SREV_9485_OR_LATER", "AR_SREV_9485_11_OR_LATER", "AR_SREV_9280_20_OR_LATER", "AR_SREV_5416_22_OR_LATER"}
# The same for an AR9565 (AR_SREV_9485_OR_LATER compares the version).
TRUE_9565 = {"AR_SREV_9300_20_OR_LATER", "AR_SREV_9565", "AR_SREV_9485_OR_LATER", "AR_SREV_9280_20_OR_LATER", "AR_SREV_5416_22_OR_LATER"}

# ar9485_modes_lowest_ob_db_tx_gain_1_1 is another name of the low_ob_db one.
TABLES = [
    "ar9485_1_1_mac_core",
    "ar9331_1p1_mac_postamble",
    "ar9485_1_1",
    "ar9485_1_1_baseband_core",
    "ar9485_1_1_baseband_postamble",
    "ar9485_1_1_radio_core",
    "ar9485_1_1_radio_postamble",
    "ar9485_1_1_soc_preamble",
    "ar9485Common_wo_xlna_rx_gain_1_1",
    "ar9485_common_rx_gain_1_1",
    "ar9485Modes_high_ob_db_tx_gain_1_1",
    "ar9485Modes_low_ob_db_tx_gain_1_1",
    "ar9485Modes_high_power_tx_gain_1_1",
    "ar9485Modes_green_ob_db_tx_gain_1_1",
    "ar9485Modes_green_spur_ob_db_tx_gain_1_1",
    "ar9485_1_1_pcie_phy_clkreq_disable_L1",
    "ar9485_1_1_pll_on_cdr_on_clkreq_disable_L1",
    "ar9565_1p0_mac_core",
    "ar9565_1p0_baseband_core",
    "ar9565_1p0_baseband_postamble",
    "ar9565_1p0_radio_core",
    "ar9565_1p0_radio_postamble",
    "ar9565_1p1_radio_postamble",
    "ar9565_1p0_soc_preamble",
    "ar9565_1p0_soc_postamble",
    "ar9565_1p0_Common_rx_gain_table",
    "ar9565_1p0_common_wo_xlna_rx_gain_table",
    "ar9565_1p0_modes_low_ob_db_tx_gain_table",
    "ar9565_1p0_modes_high_ob_db_tx_gain_table",
    "ar9565_1p0_modes_high_power_tx_gain_table",
    "ar9565_1p0_modes_fast_clock",
    "ar9565_1p0_pciephy_clkreq_disable_L1",
    "ar9462_2p0_mac_core",
    "ar9462_2p0_baseband_core",
    "ar9462_2p0_baseband_postamble",
    "ar9462_2p0_radio_core",
    "ar9462_2p0_radio_postamble",
    "ar9462_2p0_radio_postamble_sys2ant",
    "ar9462_2p0_soc_preamble",
    "ar9462_2p0_soc_postamble",
    "ar9462_2p0_common_rx_gain",
    "ar9462_2p0_common_mixed_rx_gain",
    "ar9462_2p0_baseband_core_mix_rxgain",
    "ar9462_2p0_baseband_postamble_mix_rxgain",
    "ar9462_2p0_baseband_postamble_5g_xlna",
    "ar9462_2p0_modes_low_ob_db_tx_gain",
    "ar9462_2p0_modes_high_ob_db_tx_gain",
    "ar9462_2p0_modes_mix_ob_db_tx_gain",
    "ar9462_2p0_pciephy_clkreq_disable_L1",
    "ar9462_2p1_mac_core",
    "ar9462_2p1_baseband_postamble",
    "ar9462_2p1_soc_preamble",
    "ar9300Common_wo_xlna_rx_gain_table_2p2",
]


def holds(condition):
    text = re.sub(r"(\w+)\(_?ah\)", lambda m: str(m.group(1) in TRUE), condition)
    text = text.replace("||", " or ").replace("&&", " and ")
    assert re.fullmatch(r"(True|False|or|and|not|[()\s])+", text), condition
    return eval(text)


def pick(body):
    """Resolves `test(ah) ? a : b`, innermost first."""
    while "?" in body:
        q = body.rindex("?")
        depth, colon = 0, None
        for i in range(q + 1, len(body)):
            depth += {"(": 1, ")": -1}.get(body[i], 0)
            if body[i] == ":" and depth == 0:
                colon = i
                break
        end, depth = colon + 1, 0
        while end < len(body) and not (body[end] == ")" and depth == 0):
            depth += {"(": 1, ")": -1}.get(body[end], 0)
            end += 1
        start, depth = q - 1, 0
        while start >= 0 and not ((body[start] == "(" and depth == 0) or (body[start] in ":?" and depth == 0)):
            depth += {")": 1, "(": -1}.get(body[start], 0)
            start -= 1
        chosen = body[q + 1 : colon] if holds(body[start + 1 : q]) else body[colon + 1 : end]
        body = body[: start + 1] + chosen + body[end:]
    return body


def note(f, path):
    for line in gen.notice(path).split("\n"):
        line = line.strip().strip("*/").strip()
        f.write(("//! " + line).rstrip() + "\n")


def tables(src, out):
    path = os.path.join(src, "ar9485_initvals.h")
    text = gen.strip_comments(open(path).read())
    # The AR9485 borrows this one.
    other = gen.strip_comments(open(os.path.join(src, "ar9330_1p1_initvals.h")).read())
    text += re.search(r"static const u32 ar9331_1p1_mac_postamble.*?\n};\n", other, re.S).group(0)
    for name in ("ar9565_1p0_initvals.h", "ar9565_1p1_initvals.h", "ar9462_2p0_initvals.h", "ar9462_2p1_initvals.h", "ar9003_2p2_initvals.h"):
        text += gen.strip_comments(open(os.path.join(src, name)).read())
    with open(out, "w") as f:
        f.write("//! Register initialisation tables of the AR9485 1.1, AR9565 and AR9462, converted by\n")
        f.write("//! `tools/gen9003.py` from ath9k's ar9485_initvals.h, ar9565_1p0_initvals.h,\n//! ar9565_1p1_initvals.h, ar9462_2p0_initvals.h, ar9462_2p1_initvals.h and, for one\n//! each, ar9330_1p1_initvals.h and ar9003_2p2_initvals.h (Linux v7.0).\n//! The notice of all:\n//!\n")
        note(f, path)
        for name in TABLES:
            m = re.search(r"static const u32 %s\[\]\[(\d+)\] = \{(.*?)\n\};" % name, text, re.S)
            if not m:
                print("missing", name)
                continue
            cols = int(m.group(1))
            rows = [[int(v, 0) for v in r.replace(",", " ").split()] for r in re.findall(r"\{([^{}]*)\}", m.group(2))]
            assert all(len(r) == cols for r in rows), name
            f.write("\n#[rustfmt::skip]\npub static %s: [[u32; %d]; %d] = [\n" % (name.upper(), cols, len(rows)))
            for row in rows:
                f.write("    [%s],\n" % ", ".join("0x%08x" % v for v in row))
            f.write("];\n")


def regs(src, drv, out):
    gen.HEADERS = HEADERS
    gen.pick_old_chip = pick
    global TRUE
    found = gen.defines(src)
    own, TRUE = TRUE, TRUE_9565
    later = gen.defines(src)
    TRUE = own
    used = set()
    for fn in os.listdir(os.path.join(drv, "src", "ar9003")):
        if fn not in ("regs.rs", "tables.rs"):
            used |= set(re.findall(r"\ba::([A-Z0-9_a-z]+)", open(os.path.join(drv, "src", "ar9003", fn)).read()))
    with open(out, "w") as f:
        f.write("//! Register addresses and bits of the AR9485, AR9565 and AR9462, written by `tools/gen9003.py`\n")
        f.write("//! from the ath9k headers of Linux v7.0. The notice of ar9003_phy.h, whose\n//! terms are those of the others:\n//!\n")
        note(f, os.path.join(src, "ar9003_phy.h"))
        f.write("\n// The names are those of the C headers.\n#![allow(non_upper_case_globals)]\n\n")
        for name in sorted(used):
            try:
                if name.endswith("_9565") and name not in found:
                    # Resolved while evaluated, too.
                    TRUE = TRUE_9565
                    value = gen.evaluate(name[:-5], later) & 0xFFFFFFFF
                    TRUE = own
                else:
                    value = gen.evaluate(name, found) & 0xFFFFFFFF
            except (KeyError, SyntaxError, AssertionError) as e:
                print("no value:", name, repr(e))
                continue
            f.write("pub const %s: u32 = 0x%x;\n" % (name, value))
            if name + "_S" in found and value:
                shift = gen.evaluate(name + "_S", found)
                real = (value & -value).bit_length() - 1
                if shift != real:
                    print("shift differs:", name, shift, real)
    print(len(used), "constants")


if __name__ == "__main__":
    src, drv = sys.argv[1], sys.argv[2]
    tables(src, os.path.join(drv, "src", "ar9003", "tables.rs"))
    regs(src, drv, os.path.join(drv, "src", "ar9003", "regs.rs"))
