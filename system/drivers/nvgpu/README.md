# nvgpu

Driver per le schede video NVIDIA, da Kepler (GeForce GTX 600) a Blackwell
(GeForce RTX 50). Accende i monitor fino ad Ampere (RTX 30) e, con Kepler,
Maxwell e Pascal (da GTX 600 a GTX 10), avvia il motore grafico e lo offre a Mesa.

**Mai provato su una scheda vera.** I test girano su una scheda simulata
(`src/fake.rs`, `src/fake_gr.rs`), scritta anche lei dalle fonti di nouveau: se
una fonte è stata capita male, può sbagliare allo stesso modo del driver. La
scheda simulata non disegna: controlla registri, tabelle delle pagine, canali
e comandi, non le immagini.

## Cosa fa

1. Legge i registri PMC_BOOT_0 e PMC_BOOT_42 e ne ricava famiglia, nome in
   codice (per esempio AD104) e revisione, con la tabella di nouveau.
2. Tiene lo schermo che il firmware ha acceso, col nome vero della scheda.
3. Controlla che la GPU sia sveglia: motori fuori dal reset (PMC_ENABLE) e
   orologio PTIMER che avanza.
4. Da Kepler ad Ampere, trova i monitor e ne imposta la risoluzione.
5. Con le schede della tabella qui sotto, accende il motore grafico, carica il
   suo microcodice e prepara il contesto di partenza.
6. Lo prova da solo: un canale con un suo spazio di indirizzi fa scrivere al
   motore 3D un valore in memoria video e al motore di copia una pagina nella
   memoria del computer.
7. Solo se la prova riesce, offre il motore ai programmi. Se un passo
   fallisce, i monitor restano accesi e disegna il processore.

Ogni passo scrive `nvgpu stage N` nel registro di sistema; i monitor
scrivono `nvgpu display`.

| Generazione | Schede | Monitor | Accelerazione |
| --- | --- | --- | --- |
| Kepler, prima Maxwell (GM107, GM108) | GTX 600, GTX 700, GTX 750 | motore EVO (`evo.rs`) | scritta |
| seconda Maxwell (GM200, GM204, GM206) | GTX 900 | motore EVO | scritta, col microcodice firmato di NVIDIA (`acr.rs`) |
| Pascal | GTX 10 | motore EVO | scritta, col microcodice firmato di NVIDIA (`acr.rs`, `sec2.rs`) |
| Volta, Turing, Ampere | GTX 16, RTX 20, RTX 30 | motore NVDisplay (`nvd.rs`) | no |
| Ada, Blackwell | RTX 40, RTX 50 | solo lo schermo del firmware | no |

Conta il chip, non il nome commerciale: alcune schede GT 600, GT 700 e 800M
hanno ancora un chip Fermi, che il driver non accelera.

## I pezzi

| File | Cosa contiene |
| --- | --- |
| `chip.rs` | famiglie e nomi in codice |
| `regs.rs` | registri, memoria video, lettura del BIOS video |
| `vbios.rs`, `init.rs` | tabelle del BIOS video e interprete dei suoi script |
| `bus.rs`, `monitor.rs` | I2C, AUX, GPIO; lettura dell'EDID |
| `dp.rs`, `sor.rs`, `pll.rs` | link DisplayPort, uscite digitali e suono verso il monitor, clock dei pixel |
| `nvd.rs`, `evo.rs` | i due motori video |
| `card.rs` | quali monitor ci sono e come accenderli |
| `hub.rs` | più monitor su una presa DisplayPort |
| `heads.rs` | il collegamento col kernel per i monitor |
| `gr.rs`, `grctx.rs` | motore grafico e contesti |
| `acr.rs` | microcodice firmato di NVIDIA: lo fa controllare e caricare |
| `sec2.rs` | Pascal: gli ordini al processore di sicurezza (SEC2) |
| `grtab.rs`, `ucode.rs` | tabelle di registri e microcodice, da nouveau (MIT) |
| `mem.rs`, `vmm.rs` | memoria video e tabelle delle pagine |
| `fifo.rs`, `work.rs` | canali, lavori dei programmi, mappe |
| `engine.rs` | il collegamento col kernel per i programmi |

Le fonti sono i file di nouveau con licenza MIT.

NVIDIA ha centinaia di id PCI: il manifest usa la regola
`pci-vendor 10de 03`, che prende ogni scheda video NVIDIA (e non l'audio
HDMI della stessa scheda).

## Più monitor su una presa

Un hub, un dock o una fila di monitor DisplayPort (MST, `src/hub.rs`): si
accendono tutti, uno per testa (al massimo quattro in tutto), ognuno col suo
suono. I messaggi per l'hub sono quelli di `intelgpu` (`mst.rs`). Un hub con un
monitor solo resta un collegamento normale. Provato solo con un hub e una
scheda finti.

## Accelerazione

Il kernel (`linux/nouveau.rs`) mostra la scheda ai programmi come
`/dev/dri/renderD131`, con le due interfacce del driver nouveau di Linux:
quella vecchia, usata da nvc0 (OpenGL), e quella nuova, usata da NVK (Vulkan).
Mesa 25.2 considera NVK non pronto prima di Turing: per usarlo serve la
variabile `NVK_I_WANT_A_BROKEN_VULKAN_DRIVER=1`.

`gpu nvidia-prova` nella shell registra una GTX 680 finta (GK104) che dà
ogni lavoro per finito senza eseguirlo: Mesa vera la apre, compila gli shader,
invia il lavoro e ne aspetta la fine. Che i disegni escano giusti può dirlo
solo una scheda vera.

Il driver tiene per sé gli ultimi 4 GiB dello spazio di indirizzi di ogni
programma. I programmi hanno al massimo 126 canali. Se un lavoro si blocca, il
motore si ferma fino al riavvio e i lavori finiscono con un errore.

La scheda resta ai clock dell'avvio, molto più bassi di quelli di gioco: anche
quando funziona, va piano.

Fino alla GTX 750 il microcodice è quello di nouveau (`ucode.rs`). Le GTX 900 e 10
accettano solo quello firmato da NVIDIA, che sta in
`sys:/system/firmware/nvidia/` (origine e licenza in `WHENCE` lì accanto). Il
driver lo mette in memoria video e un altro programma firmato, sul processore
per l'energia (PMU), lo controlla, chiude quella memoria e carica i due
processori dei contesti. I test usano i file veri, ma la parte della scheda che
controlla le firme è finta: che NVIDIA li accetti lo dice solo una scheda vera.

Sulle GTX 10 (tranne il GP100 delle schede da calcolo, che fa come le GTX 900)
il controllo lo fa un altro processore, SEC2: ci resta acceso un programma
firmato che riceve l'ordine di caricare i due processori dei contesti
(`sec2.rs`). Se il BIOS ha chiuso la memoria riservata ai film, prima un
programma firmato del decoder video la vuota e la riapre.

Le tabelle delle pagine di Pascal sono nel formato vecchio, quello di Maxwell,
che la scheda accetta ancora: è il modo che nouveau usava da Linux 4.10 a 4.15
e che oggi si sceglie con `GP100MmuLayout=0`. La messa a punto della memoria
video che nouveau fa all'avvio con gli script del BIOS qui manca.

## Cosa manca

- Più monitor su una presa con le schede Volta (Titan V): i registri non sono
  in nessuna fonte pubblica. L'hub lì vale come un monitor solo.
- L'accelerazione da Volta (Titan V) in poi: Volta vuole altri firmware
  firmati, da Turing serve il firmware GSP di NVIDIA.
- Con l'accelerazione: cambio dei clock, risparmio di energia, compressione
  della memoria, pagine grandi, memoria sparsa, video.
- I monitor da Ada in poi, che passano dallo stesso firmware GSP.
- VGA, LVDS, audio sui monitor accesi dal firmware,
  luminosità dei pannelli, puntatore disegnato dalla scheda.
- HDMI oltre 297 MHz (4K a 60 Hz) prima della seconda Maxwell (GTX 900): la
  scheda non ci arriva.
