# thunderbolt

Fa i tunnel di Thunderbolt 3, 4 e USB4 dove il firmware li lascia fare al
sistema: senza tunnel, un monitor o un dock attaccato a quelle prese non si vede.

**Mai provato su un computer vero**: solo contro router finti nei test
(`cargo test --target x86_64-unknown-linux-gnu -p thunderbolt --lib`), che
rispondono come dicono la specifica USB4 e il driver di Linux.

## Cosa fa

- Prende in carico ogni router (host, dock, dock in catena, fino a sei) quando
  arriva e lo lascia quando se ne va; unisce le due corsie del cavo in una.
- **DisplayPort**: collega un ingresso libero della scheda grafica al monitor,
  calcola la banda e riserva i buffer; se la banda non basta il monitor resta
  spento e il registro lo dice. Il monitor lo accende poi il driver grafico:
  oggi solo `intelgpu`.
- **USB 3**: il tunnel verso l'hub del dock; i dispositivi li vede `xhci`.
- Sospensione: ferma tutto; al risveglio azzera il controller e rifà da capo.

## Su quali computer

| Controller | Chi fa i tunnel |
| --- | --- |
| Intel Lunar Lake, Panther Lake, Wildcat Lake, Barlow Ridge | questo driver |
| Intel da Tiger Lake a Meteor e Arrow Lake, Maple Ridge | il firmware se dice di farlo, altrimenti questo driver |
| Intel Ice Lake | sempre il firmware |
| gli altri controller USB4 (classe PCI `0c0340`, AMD compresa) | questo driver |

Dove li fa il firmware il driver scrive `left to it` nel registro e non tocca
niente. Su AMD i tunnel vengono fatti, ma `amdgpu` non accende ancora i monitor
che ci passano dentro: per ora serve solo a USB 3.

## Cosa non fa

- Tunnel **PCI Express**: dischi e schede grafiche esterne non si vedono. Il
  kernel non aggiunge dispositivi PCI a sistema acceso, e un dispositivo esterno
  leggerebbe la memoria del computer: prima serve una conferma dell'utente.
- Rete fra due computer, aggiornamento del firmware, retimer, risparmio energia
  delle corsie (CLx), corsie asimmetriche di USB4 2.0, banda DisplayPort
  ricontrattata a monitor acceso.
- Interruzioni: un thread guarda la coda ogni 20 ms.
- Un tunnel che non riesce non viene ritentato finché non cambia qualcosa.

## File

- `src/packet.rs`: i pacchetti di controllo e il loro CRC.
- `src/router.rs`: router, adattatori, capacità.
- `src/tunnel.rs`: percorsi, buffer, banda.
- `src/cm.rs`: chi c'è, chi arriva, chi parte.
- `src/main.rs`: il controller PCI, i ring, la sospensione.

Riferimento per il protocollo, senza copiarne il codice: la specifica USB4 e
`drivers/thunderbolt` di Linux (GPL-2.0).
