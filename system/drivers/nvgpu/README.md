# nvgpu

Driver per le schede video NVIDIA, da Kepler (GeForce GTX 600) a Blackwell
(GeForce RTX 50).

## Cosa fa

1. Legge i registri PMC_BOOT_0 e PMC_BOOT_42 e ne ricava famiglia, nome in
   codice (per esempio AD104) e revisione, con la tabella di nouveau.
2. Tiene lo schermo che il firmware ha acceso, col nome vero della scheda
   (per esempio «NVIDIA GeForce RTX 40 (AD104)»).
3. Controlla che la GPU sia sveglia: motori fuori dal reset (PMC_ENABLE) e
   orologio PTIMER che avanza.
4. Scrive il riepilogo.

Ogni passo scrive `nvgpu stage N` nel registro di sistema.

NVIDIA ha centinaia di id PCI: il manifest usa la regola
`pci-vendor 10de 03`, che prende ogni scheda video NVIDIA (e non l'audio
HDMI della stessa scheda).

## Cosa manca

- Il firmware GSP (Turing e successive), che serve per far eseguire comandi
  alla GPU, e il caricamento del firmware per Kepler, Maxwell e Pascal.
- Il cambio di risoluzione e l'accelerazione (Mesa nvk).

Non è ancora stato provato su hardware.
