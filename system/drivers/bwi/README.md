# bwi: Broadcom BCM4311 / BCM4312 (802.11b/g SoftMAC on SSB)

Bring-up driver for Broadcom AirForce 802.11b/g cards on Sonics Silicon
Backplane (SSB): `14e4:4311` (BCM4311) and `14e4:4312` (BCM4312), as found
in laptops such as the **Acer Extensa 5220**.

## Current status (honest)

**Stages 1–3 only — not yet tried on hardware, does not register Wi-Fi yet.**

- `stage 1`: checks PCI BAR0 and enables memory + bus mastering.
- `stage 2`: enumerates SSB cores (`PCI_BAR0_WIN = 0x80`), reads ChipCommon
  chip ID/revision, and logs the **802.11 core revision** (`0x812`).
- `stage 3`: reads and CRC-8 validates the SPROM shadow area (`0x1000`,
  rev 1–3: 64 words; rev 4: 220 words), and extracts the wireless MAC address
  (`il0mac` at `0x48`) on rev 1–3.
- `stage 4`: checks whether user-supplied firmware (`b43/ucode{5,11,13,15}.fw`)
  is present in `sys:/system/firmware/`.
- Cleanly returns `E_NODEV` until firmware loading, G-PHY/LP-PHY tuning,
  radio 2050 setup, and DMA TX/RX rings are implemented.

## Firmware note

- **Core rev 5**: compatible with **OpenFWWF** (GPLv2 open-source microcode).
- **Core rev 11 / 13 / 15** (most BCM4311/BCM4312 revisions): require Broadcom
  proprietary `b43` firmware, which is not redistributed in this repository.
  Running `log save` on real hardware tells us the exact core revision first.
