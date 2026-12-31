# mt76x2u: MediaTek MT7612, MT7632 e MT7662 (USB e PCI Express)

Il driver delle chiavette Wi-Fi 802.11ac/n MediaTek a due antenne, 2,4 e
5 GHz: molte chiavette USB 3 «AC1200» (Alfa AWUS036ACM, Netgear A6210,
Asus USB-AC55, l'adattatore senza fili Xbox) usano questo chip. Guida anche
le schede PCI Express con lo stesso chip (MT7612E, MT7662E, MT7602E), spesso
mini PCIe o M.2 nei portatili e nei router. **Non è
provato su hardware**: i calcoli hanno test sull'host, i registri veri non
li ha mai visti nessuno da qui. Ogni passo scrive nel registro cosa ha
fatto, così un avvio con l'hardware vero dice dove si ferma.

| Chip | ID (tutti in `driver.manifest`) |
|---|---|
| MT7612U | `0e8d:7612`, `0b05:1833`, `0b05:17eb`, `0b05:180b`, `7392:b711`, `0846:9014`, `0846:9053`, `2357:0137`, `045e:02e6`, `045e:02fe`, … |
| MT7632U, MT7662U | `0e8d:7632`, `0471:2126`, `0471:7600`, `2c4e:0103`, … |
| MT7612E, MT7662E, MT7602E (PCI) | `14c3:7612`, `14c3:7662`, `14c3:7602` |

Il firmware sono due file, `mediatek/mt7662_rom_patch.bin` (la correzione
della ROM) e `mediatek/mt7662.bin`, in `rootfs/system/firmware`.

## Fasi

1. L'interfaccia con due endpoint bulk IN (pacchetti, risposte ai comandi)
   e sei bulk OUT (comandi, dati per priorità). Su PCI Express: i registri
   in memoria (BAR 0) e quattro anelli DMA (dati e comandi, pacchetti e
   risposte), con il risparmio energetico del collegamento (ASPM) spento.
2. Il numero del chip, l'EEPROM (indirizzo MAC, bande, amplificatori,
   guadagni, potenze), l'accensione della radio. Su PCI Express anche il MAC
   e gli anelli, che servono ai comandi del firmware.
3. I due file del firmware.
4. La correzione della ROM e il firmware caricati e avviati.
5. Il MAC, con le tabelle di stazioni e chiavi vuote, e le tabelle della
   radio, che carica il firmware secondo la scheda.
6. Il primo canale, con le prime calibrazioni.
7. Trasmettitore e ricevitore accesi.
8. Il thread che legge i pacchetti; su PCI Express lo sveglia l'interrupt, e
   comunque ogni 10 ms.
9. La radio registrata nel kernel (`wifi_register`).

Le calibrazioni lunghe (dispersione dell'oscillatore, I/Q, forma del
segnale) si fanno solo sul canale dove si resta: prima del pacchetto di
autenticazione, non a ogni passo della scansione. Da collegati, una volta
al secondo: la potenza corretta con la misura del chip (TSSI) o, sulle
schede che non la fanno, con la temperatura, il guadagno
in ricezione secondo segnale e disturbi, la velocità.

La velocità la sceglie il driver, dal segnale ricevuto e dal contatore dei
frame ripetuti (`TX_STA_1`). La disposizione di quel contatore (riusciti
sotto, ripetuti sopra) è dedotta: se è sbagliata, la velocità
scelta è solo peggiore.

## Cosa manca

- I canali a 40 e 80 MHz e le velocità 802.11ac: usa l'802.11n a 20 MHz,
  due flussi, 144 Mb/s nominali.
- La cifratura del chip: CCMP lo fa il kernel.
- I limiti di potenza dei singoli paesi, i canali radar (DFS), il
  risparmio energetico, il Bluetooth dei chip combinati.
- L'MT7610: la sua radio è un'altra, e l'unica fonte pubblica (`mt76x0`)
  è solo GPL-2.0, che non si può riusare qui.

## File

- `src/lib.rs`: registri, tabelle, EEPROM, potenze, comandi, descrittori
  dei pacchetti, scelta della velocità, guadagno. Nessun accesso
  all'hardware, provato sull'host:
  `cd system && cargo test --target x86_64-unknown-linux-gnu -p mt76x2u --lib`
- `src/pci.rs`: i registri in memoria e gli anelli DMA delle schede.
- `src/hw.rs`: registri sui due bus, firmware, MAC, canali, calibrazioni.
- `src/radio.rs`: la radio registrata nel kernel e il thread di ricezione.

## Fonti e licenza

Registri e sequenze vengono dal driver `mt76` di Linux (`mt76x2`,
`mt76x02`), Copyright (C) 2016 Felix Fietkau, Copyright (C) 2018 Lorenzo
Bianconi, licenza BSD-3-Clause-Clear, la stessa di questo driver. Il
codice è scritto da capo.
