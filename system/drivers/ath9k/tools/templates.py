#!/usr/bin/env python3
"""Writes src/ar9003/templates.rs: the five reference EEPROM contents of
ath9k's ar9003_eeprom.c (Linux v7.0) and the offsets of `struct
ar9300_eeprom`, as a C compiler lays them out.

usage: python3 -I templates.py <dir with the ath9k headers> <driver dir> <empty work dir>
"""
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gen

NAMES = ["ar9300_default", "ar9300_x112", "ar9300_h116", "ar9300_h112", "ar9300_x113"]
BASE = ["regDmn", "txrxMask", "opCapFlags", "rfSilent", "params_for_tuning_caps", "featureEnable", "miscConfiguration", "txrxgain", "swreg"]
MODAL = ["antCtrlCommon", "antCtrlCommon2", "antCtrlChain", "xatten1DB", "xatten1Margin", "tempSlope", "voltSlope", "spurChans", "noiseFloorThreshCh", "quick_drop", "xpaBiasLvl", "txFrameToXpaOn", "txEndToXpaOff", "txClip", "antennaGain", "switchSettling", "adcDesiredSize", "txEndToRxOn", "papdRateMaskHt20", "switchcomspdt", "xlna_bias_strength"]
TOP = ["templateVersion", "macAddr", "calFreqPier2G", "calPierData2G", "calTarget_freqbin_Cck", "calTarget_freqbin_2G", "calTarget_freqbin_2GHT20", "calTargetPowerCck", "calTargetPower2G", "calTargetPower2GHT20", "ctlIndex_2G", "ctl_freqbin_2G", "ctlPowerData_2G"]
EXT1 = ["ant_div_control", "misc_enable", "tempslopextension"]


def main():
    src, drv, work = sys.argv[1:4]
    header = open(os.path.join(src, "ar9003_eeprom.h")).read()
    code = open(os.path.join(src, "ar9003_eeprom.c")).read()
    found = gen.defines(src)
    c = "#include <stdint.h>\n#include <stdio.h>\n#include <stddef.h>\n#include <string.h>\n#include <stdbool.h>\n"
    c += "typedef uint8_t u8; typedef uint16_t u16, __le16; typedef uint32_t u32, __le32; typedef int32_t s32;\n"
    c += "#define __packed __attribute__((packed))\n#define cpu_to_le16(x) (x)\n#define cpu_to_le32(x) (x)\nstruct ath_hw; struct ath9k_channel;\n"
    body = header + code[code.index("#define LE16") : code.index("static const struct ar9300_eeprom *ar9300_eep_templates")]
    body = re.sub(r"static int ar9003_hw_power_interpolate\(.*?\);", "", body, flags=re.S)
    for name in sorted(set(re.findall(r"\b(?:AR5416|AR_EEPROM|CTL|EDGES|FREQ2FBIN|ATH9K)\w*", body))):
        if name in found and not re.search(r"#define\s+%s\b" % name, body):
            c += "#define %s (%s)\n" % (name, found[name])
    macro = re.search(r"#define FREQ2FBIN.*", open(os.path.join(src, "eeprom.h")).read()).group(0)
    c += macro + "\n" + body
    c += "int main(void) {\n"
    for prefix, names in (("", TOP), ("baseEepHeader.", BASE), ("modalHeader2G.", MODAL), ("base_ext1.", EXT1)):
        for n in names:
            c += 'printf("O %s %%zu\\n", offsetof(struct ar9300_eeprom, %s%s));\n' % (n, prefix, n)
    for n in NAMES:
        c += '{ const u8 *p = (const u8 *)&%s; printf("T %s"); for (size_t i = 0; i < sizeof %s; i++) printf(" %%d", p[i]); puts(""); }\n' % (n, n, n)
    c += "return 0; }\n"
    path = os.path.join(work, "templates.c")
    open(path, "w").write(c)
    subprocess.run(["cc", "-w", "-o", path[:-2], path], check=True)
    lines = subprocess.run([path[:-2]], check=True, capture_output=True, text=True).stdout.splitlines()
    with open(os.path.join(drv, "src", "ar9003", "templates.rs"), "w") as f:
        f.write("//! The reference EEPROM contents the cards' compressed blocks start from and\n")
        f.write("//! where the fields are, written by `tools/templates.py` from ath9k's\n//! ar9003_eeprom.[ch] (Linux v7.0). Their notice:\n//!\n")
        for line in gen.notice(os.path.join(src, "ar9003_eeprom.c")).split("\n"):
            line = line.strip().strip("*/").strip()
            f.write(("//! " + line).rstrip() + "\n")
        f.write("\n")
        for line in lines:
            w = line.split()
            if w[0] == "O":
                f.write("pub const %s: usize = %s;\n" % (re.sub(r"(?<=[a-z])(?=[A-Z0-9])", "_", w[1]).upper(), w[2]))
        size = len(lines[-1].split()) - 2
        f.write("\npub const SIZE: usize = %d;\n" % size)
        f.write("\n#[rustfmt::skip]\npub static TEMPLATES: [[u8; SIZE]; %d] = [\n" % len(NAMES))
        for line in lines:
            w = line.split()
            if w[0] == "T":
                f.write("    // %s\n    [\n" % w[1])
                for i in range(2, len(w), 24):
                    f.write("        %s,\n" % ", ".join(w[i : i + 24]))
                f.write("    ],\n")
        f.write("];\n")
        print(size, "bytes")


if __name__ == "__main__":
    main()
