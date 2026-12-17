# rtw88: Realtek Wi-Fi 5 (RTL8821CE, RTL8822BE, RTL8822CE)

Il driver delle schede Wi-Fi Realtek RTL8821CE (802.11ac, una antenna),
RTL8822BE e RTL8822CE (802.11ac, due antenne, 2T2R), con Bluetooth sulla stessa
scheda, molto diffuse nei portatili e nelle schede M.2 vendute a parte. **Non è provato su hardware.** Tutti i
passi sono scritti; ognuno scrive nel registro cosa ha fatto, così un
avvio sulla scheda vera dice dove si ferma.

| Chip | ID PCI | Firmware |
|---|---|---|
| RTL8821CE | `10ec:b821`, `10ec:c821` | `rtw88/rtw8821c_fw.bin` |
| RTL8822BE | `10ec:b822` | `rtw88/rtw8822b_fw.bin` |
| RTL8822CE | `10ec:c822`, `10ec:c82f` | `rtw88/rtw8822c_fw.bin` |

I passi:

1. mappa i registri (il BAR di memoria da 64 KiB);
2. accende la scheda (la sequenza di accensione del chip) e legge l'eFuse:
   indirizzo MAC, tipo di RFE (antenna condivisa col Bluetooth o no),
   cristallo, potenza di trasmissione per canale;
3. scompone il firmware di `system/firmware/rtw88` (DMEM, IMEM, EMEM);
4. lo carica nelle pagine riservate della scheda attraverso la coda dei
   beacon, lo copia con il DMA interno (DDMA) controllando la somma, lo
   avvia e aspetta che dica di essere pronto;
5. il MAC: code di trasmissione, pagine della memoria, coda H2C, tempi,
   filtro di ricezione;
6. le tabelle del baseband e della radio (dal driver di Linux, con le
   condizioni per tipo di scheda), il firmware informato del chip, la
   calibrazione I/Q fatta dal firmware; sull'RTL8822CE anche la
   calibrazione dei DAC e degli ADC, le correzioni dell'eFuse (temperatura,
   guadagno, polarizzazione) e le due antenne in ricezione;
   sull'RTL8822BE le soglie CCA e i commutatori del front-end secondo il
   tipo di RFE (2, 3 o 5, gli stessi che conosce Linux) e le due antenne
   in ricezione;
7. il canale 1 e il nostro indirizzo;
8. il thread di ricezione (l'interruzione più un giro ogni 10 ms);
9. la radio registrata con `wifi_register` (canali 1-13 e i canali a 5 GHz
   senza DFS: 36-48, 149-165).

Dopo, la stazione del kernel (`justwifi`) fa la ricerca delle reti,
l'autenticazione e WPA2/WPA3: il driver cambia canale (baseband, MAC,
radio, potenza), manda e riceve frame 802.11 grezzi. I frame partono a
velocità fisse: CCK 1M (2,4 GHz) o OFDM 6M (5 GHz) per la gestione, OFDM
24M per i dati; la cifratura CCMP la fa il kernel. Al collegamento
l'indirizzo dell'access point va in BSSID.

Mancano: i 40 e 80 MHz, il controllo della velocità, la cifratura in
hardware, la coesistenza col Bluetooth, il controllo della potenza con la
temperatura, le tabelle dei limiti di potenza, il risparmio energetico,
la DPK dell'RTL8822CE. RTL8822BE e RTL8822CE trasmettono un solo
flusso, sull'antenna A.

Il codice è diviso così: `lib.rs`, `table8821c.rs`, `table8822b.rs` e `table8822c.rs` (registri, tabelle e
loro condizioni, eFuse, potenza, file del firmware, descrittori, pacchetti
H2C) sono una libreria provata con `make check`, anche sul file del
firmware vero; `hw.rs` (registri, accensione, anelli DMA, firmware, MAC,
canali), `r8822b.rs` e `r8822c.rs` (le parti proprie di RTL8822BE e RTL8822CE), `radio.rs` (passi 7-9) e `main.rs` sono il driver.

Ogni passo scrive una riga `rtw88: stage N: ...` nel registro (`log` nel
terminale, o la seriale): sono le righe da mandare dopo un avvio sulla
scheda vera. Se tutto va bene l'ultima è `stage 9: Wi-Fi radio N
registered`; se un passo non riesce, la riga `stage N failed` dice cosa
aspettava e il valore del registro. Ogni attesa ha un limite di tempo.

## Licenze

- **Codice.** Registri, tabelle e sequenze vengono dal driver rtw88 di
  Linux (`mac.c`, `pci.c`, `fw.c`, `phy.c`, `efuse.c`, `rtw8821c.c`,
  `rtw8821c_table.c`, `rtw8822b.c`, `rtw8822b_table.c`, `rtw8822c.c`, `rtw8822c_table.c`),
  Copyright(c) 2018-2019 Realtek Corporation, doppia licenza
  GPL-2.0/BSD-3-Clause, usata qui come BSD-3-Clause. Le tabelle
  sono generate dal file di Linux; il resto è riscritto in Rust.
- **Firmware.** `rtw8821c_fw.bin`, `rtw8822b_fw.bin` e `rtw8822c_fw.bin` in
  `rootfs/system/firmware/rtw88/` vengono da
  linux-firmware (`rtw88/`, sha256 in `WHENCE`), non modificati. Licenza:
  `LICENCE.rtlwifi-firmware.txt` (ridistribuibile in forma binaria, senza
  modifiche, con quell'avviso).
