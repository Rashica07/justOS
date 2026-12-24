# rtw8922ae: Realtek RTL8922AE (Wi-Fi 7)

Driver per le schede PCIe `10ec:8922` e `10ec:892b`. **Non è provato su
hardware reale** e **non registra una radio Wi-Fi**: porta la scheda fino al
impostazione del canale 1 (20 MHz), poi si ferma, lo scrive nel registro,
spegne la scheda e il probe restituisce un errore. Trasmissione e ricezione
dei frame non sono scritte, quindi non ci sono scansione né collegamento.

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
12. `bb_sethw` (modalità MLO 1+1, quella di partenza di rtw89), PLL e
    sintetizzatori (`rtw8922a_rfk_hw_init`) e tabella di controllo IQK/DPK;
13. percorsi TX/RX (`rtw8922a_bb_cfg_txrx_path`) e canale 1 in modalità
    MLO 2+0 (`rtw8922a_set_channel_help`, MAC, baseband con i guadagni del
    file del firmware, RF). Il codice accetta i canali a 20 MHz di 2,4 e
    5 GHz, ma il driver imposta solo il canale 1.

## Cosa manca

- le correzioni di guadagno di fabbrica dell'efuse
  (`rtw8922a_set_rx_gain_normal`);
- le calibrazioni (DACK, RX DCK, IQK, DPK, TSSI, TXGAPK) e i trim di fabbrica
  (`phycap`, 0x1700);
- la potenza di trasmissione (tabelle del firmware e impostazioni per
  regione): senza, non va fatta trasmettere;
- `bb_wrap_init`, `ch_info_init` e gli algoritmi di `rtw89_phy_dm_init` (DIG,
  CFO, EDCCA, diversità d'antenna);
- l'uso degli anelli di trasmissione: descrittori (WD v2), anelli dei dati e
  della gestione, rapporti di rilascio e controllo del tag dei buffer ci sono
  (`src/desc.rs`, `src/pci.rs`), ma nessun frame viene ancora mandato; gli
  interrupt;
- i comandi H2C di una stazione (tabella CMAC G7, tabella DMAC v2, CAM degli
  indirizzi, join info, pausa dei MAC-id, adattamento di velocità, BA e
  security CAM), la registrazione della radio, scansione e collegamento;
- 6 GHz, 40/80/160/320 MHz, MLO, Bluetooth coexistence, risparmio energetico.

## Differenze da Linux

- il firmware si carica una sola volta: Linux lo carica al probe per leggere
  l'efuse, spegne e lo ricarica all'avvio dell'interfaccia;
- le code di ricezione hanno meno voci, niente interrupt (si interrogano), e
  la mitigazione degli interrupt non è impostata;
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
