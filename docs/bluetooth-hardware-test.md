# Bluetooth hardware checklist

Realtek: passes only on the emulated RTL8852BU (`make test-bt`).
Intel (AX200/AX201/AX210/AX211): the TLV bootloader download in `btusb` was
written from memory of Linux's btintel, with no reference source, firmware or
controller. It compiles; it has never run. Unknown or guessed: the header
sizes (RSA 644, ECDSA 320), the boot parameter (taken from command 0xFC0E),
the firmware file names, and generations older than TLV (not handled).

1. Put `ibt-XXXX-YYYY.sfi` from linux-firmware into `system/firmware/intel/`.
2. Boot with the card; the log must show `Intel: firmware ... running`, then `hciN: Intel`.
   A warning names the step that failed (missing file, download, boot event).
3. Pair a keyboard/mouse (HID) and headphones (A2DP) for 5 minutes each.
Report: VID:PID, the `ibt-*` file the log asks for, the full btusb log.
