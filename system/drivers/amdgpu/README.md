# amdgpu

Driver per le schede AMD Radeon RX 6000 (RDNA2): Navi 21 (RX 6800, 6800 XT,
6900 XT, 6950 XT), Navi 22 (RX 6700, 6700 XT, 6750 XT), Navi 23 (RX 6600,
6600 XT, 6650 XT) e Navi 24 (RX 6400, 6500 XT). Gli ID PCI vengono da
`amdgpu_drv.c` di Linux.

## Cosa fa

1. Riconosce la scheda e tiene lo schermo che il firmware (GOP/VBIOS) ha
   acceso, col nome vero della scheda.
2. Mappa i registri (BAR 5) e legge quanta memoria video c'è.
3. Legge la tabella di discovery (64 KiB sotto la cima della memoria video,
   tramite `MM_INDEX`/`MM_DATA`): versione e indirizzi di ogni blocco IP. Se
   non si legge usa gli indirizzi noti dei Navi 2x.
4. Carica i firmware da `sys:/system/firmware/amdgpu/`
   (`<chip>_{sos,smc,sdma,ce,pfp,me,mec,mec2,rlc}.bin`).
5. Fa vedere la memoria video ai due hub (GC e MM) tramite l'apertura di
   sistema, se il firmware non l'ha già fatto.
6. Se il sistema operativo sicuro del PSP non è già attivo, gli passa key
   database, tabella SPL, system driver e sOS tramite il bootloader.
7. Apre il ring del PSP, imposta la regione protetta (TMR, 4 MiB) e gli
   passa i firmware nell'ordine di Linux (SMC, SDMA0, CE, PFP, ME, MEC, parti
   dell'RLC, RLC_G), poi `AUTOLOAD_RLC`: l'RLC avvia il motore grafico.
8. Avvia il motore SDMA 0 con un ring in memoria video e gli fa scrivere
   `0xdeadbeef`: se il valore arriva la GPU esegue i comandi di justOS.
9. Scrive il riepilogo.

Ogni passo scrive `amdgpu stage N` nel registro di sistema (`log save` lo
copia su una chiavetta).

## Cosa manca

- Il ring GFX e i compute ring (MES/KIQ), gli interrupt (IH).
- L'interfaccia amdgpu nel kernel (`/dev/dri/renderD*`) per radv e radeonsi
  di Mesa.
- Il cambio di risoluzione (DCN): resta quella del firmware.
- Le altre generazioni AMD (Polaris, Vega, RDNA1, RDNA3): per ora solo lo
  schermo del firmware tramite `fbgeneric`.

## Le altre schede AMD

Tutte le altre schede video AMD (GCN più vecchie, Vega, RDNA1 / RX 5000,
RDNA3 / RX 7000, RDNA4 / RX 9000 e le grafiche integrate dei Ryzen) sono
prese dalla regola `pci-vendor 1002 03`: il driver legge la generazione
dalla tabella di discovery e tiene lo schermo del firmware col nome giusto,
ma non avvia ancora il firmware.

Non è ancora stato provato su hardware.

## Struttura

- `src/hw.rs` (libreria `amd_gpu`, testata sul computer di sviluppo): tabella
  dei chip, registri, parsing della discovery e dei firmware, comandi PSP,
  pacchetti SDMA.
- `src/main.rs`: il driver, con le fasi sopra.
