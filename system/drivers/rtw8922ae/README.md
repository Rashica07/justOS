# rtw8922ae: Realtek RTL8922AE (Wi-Fi 7)

Driver per le schede PCIe `10ec:8922` e `10ec:892b`. **Non è provato su
hardware reale** e **non registra una radio Wi-Fi**: porta la scheda fino al
caricamento delle tabelle del baseband e della radio, poi si ferma, lo scrive
nel registro, spegne la scheda e il probe restituisce un errore. Impostare un
canale non è scritto, quindi non ci sono scansione né collegamento.

È un driver a parte da `rtw8852be` perché la generazione del MAC ("BE") ha
registri, caricamento del firmware, buffer, anelli PCIe e descrittori diversi.

## Passi (ognuno scrive una riga `rtw8922ae: stage N: ...`)

1. registri (BAR 2);
2. taglio del chip;
3. accensione (`rtw8922a_pwr_on_func`);
4. blocco di secure boot dell'efuse;
5. anelli DMA (canale 12 dei comandi, coda di ricezione, coda dei rilasci),
   buffer per il caricamento, reset del baseband;
6. firmware Wi-Fi e del processore del baseband, con la scelta della firma per
   i chip con secure boot;
7. efuse (tipo di scheda RFE) e indirizzo MAC;
8. buffer DLE, controllo di flusso HFC, DMAC, CMAC delle due bande (DBCC
   come in Linux), interrupt di errore;
9. PCIe dopo il MAC e primi comandi H2C;
10. tabelle del baseband sui due PHY e `bb_postinit`;
11. tabelle delle due radio e copia dei registri al firmware;
12. `bb_sethw` (modalità MLO 2+0) e tabella di controllo IQK/DPK (NCTL).

## Cosa manca

- il cambio di canale (`rtw8922a_set_channel`, `rtw8922a_set_channel_help`,
  la parte RF di `rtw8922a_rfk.c`) e la tabella dei guadagni del BB;
- le calibrazioni (DACK, RX DCK, IQK, DPK, TSSI, TXGAPK) e i trim di fabbrica
  (`phycap`, 0x1700);
- la potenza di trasmissione (tabelle del firmware e impostazioni per
  regione): senza, non va fatta trasmettere;
- `bb_wrap_init`, `ch_info_init` e gli algoritmi di `rtw89_phy_dm_init` (DIG,
  CFO, EDCCA, diversità d'antenna);
- scansione, stazione, trasmissione (descrittori v2, comandi H2C "G7"),
  ricezione dei frame, interrupt;
- 6 GHz, 40/80/160/320 MHz, MLO, Bluetooth coexistence, risparmio energetico.

## Differenze da Linux

- il firmware si carica una sola volta: Linux lo carica al probe per leggere
  l'efuse, spegne e lo ricarica all'avvio dell'interfaccia;
- le code di ricezione hanno meno voci, niente interrupt (si interrogano), e
  la mitigazione degli interrupt non è impostata;
- il tag dei buffer ricevuti non è controllato;
- con la scheda lasciata accesa si spegne prima di riaccendere.

## Test sul PC di sviluppo

`cargo test --target x86_64-unknown-linux-gnu -p rtw8922ae --lib` (da
`system/`): intestazioni del firmware distribuito (immagine principale, BB,
tabelle), firma per il secure boot, mappa dell'efuse, descrittori, quote dei
buffer, comandi H2C. Le sequenze dei registri **non** sono provate da niente.

## Fonti

Driver `rtw89` di Linux v6.18 (`rtw8922a.c`, `rtw8922ae.c`, `mac.c`,
`mac_be.c`, `pci.c`, `pci_be.c`, `efuse_be.c`, `fw.c`, `phy.c`, `phy_be.c`,
`core.c`, `cam.c` e le intestazioni), Copyright(c) Realtek Corporation,
"GPL-2.0 OR BSD-3-Clause": usato sotto BSD-3-Clause, riscritto in Rust.
`src/regs.rs` contiene solo i nomi usati, con i valori presi da quei file.

Firmware `firmware/rtw8922a_fw-3.bin` (0.35.71.0) da linux-firmware,
invariato; licenza in `firmware/LICENCE.rtlwifi_firmware.txt` e `WHENCE`.
