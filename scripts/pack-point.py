#!/usr/bin/env python3
"""Packs Point (apps/point) into rootfs/apps/justbrowse.asp.

The archive depends on the sources alone: the same ones give the same bytes.
With --check, only says whether the archive is up to date.
"""
import io
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "apps/point"
TARGET = ROOT / "rootfs/apps/justbrowse.asp"


def files(data):
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        return {n: z.read(n) for n in z.namelist()}


out = io.BytesIO()
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for path in sorted(p for p in SOURCE.rglob("*") if p.is_file()):
        info = zipfile.ZipInfo(path.relative_to(SOURCE).as_posix(), (2026, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        z.writestr(info, path.read_bytes())
if "--check" in sys.argv:
    if not TARGET.exists() or files(TARGET.read_bytes()) != files(out.getvalue()):
        sys.exit("rootfs/apps/justbrowse.asp is not apps/point: run scripts/pack-point.py")
else:
    TARGET.write_bytes(out.getvalue())
    print(f"{TARGET.relative_to(ROOT)}: {len(out.getvalue()) // 1024} KiB")
