# ath11k

Driver per le schede Wi-Fi 6 Qualcomm su PCIe: QCA6390 (17cb:1101),
WCN6855 (17cb:1103) e QCN9074 (17cb:1104).

**Stato: incompleto e mai provato su una scheda.**

Fatto:
- riconoscimento della scheda, mappatura del BAR 0 e accesso a finestre
  ai registri oltre 512 KiB;
- reset della scheda (sequenza di Linux: LTSSM, WLAON, SOC reset) e reset MHI;
- lettura dello stato MHI e dell'ambiente di esecuzione (BHI EXECENV);
- in `fw.rs`, testati sul PC di build: parser di `board-2.bin`, intestazioni
  QRTR, codifica e decodifica dei messaggi QMI a TLV, elementi degli anelli MHI.

Manca:
- caricamento del firmware via BHI/BHIE e passaggio a mission mode;
- canali IPCR, QRTR e la sequenza QMI WLFW (host_cap, memoria, BDF, M3);
- Copy Engine, HTC, WMI, scansione e percorso dati.

Per questo il driver non registra ancora nessuna radio.

Le sequenze seguono il driver Linux ath11k (Copyright The Linux Foundation e
Qualcomm Innovation Center, licenza ISC), riscritte in Rust senza copiare
codice.
