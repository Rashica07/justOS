# ath12k: Qualcomm Wi-Fi 7 (WCN7850)

Driver per la scheda PCI Express Qualcomm WCN7850 (FastConnect 7800,
`17cb:1107`), presente in portatili recenti. Fa la stazione su un solo
collegamento (niente MLO).

**Non provato su hardware reale.** Sul PC di build sono provati solo i
messaggi, i descrittori e l'analisi del file dei dati della scheda.

## Com'è fatto

Gli stadi sono quelli di [ath11k](../ath11k/README.md): MHI carica il
firmware, QMI gli dà memoria, dati regolatori, dati della scheda e M3, poi
anelli, copy engine, HTC, HTT e WMI; la cifratura la fa il kernel (justwifi),
alla scheda passano frame 802.11 grezzi.

Il codice in comune non è copiato:

- la libreria di ath11k (`ath11k_fw`) dà QRTR, la codifica QMI, gli elementi
  MHI, HTC, i messaggi di configurazione degli anelli HTT e quasi tutto WMI;
- `ath11k/src/mhi.rs` è identico per questo chip e viene compilato anche qui.

Di ath12k sono i registri e la finestra, i reset, gli identificativi degli
anelli, i descrittori di trasmissione e ricezione, PEER_MAP3, la selezione
dei campi ricevuti, i comandi WMI più lunghi (INIT, VDEV_CREATE, VDEV_START,
PEER_ASSOC), le richieste di memoria del firmware e la scelta dei dati in
`board-2.bin` (nome esatto con id PCI, chip e scheda; i dati regolatori sono
nello stesso file). `dev.rs`, `qmi.rs`, `hif.rs`, `dp.rs`, `radio.rs` e
`main.rs` sono quelli di ath11k adattati.

## Firmware

`system/firmware/ath12k/WCN7850/hw2.0/` (`amss.bin`, `m3.bin`, `board-2.bin`,
circa 9,6 MB con le note), da linux-firmware: vedi `WHENCE` e la licenza lì
accanto. La variante `ncm865` di linux-firmware non è inclusa.

## Fonti

Driver `ath12k` di Linux v6.12 (`drivers/net/wireless/ath/ath12k`), licenza
BSD-3-Clause-Clear, Copyright (c) 2018-2021 The Linux Foundation, (c)
2021-2024 Qualcomm Innovation Center, Inc. Il codice è riscritto in Rust,
niente è copiato.

## Limiti

- Linux non usa mai questo chip con frame grezzi e cifratura del computer (il
  suo modo abituale è "native Wi-Fi" con le chiavi nella scheda): se il
  firmware accetti davvero questa configurazione è il dubbio principale.
- Gli indirizzi dei buffer si ritrovano dal numero scritto accanto: la
  conversione dei "cookie" nella scheda non è configurata.
- Il segnale dei frame di dati non è letto: vale quello dell'ultimo frame di
  gestione.
- Solo 802.11n a 20 MHz, come ath11k: niente 802.11ac/ax/be, niente MLO.
- Solo la revisione hardware 2.0; le altre sono rifiutate.
- Niente dati della scheda per "variante" (SMBIOS): se `board-2.bin` non ha
  il nome esatto della scheda, il driver si ferma e lo scrive nel registro.
- Niente sospensione, niente registri ombra, niente modo monitor.
