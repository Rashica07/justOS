# vmd

Intel Volume Management Device (VMD): su molti portatili Intel (dall'11ª
generazione) il firmware mette l'SSD NVMe dietro questa funzione PCI, e senza
un driver justOS non vede nessun disco.

**Non provato su hardware vero.** QEMU non ha un dispositivo VMD: l'unica
prova sono i test sul computer di compilazione, contro uno spazio di
configurazione finto con porte radice, switch e SSD
(`cargo test --target x86_64-unknown-linux-gnu -p vmd --lib`).

## Cosa fa

- Mappa CFGBAR (lo spazio di configurazione del dominio, ECAM) e usa MEMBAR1 e
  MEMBAR2 per gli indirizzi dei dispositivi.
- Legge il primo numero di bus (`VMCAP`/`VMCONFIG`) e, per i sistemi virtuali,
  gli indirizzi ombra (`VMLOCK` e MEMBAR2, o la capability "SHDW").
- Numera i bus, assegna i BAR di memoria, apre le finestre dei bridge. Non
  usa la configurazione lasciata dal firmware: la rifà, sempre allo stesso
  modo (anche al risveglio dalla sospensione).
- Consegna il dominio al kernel (`pci_domain_add`) e aggiunge i dispositivi:
  il driver `nvme` li prende come qualunque altro.
- Interruzioni: dove l'hardware lo permette (`28c0`, fuori dalle macchine
  virtuali) i messaggi vanno diretti al processore; negli altri casi arrivano
  al VMD (una sola voce della sua tabella MSI-X) e il kernel chiama i gestori
  di tutti i dispositivi del dominio. Il driver `nvme` di oggi non usa le
  interruzioni.

## Modelli

`8086:201d`, `28c0`, `467f`, `4c3d`, `7d0b`, `9a0b`, `a77f`, `ad0b` (la
tabella di Linux 6.12).

## Cosa manca

- Le impostazioni di risparmio energetico che Linux applica sui portatili
  (ASPM sulle porte radice, LTR degli SSD): il consumo può restare alto.
- Il reset del bus secondario prima dell'enumerazione, che Linux fa.
- Finestre prefetchable e BAR oltre i 4 GiB: serve una finestra del VMD sotto
  i 4 GiB (di norma MEMBAR1), altrimenti il driver rinuncia.
- Dischi SATA dietro il VMD (la rimappatura AHCI di Intel RST) non sono
  dispositivi PCI del dominio e non vengono cercati.
- Nessun collegamento a caldo dietro il VMD.
- Il driver non si può scaricare.

Se il disco non compare: nel firmware si può di solito disattivare VMD (o
"Intel RST"); un Windows già installato va preparato prima.

## Fonti

- Linux v6.12, `drivers/pci/controller/vmd.c` (GPL-2.0): solo come riferimento
  del protocollo (registri e sequenze); il codice è scritto da zero.
- Header, BAR e finestre dei bridge seguono la disposizione standard PCI, scritta
  a memoria e non ricontrollata sulle specifiche.
