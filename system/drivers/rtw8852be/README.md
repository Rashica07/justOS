# rtw8852be: Realtek RTL8852BE e famiglia (Wi-Fi 6)

Il driver delle schede Wi-Fi Realtek RTL8852BE (PCI `10ec:b852`,
`10ec:b85b`), RTL8852CE (Wi-Fi 6E, PCI `10ec:c852`), RTL8852AE (PCI
`10ec:8852`, `10ec:a85a`), RTL8851BE (una sola antenna, PCI `10ec:b851`) e
RTL8852BE-VT, cioè RTL8852BT (PCI `10ec:b520`).
**Non è provato su hardware.** Tutti i passi sono scritti; ognuno scrive nel
registro cosa ha fatto, così un avvio sulla scheda vera dice dove si ferma.

I passi:

1. mappa i registri (BAR 2, fino a 512 KiB: MAC, baseband e radio, e la
   finestra indiretta a 0x40000);
2. legge la revisione del chip (SYS_CFG1 e il taglio analogico);
3. accende il chip (la sequenza dell'8852B);
4. legge l'efuse: indirizzo MAC, tipo di RFE, paese, calibrazione;
5. sceglie l'immagine del firmware per la revisione e ne controlla le sezioni;
6. riaccende il chip con i valori dell'efuse e attiva il DMA dell'host;
7. prepara il DMAC per il caricamento (buffer DLE, controllo di flusso del
   canale dei comandi);
8. dà alla scheda gli anelli DMA;
9. avvia la CPU della scheda in modalità di caricamento;
10. manda l'intestazione del firmware sul canale dei comandi (CH12);
11. manda le sezioni del firmware;
12. aspetta che il firmware parta (9-12 fino a cinque volte, come rtw89);
13. **MAC**: clock di baseband e radio, tutte le funzioni di DMAC e CMAC, i
    buffer nella divisione normale (SCC), il controllo di flusso di ogni
    canale, lo scheduler, i motori MPDU e di sicurezza, i blocchi del CMAC
    (CAM degli indirizzi, filtri di ricezione, CCA, NAV, TMAC, RMAC, PTCL),
    i rapporti di rilascio, i canali PCIe aperti;
14. **BB e RF**: le tabelle di baseband, radio A e B e NCTL prese dagli
    elementi del file del firmware, scelte per tipo di RFE e revisione (il
    formato con le intestazioni e i rami IF/ELIF/ELSE), e le pagine dei
    registri radio mandate al firmware; la tabella dei guadagni, le
    calibrazioni (DACK, RX DCK, IQK, DPK, TSSI) e le tabelle della potenza
    di trasmissione **mancano**;
15. **la stazione**: porta 0, le tabelle del MAC id 0, e i comandi al
    firmware (ruolo di client, join_info "non collegato", CAM degli
    indirizzi con il MAC della scheda, tabella CMAC predefinita); le
    risposte C2H del firmware provano che il canale H2C/C2H funziona;
16. **canale**: il canale 1 (MAC, baseband a 20 MHz, RF 0x18 di tutti e due
    i percorsi con l'attesa dell'aggancio del sintetizzatore);
17. **ascolto**: il filtro di ricezione aperto (ogni frame all'host, il
    kernel filtra da sé) e un conteggio di 200 ms sui canali 1, 6 e 11;
18. il thread di ricezione: l'interruzione della scheda (MSI o linea) più
    un giro ogni 10 ms; i frame 802.11 vanno al kernel con `wifi_receive`,
    lo stato PPDU dà il segnale, i messaggi C2H vanno nel registro;
19. la trasmissione: frame di gestione su CH8 (CCK 1M a 2,4 GHz, OFDM 6M a
    5 GHz) e dati su ACH0, una pagina WD per frame: OFDM 12M, o con un
    access point 802.11n la velocità scelta dal firmware (20 MHz, fino a
    144 Mb/s nominali) e a gruppi (A-MPDU), che la scheda accetta anche in
    ricezione;
20. registra la radio con `wifi_register` (canali 1-13 e i canali a 5 GHz
    senza DFS: 36-48, 149-165). La ricerca delle reti, WPA2/WPA3 e DHCP
    sono la stazione del kernel (`justwifi`), provata con `make test-wifi`.

Mancano ancora le calibrazioni della radio e la potenza di trasmissione
(senza, la radio può sentire male e trasmettere debole), i 40 e 80 MHz e le
velocità 802.11ac/ax, la coesistenza con il Bluetooth, il risparmio
energetico e i canali DFS.

Il codice è diviso così: `fw.rs` (il file del firmware), `desc.rs` (i
descrittori di trasmissione e ricezione e le intestazioni H2C), `quota.rs`
(le quote dei buffer), `h2c.rs` (i comandi al firmware e l'intestazione
C2H) e `phytbl.rs` (le tabelle di BB e RF e i valori dei canali) formano una
libreria provata con `make check`; `pci.rs` (anelli DMA e PCIe), `fwdl.rs`
(DMAC, CPU della scheda, caricamento), `mac.rs` (passo 13 e porta),
`phy.rs` (baseband, radio, canali), `radio.rs` (ricezione, trasmissione,
la radio per il kernel) e `main.rs` (accensione, efuse, i passi) sono il
driver.

Ogni passo scrive una riga `rtw8852be: stage N: ...` nel registro (`log` nel
terminale, o la seriale): sono le righe da mandare dopo un avvio sulla
scheda vera. Se tutto va bene l'ultima è `stage 20: Wi-Fi radio N
registered`; se un passo non riesce, la riga `stage N failed` dice cosa
aspettava e il valore del registro, e il driver spegne la scheda. Ogni
attesa ha un limite di tempo: l'avvio non si blocca. Le righe da guardare
per prime: `stage 14` (quante scritture, `SWSI timeouts` deve essere 0, il
registro RF 0x00 non `0xfffff`), `stage 15` (quanti C2H tornano), `stage
16` (`synthesizer locked`) e `stage 17` (quanti frame sente). Dopo, ogni
minuto, una riga `radio:` con i frame ricevuti e mandati.

## Licenze

- **Codice.** Registri, bit e sequenze vengono dal driver rtw89 di Linux
  (`rtw8852b.c`, `rtw8852b_common.c`, `rtw8852b_common.h`,
  `rtw8852b_rfk.c`, `mac.c`, `mac.h`, `efuse.c`, `fw.c`, `fw.h`, `phy.c`,
  `phy.h`, `cam.c`, `cam.h`, `pci.c`, `pci.h`, `txrx.h`, `core.c`,
  `core.h`, `reg.h`), Copyright(c) 2019-2022 Realtek Corporation, con licenza "GPL-2.0 OR BSD-3-Clause": justOS li usa con la BSD-3-Clause.
  Il codice è riscritto in Rust, nessuna riga copiata. Per l'RTL8851BE
  anche `rtw8851b.c`, `rtw8851b_rfk.c`, `rtw8851b_table.c`, `rtw8851be.c` e
  `util.h` del tag v6.18, Copyright(c) 2022-2023 Realtek Corporation, stessa
  doppia licenza (usati con la BSD-3-Clause); per l'RTL8852BT
  `rtw8852bt.c`, `rtw8852bt_rfk.c` e `rtw8852bte.c`, Copyright(c) 2024
  Realtek Corporation, idem.
- **Firmware.** `firmware/rtw8852b_fw-2.bin` è il file di linux-firmware
  (`rtw89/rtw8852b_fw-2.bin`, sha256 `0b8b054e…87aaba`), non modificato.
  Licenza: `firmware/LICENCE.rtlwifi_firmware.txt` (ridistribuibile solo in
  forma binaria e senza modifiche, con quell'avviso; vietato il reverse
  engineering).
- **RTL8851BE.** `firmware/rtw8851b_fw.bin` è `rtw89/rtw8851b_fw.bin` di
  linux-firmware, non modificato (1164440 byte, sha256
  `945c854d…4eee170b`), con la stessa licenza.
  `firmware/rtw8851b_tables.bin` (23612 byte) contiene i dati di
  `rtw8851b_table.c`, riordinati in binario da uno script.
- **RTL8852BT.** `firmware/rtw8852bt_fw.bin` è `rtw89/rtw8852bt_fw.bin` di
  linux-firmware, non modificato (1078650 byte, sha256 `74aa34f5…f044a331`), con la
  stessa licenza.
- **RTL8852AE.** `firmware/rtw8852a_fw.bin` è `rtw89/rtw8852a_fw.bin` di
  linux-firmware (sha256 `7eb1fe45…d04b0159`), non modificato, con la
  stessa licenza. `firmware/rtw8852a_tables.bin` contiene i dati delle
  tabelle di `rtw8852a_table.c` di rtw89 (Copyright(c) 2019-2020 Realtek
  Corporation, "GPL-2.0 OR BSD-3-Clause", usato con la BSD-3-Clause),
  solo riordinati in binario.

## RTL8851BE

La RTL8851BE (Wi-Fi 6, un solo percorso radio) segue `rtw8851b.c`,
`rtw8851b_rfk.c`, `rtw8851be.c`, `mac.c` ed `efuse.c` di rtw89, Linux
**v6.18**:

- accensione e spegnimento dell'8851B; il taglio del chip, se il registro
  dice A, è riletto dall'efuse;
- buffer DLE (`wde_size6`), controllo di flusso (solo ACH0-3 e CH8/CH9) e
  clock dell'AXI DMA propri;
- firmware `rtw8851b_fw.bin` (immagine "CE"); il file non ha tabelle: BB,
  radio A e NCTL vengono da `rtw8851b_table.c`, in
  `firmware/rtw8851b_tables.bin` (stesso formato di quelle dell'8852A),
  seguite dalle scritture di `rtw8851b_nctl_post_defs`;
- un percorso radio e un flusso: tabella CMAC con il solo percorso A, rate
  adaptation senza MCS 8-15, `WIFI_ONE_STREAM` al kernel;
- uscite del commutatore TX/RX e, sulle schede con RFE di due antenne, i
  GPIO 16 e 17; trim di fabbrica del termometro e della polarizzazione del
  PA; ritardo dell'ADC dall'efuse;
- canale a 20 MHz con le regole dell'8851B: SCO e FIR CCK, spuria sui
  canali 151, 153 e 155, riduzione del fattore di cresta, controllo
  dell'aggancio del sintetizzatore.

Mancano, come per gli altri chip, le calibrazioni e le tabelle della
potenza, e anche le correzioni di guadagno (tabella `bb_reg_gain` ed
efuse). Il passo 3 e le righe di registro sono gli stessi degli altri chip
(al passo 14 il percorso B risulta zero). **Non è provata su hardware.**

## RTL8852BE-VT (RTL8852BT)

La `10ec:b520` è quasi un'8852B; le differenze vengono da `rtw8852bt.c`,
`rtw8852bt_rfk.c`, `rtw8852bte.c`, `rtw8852b_common.c` e `mac.c` di rtw89,
Linux **v6.18**:

- accensione e spegnimento propri (regolatore always-on, nessun valore del
  regolatore analogico);
- buffer di 458752 byte con le sue quote DLE e il suo controllo di flusso,
  clock dell'AXI DMA, reset del blocco di ricezione;
- firmware `rtw8852bt_fw.bin` (immagine "CE"), con le tabelle di BB, radio
  A/B e NCTL al suo interno;
- canale a 20 MHz: ADC e banda stretta propri, spuria a 5760 MHz, aggancio
  del sintetizzatore con il suo trigger.

Mancano le stesse cose degli altri chip. **Non è provata su hardware.**

## RTL8922AE (Wi-Fi 7): non c'è

La `10ec:8922` **non è supportata** e il manifest non la prende: è la
generazione successiva del MAC ("BE"), e quasi niente del percorso di questo
driver (generazione "AX") le si applica. Per scriverla, dal driver rtw89 di
Linux **v6.18**, servono:

- **accensione** (`rtw8922a.c`: `rtw8922a_pwr_on_func`,
  `rtw8922a_pwr_off_func`, `rtw8922a_mac_enable_bb_rf`);
- **efuse** (`efuse_be.c`): lettura fisica e logica nuove, mappa logica a
  blocchi (`rtw8922a_efuse_blocks`, 0x70000 di spazio, 0x1300 byte fisici),
  calibrazione a 0x1700;
- **MAC** (`mac_be.c`, `rtw89_mac_gen_be`): `sys_init`, `trx_init` (DMAC e
  CMAC), buffer DLE (589824 byte, quote proprie), controllo di flusso, CPU
  della scheda e caricamento del firmware;
- **firmware** `rtw8922a_fw-4.bin` o precedente (formato massimo 4): oltre
  al firmware Wi-Fi c'è quello del microcontrollore del baseband
  (`bbmcu_nr` 1), da caricare insieme; le tabelle di BB, radio A/B e NCTL
  sono elementi del file (visti in `rtw8922a_fw-3.bin`);
- **PCIe** (`pci_be.c`, `rtw8922ae.c`): registri di inizializzazione, DMA e
  interruzioni nuovi, niente BD RAM, indirizzi dei frame nel formato v1;
- **descrittori** v2: trasmissione (`txwd_body_v2`, `txwd_info_v2`),
  comandi (`rxdesc_short_v2`) e ricezione (`rtw89_core_query_rxdesc_v2`);
- **comandi H2C** diversi: tabelle CMAC "G7", tabella DMAC v2, CAM di
  sicurezza v2, BA CAM v1, e le varianti v1 o v2 di ruolo, stazione e
  canale da controllare in `fw.c`;
- **baseband e radio** (`phy_be.c`, `rtw8922a.c`): banco dei registri e
  preinizializzazione del BB, i due PHY e le modalità MLO/DBCC
  (`rtw8922a_ctrl_mlo`), il cambio di canale
  (`rtw8922a_set_channel`, `..._help`) e la radio (`rtw8922a_rfk.c`).

Sono alcune migliaia di righe di sequenze: meglio un driver a parte, o un
secondo percorso completo accanto a questo, che un innesto parziale.

## RTL8852CE

La RTL8852CE usa lo stesso percorso, con le differenze del chip prese da
rtw89 (`rtw8852c.c`, `rtw8852ce.c`, `pci.c`, `mac.c`):

- accensione e spegnimento dell'8852C (niente trim dei regolatori);
- firmware `rtw8852c_fw-1.bin` di linux-firmware, con le sue tabelle di BB
  e RF;
- buffer DLE più grandi (458752 byte), il dodicesimo quota PLE (rapporti di
  trasmissione), il controllo di flusso ai registri 0x1700 con tutti i 12
  canali;
- PCIe: registri DMA "V1", i canali CH10 e CH11, l'equalizzatore del PHY
  fermato, gli interrupt con l'indicatore 0x30B0;
- descrittori di trasmissione v1 (corpo di 32 byte, indirizzi a pezzi di
  2044 byte) e il descrittore corto dei comandi del firmware;
- canale a 20 MHz sul baseband e sulla radio dell'8852C.

Anche questa parte **non è provata su hardware**: il registro dice a quale
`stage` si ferma.

## RTL8852AE

La RTL8852AE, il primo chip della famiglia, segue `rtw8852a.c`,
`rtw8852ae.c`, `pci.c` e `mac.c` di rtw89:

- accensione e spegnimento con le tabelle di passi di rtw89
  (`rtw8852a_pwron`, `rtw8852a_pwroff`, righe PCIe), filtrate per il taglio
  del chip; niente trim dei regolatori né accesso XTAL SI;
- efuse letto dopo aver scelto il banco Wi-Fi, senza la sequenza di
  alimentazione del taglio A;
- firmware `rtw8852a_fw.bin` di linux-firmware (solo l'immagine normale,
  niente "CE"); il file non contiene tabelle, quindi quelle di BB, radio A/B
  e NCTL vengono da `rtw8852a_table.c` di rtw89 (BSD-3-Clause), convertite
  in `firmware/rtw8852a_tables.bin` da uno script (formato: `R52T`, numero
  di tabelle, poi per ognuna id, percorso, numero di coppie e le coppie
  indirizzo/valore, tutto little-endian);
- quote DLE e controllo di flusso dell'8852A (tutti i 12 canali, 1896
  pagine pubbliche);
- PCIe: 13 canali di trasmissione con la BD RAM doppia, CH10 e CH11 ai
  registri 0x13xx, descrittori troncati solo sul taglio C, LTR attivato
  (saltato se i registri danno valori d'errore);
- radio sempre ad accesso diretto (finestre 0xC000 e 0xD000 del baseband),
  con i ritardi delle tabelle e tutte le scritture rimandate al firmware;
- canale a 20 MHz con le regole dell'8852A: radio impostata dal baseband,
  CCK, FIR, eliminazione delle spurie sui canali 151, 153 e 155.

Anche questa parte **non è provata su hardware**.
