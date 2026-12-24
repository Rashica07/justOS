# ath9k: Wi-Fi Atheros 802.11n della famiglia AR9002

Schede PCIe AR9285 (`168c:002b`) e AR9287 (`168c:002e`), presenti in molti
portatili del 2009-2012. Non serve nessun file di firmware.

**Non provato su hardware.** Nessuno di noi ha la scheda: il codice è stato
controllato solo con i test sulla macchina di sviluppo, anche con un chip
simulato.

## Cosa fa

- accensione, reset e identificazione del chip (AR9285 1.2, AR9287 1.1 e
  successivi; le altre revisioni sono rifiutate con una riga nel registro);
- lettura e controllo dell'EEPROM (magic, somma, versione);
- tabelle di inizializzazione, canali 1-13 a 2,4 GHz, 20 MHz;
- calibrazioni (offset e perdita di portante, amplificatore dell'AR9285,
  rumore di fondo, I/Q, compensazione di temperatura dell'AR9287);
- potenza di trasmissione dall'EEPROM, con il limite di 20 dBm meno il
  guadagno dell'antenna e tutti i limiti di banda scritti nell'EEPROM;
- anelli DMA, una coda di trasmissione, controllo della velocità dallo stato
  di ogni frame, interrupt, interruttore radio;
- stazione tramite `justwifi` (ricerca, WPA, cifratura fatta dal kernel),
  A-MPDU solo in ricezione.

Il registro scrive `stage 1` ... `stage 5`, per capire su una scheda vera fin
dove arriva.

## Cosa manca

- **AR9380, AR9485, AR9462, AR9565** (famiglia AR9003, `168c:0030`, `0032`,
  `0034`, `0036`): non sono scritti e non sono nel manifesto;
- 40 MHz, intervallo di guardia corto, A-MPDU in trasmissione, RTS/CTS e
  protezione 802.11b;
- ANI (adattamento al disturbo), risparmio energetico, sospensione e
  ripresa, coesistenza Bluetooth, scelta via software dell'antenna;
- cifratura in hardware (la key cache viene svuotata e resta spenta);
- schede AR9287 con controllo di potenza ad anello chiuso: rifiutate;
- canale 14.

## Scelte diverse da Linux

- Il codice regionale dell'EEPROM non viene tradotto in un dominio: per ogni
  modo vale il limite più basso fra tutte le tabelle di banda.
- Il controllo della velocità è uno semplice, scritto per questo driver.

## Fonti

Driver `ath9k` di Linux v6.12 (`drivers/net/wireless/ath/`: `reg.h`,
`ath9k/hw.c`, `ar9002_*.c`, `ar9002_initvals.h`, `ar5008_phy.c`, `calib.c`,
`eeprom*.c`, `mac.c`, `xmit.c`, `recv.c`, `key.c`, `pci.c`), licenza ISC,
Copyright (c) 2008-2011 Atheros Communications Inc.; l'avviso è in
`src/lib.rs`, `src/regs.rs` e `src/tables.rs`.

`src/regs.rs` e `src/tables.rs` sono generati dagli header:

    python3 -I tools/gen.py <cartella con gli header di ath9k> <cartella del driver>

La cartella degli header contiene i file di `ath9k/`, e `ath/reg.h` nella
cartella sopra.
