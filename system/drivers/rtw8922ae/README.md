# rtw8922ae: Realtek RTL8922AE (Wi-Fi 7)

Driver per le schede PCIe `10ec:8922` e `10ec:892b`. **Non è provato su
hardware reale.** Registra una radio Wi-Fi con i canali a 20 MHz di 2,4 e
5 GHz e le velocità 802.11n. Le calibrazioni della radio le esegue il
firmware su richiesta del driver: i comandi seguono Linux ma, come il resto,
nessuno li ha visti funzionare.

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
13. percorsi TX/RX (`rtw8922a_bb_cfg_txrx_path`), calibrazioni di avvio sui
    due PHY (DACK e RX DCK; il registro dice quante riescono) e canale 1 in modalità
    MLO 2+0 (`rtw8922a_set_channel_help`, MAC, baseband con i guadagni del
    file del firmware, RF). Il codice accetta i canali a 20 MHz di 2,4 e
    5 GHz. Poi le tabelle della potenza di trasmissione
    (`rtw8922a_set_txpwr`), riscritte a ogni cambio di canale;
14. rapporto del PHY davanti ai frame (potenza del segnale), porta 0 e
    comandi della stazione (`rtw89_mac_vif_init`);
15. filtro di ricezione aperto e ascolto sui canali 1, 6 e 11 (200 ms
    l'uno), con il conto dei frame sentiti;
16. thread che interroga le code ogni 10 ms;
17. da qui, a ogni collegamento, le calibrazioni del canale
    (`rtw8922a_rfk_channel`: TXGAPK, IQK, TSSI, DPK, RX DCK), a code di
    trasmissione ferme; una che fallisce si scrive nel registro e si va
    avanti, come in Linux;
18. radio registrata nel kernel.

## Cosa manca

- i trim di fabbrica (`phycap`, 0x1700: temperatura, PA e PAD);
- i limiti di potenza per paese: valgono sempre quelli mondiali (`RTW89_WW`)
  del file del firmware (`src/txpwr.rs`); SAR e guadagno d'antenna;
- gli algoritmi di `rtw89_phy_dm_init` (DIG, CFO, EDCCA, diversità
  d'antenna);
- gli interrupt; la security CAM (cifra il kernel); l'esito della
  trasmissione nei rapporti di rilascio non è usato;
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
buffer, comandi H2C, calibrazioni compresa la tabella delle temperature. Le sequenze dei registri **non** sono provate da niente.

## Fonti

Driver `rtw89` di Linux v6.18 (`rtw8922a.c`, `rtw8922ae.c`, `mac.c`,
`mac_be.c`, `pci.c`, `pci_be.c`, `efuse_be.c`, `fw.c`, `phy.c`, `phy_be.c`,
`core.c`, `cam.c` e le intestazioni), Copyright(c) Realtek Corporation,
"GPL-2.0 OR BSD-3-Clause": usato sotto BSD-3-Clause, riscritto in Rust.
`src/regs.rs` contiene solo i nomi usati, con i valori presi da quei file.

Firmware `firmware/rtw8922a_fw-3.bin` (0.35.71.0) da linux-firmware,
invariato; licenza in `firmware/LICENCE.rtlwifi_firmware.txt` e `WHENCE`.
