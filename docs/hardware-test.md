# Prove sull'hardware vero: Bluetooth, webcam, touchpad, grafica

Salvo i risultati riportati qui sotto, i driver di questa pagina sono provati
solo su dispositivi emulati o simulati (vedi le tabelle di [driver.md](driver.md)): finché qualcuno non
completa questi passi su un PC vero, nessuno di loro si può dire
funzionante sull'hardware. Per il Wi-Fi c'è
[wifi-hardware-test.md](wifi-hardware-test.md).

Avvia justOS da una chiavetta, apri il Terminale e prendi nota di:

```text
sysinfo
dev
drv
log 200
```

Riporta in un issue modello del computer, id del dispositivo (`dev <id>`),
versione di justOS, le righe del registro del driver e il primo passo che
non riesce. Un passo non provato va detto «non provato». Oscura indirizzi
MAC e nomi dei dispositivi di altri.

## Risultati: Dell Inspiron 1750 (dicembre 2026)

Core 2 Duo T6600, 4 GB di RAM, BIOS, justOS 0.19.0 e poi un'immagine di prova
del 27 dicembre (`0573ec39`). Visto nelle foto dello
schermo o riferito da chi l'ha provato:

| Parte | Esito |
|---|---|
| Avvio da chiavetta via BIOS, installazione e avvio da disco SATA (`ahci`, ST9320325AS) | funziona |
| Tastiera (`ps2kbd`) | funziona |
| Touchpad (`ps2mouse`) | funziona; durante l'installazione non andava, causa non accertata |
| Due processori, temperatura, stato della batteria | rilevati |
| Schermo (GM45, `8086:2a42`) | funziona, con l'immagine del firmware (1024x768 nella 0.19.0); `intelgpu` non pilota questa generazione |
| Sospensione | dalla 0.21.0: si addormenta (S3) e si sveglia con il tasto di accensione, **confermato**; il Wi-Fi dopo il risveglio è **da provare** (vedi sotto) |
| Wi-Fi (Intel, `0c:00.0`) | funziona con il driver `iwn` (WiFi Link 5100, `8086:4232`), assente nella 0.19.0. Velocità, durata del collegamento e tipo di rete non annotati |
| Firefox (`deb get firefox-esr`) | funziona |
| Audio (`hda`), webcam (`uvc`) | funzionano; microfono e cuffie non annotati |
| Rete via cavo (`msk`), lettore di schede (`usbstorage`), rete dal telefono (`usbnet`) | driver avviato, uso non provato |

Una chiavetta da 8 GB non compariva nel menu di avvio del BIOS, nemmeno con
FreeDOS; una da 4 GB sì.

La seconda funzione della scheda grafica (`8086:2a43`) risultava un secondo
schermo: corretto in `fbgeneric` 1.0.1, da riprovare su questo PC.

### Risoluzione, Wi-Fi e sveglia sul GM45: da provare

Provati solo su modelli dei registri, mai su un PC. Ogni punto dice cosa
riportare se non va (sempre con `log 200`).

1. **Schermo.** Il BIOS dà 1024x768 e la scheda lo stira sul pannello.
   `intelgpu` 0.13.1 legge i tempi del pannello e offre la sua misura vera.
   `log 200` ha la riga `intelgpu: the panel is …`; `display` elenca le
   risoluzioni. `display try 1600x900` (la misura della riga sopra) la mostra
   per 15 secondi e torna indietro da solo. **Confermato sul Dell il 28
   dicembre 2026**, anche scelta da sola all'avvio dalla chiavetta. Sul disco
   appena installato no: l'installatore copiava il registro della chiavetta e
   il primo avvio credeva di seguire una sessione interrotta. Corretto, da
   provare: ora non è scelta da sola solo se la volta prima non è seguito
   mezzo minuto d'uso (schermo rimasto nero, computer spento a forza).
   `intelgpu` 0.13.2 fa aspettare le copie finché il pannello non ha finito di
   leggere quelle righe. Da provare: passare in fretta sulla barra, le icone
   non devono più apparire tagliate, e `log` deve dire «new pictures wait».
2. **Wi-Fi.** Con `iwn` fino alla 0.2.2 il firmware si fermava (`the firmware
   stopped`, `NMI_INTERRUPT_WDG`) circa 200 ms dopo l'avvio o, dalla 0.2.1,
   dopo l'associazione: il router accettava il Dell (`associated`), poi la
   scheda si spegneva e anche i riavvii fallivano. In tutti i casi 200 ms prima
   era partito il comando che azzera i guadagni del rumore: la 0.2.3 non lo
   manda più. **Confermato sul Dell il 28 dicembre 2026:** con la 0.2.3 si
   collega alla rete. Da vedere: se regge per ore, dopo la sospensione e dopo
   un riavvio. Se si ferma, `log 50` dice anche gli ultimi comandi
   (`last commands`). Con l'interruttore Wi-Fi spento l'elenco delle reti ora
   lo dice, invece di restare vuoto: da provare anche questo.
3. **Sveglia.** `suspend ram 20` deve ripartire da solo: la sveglia
   dell'orologio ora scrive anche giorno e mese.
4. **Chiavetta Spaceloop da 16 GB.** Con `usbstorage` 1.0.0 e 1.0.1 è un disco
   (nome e capacità giusti) ma le letture (`command 0x28`) scadono e nessun
   volume compare. La 1.0.2 fa ripartire dalla porta, come staccandola e
   riattaccandola, una chiavetta che smette di rispondere prima della prima
   lettura (`starting it over`), fino a tre volte e con più prudenza: prima
   senza chiedere la protezione da scrittura, poi a richieste di 4 KiB.
   Provata in QEMU con blocchi finti, **non** sulla chiavetta. Se non basta,
   servono tutte le righe del registro da quando la si inserisce.
   Con la 0.22.0 le chiavette **ancora non compaiono** (31 dicembre 2026,
   senza registro). `ehci` 1.1.2 corregge un difetto trovato leggendo le
   specifiche: dopo una risposta più corta del previsto (quella sulla
   protezione da scrittura lo è quasi sempre) la richiesta seguente poteva non
   partire mai. `usbstorage` 1.0.3 fa come Linux: aspetta un secondo dopo
   l'inserimento, legge i primi blocchi prima di ogni domanda facoltativa e
   dà 20 secondi a ogni comando. Se nulla si apre, un avviso dice perché.
   Con la 0.23.0 (31 dicembre 2026) la chiavetta **si legge sul Dell**: il
   disco e la partizione FAT32 compaiono, ma il volume non si apre. Causa
   non nota, manca il registro. La 0.24.0 accetta i volumi FAT32 un po' fuori
   dalle regole (più lunghi della partizione: in sola lettura), rilegge a
   pezzi di 4 KiB ciò che non arriva e scrive nel registro perché un volume
   non si apre. In QEMU funziona; **sul Dell è da provare**, e se non va
   serve la foto di `log 50`.
5. **Tethering USB** (telefono Samsung): `usbnet` ottiene l'indirizzo e l'ora,
   poi il DNS spesso non risponde. Causa non ancora trovata.
6. **Driver mancanti con due chiavette inserite.** Un avvio dal disco interno
   ha dato `skipping boot:/system/usbnet.jdp: not a driver package` (e tutti
   quelli dopo, in ordine alfabetico): la coda del pacchetto di avvio non era
   in memoria. Causa **supposta**: il caricatore copiava con gli interrupt
   accesi e il BIOS cambiava i registri a metà. Ora copia con gli interrupt
   spenti. Nello stesso avvio mancava `ps2-mouse`: una porta PS/2 che sembra
   assente viene ora chiesta fino a tre volte. Lo stesso sistema, riavviato
   senza chiavette, ha di nuovo touchpad, webcam e lettore di schede: la copia
   sul disco è sana. Da provare: avvio con due
   chiavette, `log 200` senza righe `skipping`, touchpad e webcam presenti.

### Sospensione sul GM45

**Confermato sul Dell il 28 dicembre 2026:** `suspend ram` sospende (S3) e il
tasto di accensione risveglia con lo schermo giusto; `suspend idle` torna con
un tasto. In entrambi la sveglia a tempo non è scattata. Audio, touchpad e
coperchio dopo il risveglio: non ancora riferiti.

`intelgpu` 0.13.0 spegne lo schermo prima della sospensione e al risveglio
riscrive il modo del firmware; `iwn` 0.2.0 ferma e riavvia la scheda. Prova
con justOS installato sul
disco e senza chiavetta: la sospensione scollega i dispositivi USB, quindi
anche una chiavetta da cui il sistema è avviato. Salva il lavoro, poi, in
quest'ordine:

1. `suspend check`: deve dire che il computer può sospendersi. Se dice quale
   dispositivo lo impedisce, fermati e riporta la riga.
2. `suspend idle 10`: lo schermo si spegne e dopo 10 secondi torna. La
   corrente resta, quindi prova solo spegnimento e riaccensione dello schermo.
3. `suspend ram 20`: il computer si spegne (spia lampeggiante) e dopo 20
   secondi riparte. È la sospensione vera.
4. Poi: lo schermo è giusto e luminoso? Tastiera, touchpad, audio, Wi-Fi
   (si ricollega da solo entro un minuto)? Infine chiudi e riapri il coperchio.

Se lo schermo resta nero aspetta 30 secondi, tieni premuto il tasto di
accensione finché si spegne, riaccendi e riporta `log previous 200`: le righe
`intelgpu:` dicono che cosa non è ripartito.

## Risultati: ASUS X53S (dicembre 2026)

Riferito da chi l'ha provato, senza registro: tutto funziona tranne la rete
via cavo. Non si sa ancora quale scheda di rete, Wi-Fi e video abbia. `rtl8169`
1.2.1 riaccende il PLL degli RTL8168D/E, che Windows può lasciare spento: è una
causa possibile, da confermare su questo PC.

## Bluetooth (`btusb`)

1. `log 200` mostra `btusb:` con il chip giusto e il firmware: su Intel
   `loading intel/ibt-….sfi`, poi `firmware running`; su Realtek
   `firmware running, version …`. Su Intel nota se compare `resetting the
   chip` (il primo caricamento è fallito) e se dopo riparte.
2. Spegni del tutto e riaccendi (non solo riavvia): il firmware si deve
   caricare di nuovo. Poi riavvia senza spegnere: deve dire che gira già, o
   caricarlo.
3. `bt scan` trova una tastiera, un mouse o un telefono vicini.
4. `bt pair <indirizzo>`: associa una tastiera (con il codice), un mouse
   LE, delle cuffie. Si ricollegano dopo un riavvio?
5. Cuffie: musica per 5 minuti senza buchi, volume e pausa dai tasti, il
   microfono in una registrazione.
6. Sospendi e risveglia il computer: i dispositivi tornano?

Chip da provare per primi: Intel AX200 (`8087:0029`), AX201 (`8087:0026`),
AX210 (`8087:0032`), Realtek RTL8852BE (`13d3:3571`).

## Webcam (`uvc`, `/dev/video0`)

1. `camera` elenca la webcam con formati e tipo di endpoint.
2. `camera grab 1` stampa misura e colori; l'app Fotocamera mostra
   un'immagine fluida, con i colori giusti, e la luce della webcam si spegne
   dopo la chiusura.
3. Un programma Linux: `ffmpeg -f v4l2 -i /dev/video0 -frames:v 30
   prova.mkv`, poi una videochiamata di prova in un browser. Il programma
   deve chiedere il permesso «Fotocamera».
4. Una webcam USB esterna: staccala mentre un programma la usa. Il
   programma deve ricevere un errore, il sistema restare vivo.
5. Sulle porte USB 2 e USB 3, e dietro un hub.

## Adattatori USB-Ethernet Realtek e ASIX (`usblan`)

1. `log 200` mostra il chip giusto e il MAC stampato sull'adattatore
   (`net0: RTL8153, MAC …`), poi `net0: link 1000 Mbit/s, full duplex`.
2. Indirizzo da DHCP, `ping`, una pagina web; poi un file da almeno 1 GB
   in entrambe le direzioni, controllando l'impronta (`sha256sum`).
3. Stacca e riattacca il cavo di rete: `net0: no link`, poi di nuovo il
   collegamento e l'indirizzo. Avvia anche con il cavo staccato.
4. Su uno switch da 100 Mbit, e a 2,5 Gbit per l'RTL8156.
5. Stacca l'adattatore durante un trasferimento, riattaccalo: il sistema
   resta vivo e la rete torna. Sospendi e risveglia.

## Schede di rete cablate (`alc`, `msk`, `bge`, `aq`)

1. `log 200` mostra il chip giusto e il MAC stampato sulla scheda o
   sull'etichetta del computer, poi la velocità del collegamento.
2. Indirizzo da DHCP, `ping` (meno di 20 ms sulla rete locale: di più vuol
   dire che le interruzioni non arrivano), poi un file da almeno 1 GB in
   entrambe le direzioni, controllando l'impronta (`sha256sum`).
3. Stacca e riattacca il cavo; avvia anche con il cavo staccato.
4. Su uno switch da 100 Mbit e su uno da 1 Gbit.
5. Sospendi e risveglia: la rete torna? Riavvia in Windows o Linux senza
   spegnere: la scheda funziona anche lì?
6. Broadcom dei server (BCM5717–5720, 5761, 5762): con la gestione remota
   (iDRAC, iLO condivisi con la porta) accesa, resta raggiungibile mentre
   justOS gira e dopo un riavvio?
7. Aquantia/Marvell AQtion (`aq`): il registro dà la versione del firmware
   (`aq: AQC …, firmware …`)? La velocità è quella dello switch anche a
   2,5, 5 e 10 Gbit? Un trasferimento lungo a piena velocità regge?

## Macchine virtuali Hyper-V (`hyperv`)

Mai provato su un Hyper-V vero, solo su un modello scritto da noi. Con Secure
Boot spento, una macchina di generazione 1 e una di generazione 2:

- [ ] `log 200` mostra la versione di VMBus e una riga per ogni dispositivo, senza `error`
- [ ] generazione 2: parte dal disco SCSI (VHDX) e dal DVD, `check sys` non trova problemi
- [ ] indirizzo da DHCP con il "Default Switch", `ping`, un file da 1 GB in entrambe le direzioni con la stessa impronta
- [ ] tastiera (anche frecce, tasti multimediali e AltGr) e mouse nella finestra di connessione base
- [ ] un disco e una scheda di rete aggiunti e tolti a macchina accesa
- [ ] con 1, 2 e 4 processori; dopo un salvataggio e un ripristino della macchina
- [ ] l'ora scorre giusta: `date` confrontata con l'host dopo dieci minuti

## Orologio dei PC senza PIT

Sui PC recenti il vecchio timer può essere spento: il kernel usa allora
quello del processore. Provato solo in QEMU (`pit=off,hpet=off`).

- [ ] `log 200` dice da dove viene la frequenza del timer
- [ ] `date` e `uptime` non si scostano da un orologio vero dopo dieci minuti, e neppure dopo una sospensione

## Thunderbolt e USB4 (`thunderbolt`)

Mai provato su un computer vero. Copia sempre le righe `thunderbolt:` di `log 200`
e segna computer, dock e cavo.

- [ ] all'avvio senza niente attaccato: nessun errore, e il registro dice se i
      tunnel li fa il firmware (`left to it`) o il sistema
- [ ] un dock attaccato prima dell'avvio, e uno attaccato dopo: il registro
      dice che il router è arrivato
- [ ] tastiera, mouse e chiavetta USB 3 nel dock funzionano
- [ ] un monitor sul dock si accende (Intel da Meteor Lake in poi); due monitor;
      staccarne uno lascia acceso l'altro
- [ ] staccare e riattaccare il dock dieci volte; un secondo dock in catena
- [ ] un dock Thunderbolt 3 e uno USB4
- [ ] sospendere e risvegliare col dock attaccato, e staccandolo nel mezzo
- [ ] su AMD (Ryzen 6000 con id `1681`, 7040, 8040, AI 9): USB 3 nel dock
      funziona; il registro di `amdgpu` dice `4 DisplayPort inputs of the USB4
      router`, poi `USB4: monitor plugged in`, e il monitor si accende. Segna
      ogni riga con `USB4` o `microcontroller`
- [ ] su AMD: un monitor sul dock insieme a uno su HDMI, e due sul dock;
      staccare e riattaccare; accendere il computer col dock già attaccato
- [ ] dischi e schede grafiche esterne Thunderbolt: non si vedono, e non
      disturbano il resto

## Touchpad e touchscreen I²C (`i2cdw`, `i2chid`)

1. `acpi` mostra le righe `i2c` del touchpad; `log 200` le righe `i2cdw:`
   e `i2chid: … touchpad of … mm`.
   Se il touchpad non va, servono queste due cose (e `dev`): dicono se
   il firmware lo descrive, su quale controller, e chi non ha risposto.
2. Puntatore: lento e veloce, senza scatti; nessun movimento quando si alza
   il dito.
3. Tocco = clic, due dita = destro, tre = centrale; doppio tocco; tocco e
   trascina; clic fisico, anche nell'angolo in basso a destra.
4. Due dita in verticale e in orizzontale: resta sull'asse; un tocco subito
   seguito da uno scorrimento non trascina nulla. `kbd` stampa i conteggi
   (`wheel`, `sideways`).
5. Il palmo appoggiato mentre si scrive non muove il puntatore.
6. Dopo sospensione e risveglio funziona ancora?

Il driver interroga il touchpad ogni 8 ms (33 a riposo) invece di usare la
sua interruzione: segnala ritardi e consumo di batteria.

## Grafica (`intelgpu`, `amdgpu`, `nvgpu`)

1. Lo schermo dell'avvio resta leggibile: copia le righe
   `intelgpu stage`, `amdgpu stage` o `nvgpu` del registro.
2. Intel da Broadwell (Gen8) a Raptor Lake, Atom compresi: c'è `/dev/dri/renderD129`? Un programma
   OpenGL o Vulkan lo usa, o cade sul rendering del processore?
3. AMD, solo RX 5000 (Navi 10, 12 e 14), RX 6000, RX 7000 (Navi 31, 32 e 33), RX Vega e Radeon VII,
   HD 7700, 7800 e 7900, R7 240 e 250, R9 270 e 280,
   R9 285, 380 e Fury, RX 400 e 500, HD 7790, R7 260 e 360, R9 290 e 390,
   la grafica di Kaveri, Kabini, Mullins, Carrizo e Stoney,
   la grafica dei Ryzen da 2000 a 5000 (uno di ogni serie), dei Ryzen 7040, 8040 e AI 9 e la grafica RDNA2 dentro i processori (Ryzen 6000, 7020,
   7000 e 9000 da tavolo, Steam Deck: almeno uno per tipo). NVIDIA: vedi in fondo.
   - [ ] il registro arriva a `amdgpu stage 11`; se no, qual è l'ultima riga?
   - [ ] `gpu` elenca `/dev/dri/renderD130`
   - [ ] `vulkaninfo --summary` dà il nome giusto della scheda (RADV)
   - [ ] un programma Vulkan e uno OpenGL disegnano le immagini giuste
   - [ ] dopo mezz'ora d'uso non c'è `the GPU did not finish its work`
4. Monitor su Intel, da Broadwell a Lunar Lake (mai provato su un computer
   vero). Prima con lo schermo dell'avvio soltanto, poi con un monitor in
   più su HDMI o DisplayPort:
   - [ ] il registro dice `DDI ...: HDMI monitor` o `DisplayPort monitor` con
         la misura giusta, e poi `lit`; se dice altro, copia la riga
   - [ ] `display` elenca due monitor, e con `display mirror off` ognuno
         mostra la sua parte
   - [ ] a `display 1920x1080` e `display 1280x720` l'immagine è ferma,
         intera e senza righe che tremano (se trema: è il buffer)
   - [ ] staccando il cavo il desktop torna su un monitor solo, riattaccandolo
         si riaccende
   - [ ] un monitor 4K arriva a 60 Hz; se il registro dice `core clock: from
         ... to ... MHz`, tutti i monitor si riaccendono subito dopo
   - [ ] un monitor 4K: a che frequenza va?
   - [ ] con un monitor che ha altoparlanti il registro dice `DDI ...: with
         sound` e poi `hda: sound through` col nome del monitor; scegliendo
         l'uscita `Monitor` nelle Impostazioni il suono esce da lì, per
         almeno dieci minuti senza salti; staccando il monitor torna alle casse
   - [ ] su un portatile Intel dal 2016 in poi le casse suonano; annota la
         classe del controller audio (`04:01` o `04:03`) e la riga `hda:
         codec` del registro. Nelle registrazioni deve
         sentirsi il microfono di una cuffia con filo
   - [ ] microfoni digitali (portatili Intel da Cannon Lake a Raptor Lake,
         2018-2023; mai provati): il registro dice `hda: N digital
         microphones, firmware sof-...` e poi `digital microphones ready`,
         e una registrazione ha la voce, senza salti per un minuto, a
         velocità giusta e con volume normale; inserendo una cuffia con
         microfono si passa a quello, togliendola si torna; dopo la
         sospensione registra ancora. Se dice `the processor does not
         start` o `not usable`, annota la riga intera: le casse devono
         suonare lo stesso
   - [ ] un computer senza immagine del firmware (monitor acceso dopo
         l'avvio) mostra il desktop
   - [ ] lo schermo del portatile non cambia mai luminosità, colori o misura
   - [ ] Broadwell (Core di quinta generazione): le stesse prove, sia HDMI sia
         DisplayPort, e su un fisso se il DisplayPort viene riconosciuto
   - [ ] fisso Broadwell con la VGA: il registro dice `VGA: monitor, ...` e
         poi `VGA on pipe ...: lit`; colori e bordi giusti, immagine ferma;
         staccando e riattaccando il cavo torna; insieme a un HDMI; con un
         cavo senza EDID mostra una risoluzione bassa ma leggibile
   - [ ] portatili Ice Lake, Tiger Lake, Alder/Raptor Lake-P: un monitor su
         USB-C (cavo o adattatore DisplayPort) si accende, con la spina nei
         due versi; il registro dice `DDI TC...`
   - [ ] Meteor Lake e Arrow Lake (Core Ultra serie 1 e 2, non i 200V): le
         stesse prove su HDMI e su USB-C nei due versi, poi due monitor
         insieme, uno 4K a 60 Hz. Se un monitor resta nero, copia tutte le
         righe `intelgpu` del registro
   - [ ] Lunar Lake (Core Ultra 200V): le stesse prove di Meteor Lake sui
         monitor; il registro dice anche `the render engine of Lunar Lake is
         not known: only the monitors`. Guarda se l'immagine ha righe o
         pezzi vecchi (memoria non aggiornata) e se compare `the Type-C block
         has no power`
   - [ ] Meteor Lake e Arrow Lake, motore di rendering: il registro dice
         `GTT entries at ... (in memory)`, `the GuC runs` e `the GPU works
         (GuC, ...)`; un programma OpenGL disegna giusto per dieci minuti;
         niente `reset`. Se la macchina si blocca all'avvio, segna l'ultima
         riga `intelgpu stage` che si legge
   - [ ] staccato il monitor, una chiavetta USB nella stessa presa funziona, e
         il monitor si riaccende quando torna
   - [ ] un dock o adattatore USB-C con HDMI e USB insieme: funzionano entrambi?
   - [ ] la presa HDMI di quei portatili
   - [ ] un hub o un dock DisplayPort (MST) con due monitor, o due monitor
         in fila: il registro dice `a hub with 2 monitors`, poi una riga per
         monitor (`DDI C.1: monitor, ...`) e una `lit` per ognuno; le
         immagini sono diverse e ferme, e ognuna è sul monitor giusto
   - [ ] sull'hub, staccare un monitor lascia acceso o riaccende l'altro;
         riattaccarlo lo riporta; staccare tutto l'hub e riattaccarlo pure
   - [ ] un hub con un monitor solo si comporta come un cavo
   - [ ] il suono di due monitor con altoparlanti dietro lo stesso hub
   - [ ] un dock o un monitor Thunderbolt o USB4 (da Ice Lake in poi): se il
         firmware fa il tunnel, il registro dice `a monitor through Thunderbolt
         or USB4` e poi `lit`, e il monitor si accende. Se li deve fare il
         sistema, vedi [Thunderbolt e USB4](#thunderbolt-e-usb4-thunderbolt)
   - [ ] due monitor dietro due prese Thunderbolt: staccarne uno lascia
         acceso l'altro
   - [ ] sulla stessa presa, prima il dock Thunderbolt e poi un monitor USB-C
         semplice, e al contrario: si accende ogni volta
5. Monitor su AMD: HD 7700–7900, R7 240, 250, 260 e 360, R9 270, 280, 285, 290, 380, 390 e Fury, processori Kaveri, Kabini, Mullins, Carrizo e Stoney, RX 400 e 500, RX Vega, RX 5000, 6000 e 7000, Ryzen da 2000 a 7000 con grafica
   integrata, e Van Gogh. Mai provato su un computer vero: il codice ha visto solo una scheda finta. Le stesse prove del punto 4, e in più:
   - [ ] il registro dice `amdgpu display: engine (...), video BIOS of ... KiB
         from ...`; se dice altro, copia la riga
   - [ ] il numero di monitor nella riga `amdgpu display: ... monitors` è giusto
   - [ ] con un monitor solo l'immagine dell'avvio non cambia e non lampeggia
         finché non si cambia misura
   - [ ] se una misura non riesce, torna l'immagine di prima

   Il suono (solo su un monitor acceso da justOS: prima cambia misura):
   - [ ] con un monitor che ha altoparlanti il registro dice `hda: sound
         through` col nome del monitor, e scegliendo l'uscita `Monitor` il
         suono esce da lì, alla velocità giusta, per almeno dieci minuti;
         sia HDMI sia DisplayPort

   Un hub o un dock DisplayPort (MST), o due monitor in fila: le prove
   sull'hub del punto 4, e in più:
   - [ ] un monitor HDMI acceso insieme ai due dell'hub (serve una scheda che
         ne regge tre)
   - [ ] prima di cambiare misura, l'immagine del firmware sull'hub resta o
         torna da sola entro pochi secondi dall'avvio

   Ryzen 6000, 7000 e AI 9 (HX 370, 365) con grafica integrata e RX 7000 usano
   anche il processore di sicurezza e un microcontrollore, già all'avvio:
   - [ ] il registro dice `PSP loaded the display microcontroller's firmware`;
         se no, copia tutte le righe `amdgpu`
   - [ ] l'immagine dell'avvio resta accesa dopo quella riga
   - [ ] un monitor su USB-C (adattatore o cavo DisplayPort) si accende, dritto
         e con la spina girata
6. Monitor su NVIDIA, da GTX 600 a RTX 30. Mai provato su un computer vero:
   il codice ha visto solo una scheda finta. Serve almeno una scheda per
   gruppo: Kepler (GTX 600/700), prima Maxwell (GTX 750), seconda Maxwell
   (GTX 900), Pascal (GTX 10), Turing (GTX 16, RTX 20), Ampere (RTX 30). Le
   stesse prove del punto 4, e in più:
   - [ ] il registro dice `nvgpu display: video BIOS of ... KiB`, e i MiB di
         memoria sono quelli della scheda (3584 su una GTX 970)
   - [ ] nessuna riga con `refused`, `does not finish` o `no clock setting`
   - [ ] l'immagine dell'avvio non cambia finché non si cambia misura; se una
         misura non riesce, torna l'immagine di prima
   - [ ] un monitor HDMI, uno DVI e uno DisplayPort, ognuno da solo e insieme
   - [ ] su un portatile il pannello si riaccende dopo il cambio di misura
   - [ ] il suono del monitor, come al punto 5; se `hda` non trova la scheda
         audio NVIDIA, dillo
   - [ ] un hub o un dock DisplayPort (MST), o due monitor in fila: le prove
         sull'hub del punto 4, anche col suono e con un monitor HDMI acceso
         insieme; su una Titan V l'hub vale come un monitor solo
   - [ ] RTX 40 e 50: resta lo schermo del firmware, senza errori
   - [ ] da GTX 600 a GTX 10 (Kepler, Maxwell e Pascal), accelerazione: il
         registro arriva a `nvgpu stage 7` e il numero di MiB è giusto; se si
         ferma a 5 o 6, i monitor restano accesi e serve quella riga
   - [ ] GTX 900 e 10: nessuna riga `signed program fails`, `is not protected` o
         `context processors do not start` (il microcodice firmato di NVIDIA)
   - [ ] GTX 10: nessuna riga `films stays closed` o `refuses` (il processore
         SEC2); servono sia una GTX 1060–1080 sia una GTX 1050 o GT 1030
   - [ ] lì, nel Terminale: `ls /dev/dri` mostra `renderD131`, e
         `glxinfo -B` nomina la scheda (NVE4, NVF0, NV106, NV117, NV124, NV134…) e non
         llvmpipe; `glxgears` disegna gli ingranaggi giusti, anche
         ridimensionando la finestra
   - [ ] lì, Vulkan: `NVK_I_WANT_A_BROKEN_VULKAN_DRIVER=1 vkcube` disegna il cubo
   - [ ] dopo mezz'ora di grafica nessuna riga `page fault`, `scheduler error`
         o `a job hangs`; chiudere un programma mentre disegna non ferma gli altri
7. Se lo schermo si blocca o diventa nero, riavvia con un'altra scheda o
   senza il driver e riporta l'ultima riga `stage` vista.

## Memoria UFS (`ufs`)

Mai provato su un chip vero, solo in QEMU. Su un portatile o tablet con
memoria UFS, avviando da chiavetta e **senza formattare** il disco:

- [ ] `drivers` mostra `ufs` attivo e `disks` elenca l'unità con la capienza giusta
- [ ] il registro (`log`) dice a che velocità va il collegamento: "high speed" è quella attesa, "low speed" vuol dire che il cambio non è riuscito
- [ ] un file letto dal disco è identico all'originale
- [ ] solo su un disco sacrificabile: `format`, scrittura di un file grande, `check`
- [ ] dopo la sospensione il disco risponde ancora

## Dischi SATA (`ahci`) e dischi con settori da 4096 byte

Installare cancella il disco: usane uno senza dati da tenere.

1. Con l'avvio rapido (Fast Boot) acceso nel firmware e justOS su chiavetta
   o NVMe, `log 200` mostra ogni disco SATA collegato? E dopo sospensione e
   risveglio?
2. Disco da 4096 byte (NVMe formattato 4Kn, SATA o SAS 4Kn, UFS): `log 200`
   dice `sectors of 4096 bytes`. Avvia la chiavetta in modalità UEFI,
   installa, toglila e riavvia: parte da solo?
3. `check sys` non trova problemi; un aggiornamento di sistema si installa,
   parte e dopo il riavvio risulta confermato (`sysupdate`).
4. Accanto a Windows su un disco così: Windows parte ancora?

## Luminosità e batteria (`acpi`)

Provati solo in QEMU con un firmware finto.

- [ ] su un portatile di prima di Windows 8 `log 200` mostra `screen backlight` e il cursore della luminosità cambia la luce vera dello schermo
- [ ] dopo la sospensione la luminosità è quella di prima
- [ ] i tasti della luminosità la cambiano di un livello
- [ ] su un portatile con Smart Battery (`Smart Battery SMBus host` nel registro) la percentuale è vicina a quella di un altro sistema
