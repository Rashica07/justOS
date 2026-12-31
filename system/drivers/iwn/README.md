# iwn

Driver per le schede Wi-Fi PCI Express Intel WiFi Link 5100 (`8086:4232`,
`8086:4237`) e Ultimate N WiFi Link 5300 (`8086:4235`, `8086:4236`), del 2008.

Provato su una scheda vera: la 5100 `8086:4232` di un Dell Inspiron 1750 (dicembre
2026) si collega e naviga. Le altre tre non sono provate. I test usano una scheda
simulata scritta insieme al driver: mostrano solo che il codice è coerente.

## Da dove viene

La parte hardware segue `sys/dev/pci/if_iwn.c` di OpenBSD (licenza ISC,
copyright Damien Bergamini, avviso in `src/lib.rs`). Il firmware è
`system/firmware/iwn/iwlwifi-5000-5.ucode`, da linux-firmware.

## Cosa fa

- `src/hw.rs`: accensione, ROM (MAC, antenne, canali), caricamento del
  firmware, calibrazione, code di trasmissione e ricezione, associazione.
- `src/cmd.rs`: i comandi per il firmware. `src/fw.rs`: il file del firmware.
- `src/rate.rs`: scelta della velocità, da 1 a 54 Mb/s.
- `src/radio.rs`: il lato kernel. Scansione, autenticazione e cifratura le fa
  il kernel; il driver riconosce da solo la risposta di associazione, perché il
  kernel annuncia il collegamento solo dopo lo scambio delle chiavi.
- `src/sim.rs`: la scheda simulata dei test.

Dopo un errore il firmware viene ricaricato, al massimo cinque volte di
seguito. L'interruttore Wi-Fi del computer è controllato ogni secondo.

## Cosa manca

802.11n, i 5 GHz, la cifratura nella scheda, il risparmio energetico, la
regolazione della sensibilità secondo il rumore. Le schede 5150 e 5350 (WiMAX)
non sono riconosciute: si calibrano in un altro modo.

## Il registro

| Riga | Significato |
| --- | --- |
| `stage 1` | scheda riconosciuta |
| `stage 2` | i registri rispondono e il firmware è leggibile |
| `stage 3` | ROM letta: MAC, antenne, canali |
| `the firmware runs` | firmware avviato e calibrato, radio in ascolto |
| `stage 4` | il lavoro periodico è partito |
| `stage 5` | radio registrata nel kernel |
