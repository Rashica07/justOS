justOS: un sistema operativo per PC x86-64 scritto da zero in Rust, su cui girano le app Android, i programmi Linux e molti di quelli Windows.

![La scrivania di justOS](https://raw.githubusercontent.com/justapps-it/justOS/main/docs/screenshots/scrivania.png)

## justOS 1.0 beta 1

Point apre molti più siti, e il Negozio ha un catalogo vero.

### Novità

- **Point (il browser)**: Google funziona, con i risultati e i siti collegati. Molti siti che restavano bianchi o rotti ora si vedono: pagine fatte di componenti (`shadow DOM`, `::part`), query dei contenitori, `clip-path`, pagine che usano vecchie librerie JavaScript. Cambiare una pagina già aperta è più veloce.
- **Motore di ricerca**: si sceglie in *Impostazioni*.
- **Negozio**: oltre alle app scelte ci sono circa duemila programmi, dal catalogo ufficiale di Debian, con descrizioni nella tua lingua, immagini e licenza. Le icone si scaricano quando servono, non sono più dentro justOS. C'è la nuova categoria *Istruzione*.
- **Pacchetti .deb**: se un pacchetto chiede una versione più nuova di un componente già installato, justOS lo aggiorna insieme invece di fermarsi.
- **Avvio dal BIOS**: justOS parte nella risoluzione dello schermo, se il BIOS la offre, invece che sempre in 1024×768.
- **Portatili con grafica Intel GM45**: niente più righe sullo schermo per un secondo all'avvio e quando si cambia risoluzione. Non ancora provato sul portatile.
- **Aggiornarsi da una chiavetta**: la barra dice quando la chiavetta porta una versione più nuova, e un clic apre la pagina con *Installa*.

### Da sapere

- **È una beta**: l'abbiamo usata per lo più in macchina virtuale; il PC vero su cui la proviamo di più è un Dell Inspiron 1750. Molti driver, soprattutto di schede video e Wi-Fi recenti, sono scritti ma non ancora provati sull'hardware. **Fai una copia dei tuoi file prima di installarla.**
- In Point mancano WebGL, WebAssembly e i video WebM: alcuni siti non funzionano ancora.
- Stare nel catalogo di Debian non vuol dire che un programma sia stato provato su justOS: alcuni non partiranno. Steam, che è a 32 bit, no.
- Alcune icone e immagini del catalogo sono in un formato (JPEG XL) che justOS non legge: al loro posto c'è una tessera con le iniziali.
- Se qualcosa non va, [scrivicelo](https://github.com/justapps-it/justOS/issues).

Dalla 0.24 in poi si aggiorna con *Installa* in *Info sistema*.

## La prima 1.0 beta

La prima beta della 1.0: le 40 lingue, l'avvio dalle chiavette che si bloccavano, e justOS che distingue una beta dalla versione definitiva.

## Novità della 0.27.0

- **Avvio da chiavetta**: dalla 0.21 justOS leggeva i file a pezzi fino a 256 KB, e certe chiavette economiche smettono di rispondere a richieste così grandi: l'avvio poteva fermarsi a metà ([#60](https://github.com/justapps-it/justOS/issues/60)). Ora legge 32 KB alla volta, come la 0.20.
- **USB 3**: il controller riceve la misura giusta dei trasferimenti divisi in più parti, e se un comando non finisce il registro dice in che stato è.

Provata in macchina virtuale, da chiavetta USB 2 e USB 3; non ancora sul PC della segnalazione. Se da chiavetta non parte, [scrivicelo](https://github.com/justapps-it/justOS/issues): all'avvio il tasto D mostra la console con gli errori.

Dalla 0.24 si aggiorna con *Installa* in *Info sistema*.

## Novità della 0.26.0

### Novità

- **40 lingue.** Italiano, inglese, tedesco, portoghese, spagnolo, francese, olandese, polacco, romeno, turco, indonesiano, vietnamita, greco, russo, ucraino, arabo, danese, norvegese, bulgaro, serbo, catalano, ceco, slovacco, svedese, finlandese, ungherese, croato, sloveno, lituano, lettone, persiano, estone, ebraico, hindi, bengalese, thai, cinese semplificato e tradizionale, giapponese e coreano.
- **Si cerca la lingua** scrivendo il suo nome (anche in inglese o italiano), nella configurazione iniziale e in *Impostazioni › Generale › Lingua*, che ora ha una pagina sua.
- La ricerca delle Impostazioni trova le voci anche nella lingua che usi.

### Da sapere

- **Le traduzioni sono fatte con l'AI e non sono state rilette da madrelingua.** Se qualcosa suona male, [scrivicelo](https://github.com/justapps-it/justOS/issues).
- In thai, hindi e bengalese l'interfaccia si legge bene, ma il testo scritto da te non compone le sillabe. Di cinese, giapponese e coreano ci sono solo i caratteri usati dall'interfaccia: nei nomi dei file gli altri appaiono come «?».
- Arabo, persiano ed ebraico si leggono da destra a sinistra, ma le finestre non sono specchiate.
- Provata in macchina virtuale, non su un PC vero.

Dalla 0.24 si aggiorna con *Installa* in *Info sistema*.

## Novità della 0.25.0

- **Taglia, copia e incolla dappertutto**: Ctrl+X, Ctrl+C e Ctrl+V valgono in File, anche fra cartelle e chiavette, e nei campi di testo di Impostazioni, Negozio, Musica, Note, Monitor e della configurazione iniziale. Le password si incollano ma non si copiano.
- **Chiavette**: quando se ne collega una, la barra lo dice per qualche secondo e un clic la apre. Si espelle da File, accanto al suo nome.
- **Ripristino**: in *Impostazioni › Generale* si rimettono le impostazioni come all'inizio, oppure si cancella tutto quello che è tuo (file, app installate, reti). Point, il Negozio e le altre app di justOS restano, e anche i programmi Linux già installati.
- **Aggiornarsi da una chiavetta**: una chiavetta con il file `justos-….slot` di una versione più nuova viene riconosciuta, e il pulsante *Installa* di *Info sistema* la usa.
- **CD, DVD e Blu-ray** si leggono in File.
- **Gestione disco** crea partizioni MBR, inizializza e formatta i dischi, controlla i volumi e fa il TRIM.
- **Energia**: lo schermo si spegne e il computer si sospende dopo il tempo scelto. All'inizio sono spenti.
- **Luminosità e batteria**: sui portatili fatti per Windows 7 o prima la luminosità è quella vera dello schermo, se il firmware la offre. Vengono lette anche le Smart Battery, e due batterie che contano in modo diverso danno la percentuale giusta.
- **Avvio**: l'animazione si sceglie fra Classico, Notte, Minimale o un proprio logo.
- **Scorrere senza rotella**: tenendo premuto il tasto centrale e trascinando.
- **GRUB**: `grub-cfg` nel Terminale scrive la voce di justOS per chi ha anche Linux (UEFI).

### Da sapere

**Queste novità sono state provate in QEMU, non ancora su un PC vero.** Luminosità e Smart Battery dipendono dal firmware di ogni portatile. L'aggiornamento da chiavetta parte solo quando lo chiedi tu e non funziona con l'avvio sicuro attivo.

Dalla 0.24 si aggiorna con *Installa* in *Info sistema*.

Grazie a chi ha contribuito con le proprie pull request.

## Novità della 0.24.0

- **justOS si aggiorna da solo, senza chiavetta**: quando esce una versione nuova, *Info sistema* la scarica da GitHub e la installa col pulsante *Installa*. Se non parte, al riavvio torna quella di prima.
- **Chiavette USB**: le chiavette FAT32 con dati non proprio regolari ora si aprono lo stesso, quelle che si leggono a fatica si leggono a pezzi più piccoli, e tutte compaiono di lato in File.
- **Negozio**: un'installazione si annulla premendo il cerchio che gira, e più app si scaricano insieme.
- **Rete**: gli indirizzi dei siti si ricordano, e un errore passeggero del router non ferma più una pagina. Quando una pagina non si apre, Point dice perché.
- **Widget**: il segno per ridimensionare sta sull'angolo e il nome nel saluto si legge bene.

### Da sapere

**Queste novità sono state provate in QEMU, non ancora su un PC vero.** L'aggiornamento da GitHub si fida della connessione sicura e delle somme SHA-256 pubblicate con la release, non di una firma: per questo parte solo quando lo chiedi tu. Il firmware dei dispositivi non viene aggiornato in questo modo.

Dalla 0.23 il pulsante non c'è ancora: si passa alla 0.24 dal Terminale, come spiegato in [docs/avvio-sicuro.md](https://github.com/justapps-it/justOS/blob/main/docs/avvio-sicuro.md), o dalla chiavetta.

## Novità della 0.23.0

- **Point ha un motore nuovo**, scritto per justOS, e l'aspetto delle altre app, con segnalibri, schede e pagine recenti in una barra di lato. I siti usano i propri caratteri, le animazioni, i disegni e i riquadri con altre pagine; si scrive testo formattato, si inviano file e ci sono `WebSocket`, `Worker` e `indexedDB`.
- **Video e audio nelle pagine**: MP4 con H.264 e AAC, anche a tutto schermo.
- **Riconoscimento del PC**: in *Impostazioni* si sceglie se i siti vedono justOS come Windows, Mac, Linux o Android.
- **Chiavette USB**: il driver aspetta la chiavetta e la legge in un altro modo; se non si può aprire, un avviso dice perché.
- **Dischi Linux**: i volumi ext2, ext3 ed ext4 compaiono in File, in sola lettura.
- **Processori**: justOS ne usa fino a 64, prima 16.

### Da sapere

**Queste novità sono state provate in QEMU, non ancora su un PC vero.** Sul Dell Inspiron 1750 le chiavette USB non comparivano con la 0.22.0: la correzione è da confermare lì. Se qualcosa va storto, `sysupdate rollback` nel Terminale rimette la versione precedente del sistema.

In Point mancano WebGL, WebAssembly, i video WebM e l'audio creato dalle pagine: i siti che li usano possono non funzionare. La parte alta di justos.dev, nodejs.org, pypi.org e ubuntu.com si vede quasi come in Chromium; altri siti possono vedersi male. Per quelli ci sono altri browser nel Negozio.

## Novità della 0.22.0

- **Point, un solo browser**: ora mostra le pagine come sono, con stili, immagini, moduli e JavaScript, e ferma la pubblicità prima che si carichi. Ha schede, segnalibri, cronologia, accesso ai siti con i cookie (finché resta aperto), download ed estensioni; la vista di lettura mostra solo il testo, con la ricerca nella pagina. Non riproduce video e molte grandi app web non funzionano: per quelle c'è Firefox, nel Negozio.
- **Applicazioni**: una cartella in File con tutte le app e le loro icone. Si aprono da lì; spostandone una nel Cestino, e poi svuotandolo, si disinstalla, volendo con i suoi dati. Quelle di justOS restano.
- **Torrent si installa dal Negozio**: non è più preinstallato, e la ricerca è nella sua app. Chi lo usava lo ritrova installandolo: i download messi in pausa o a metà riprendono da dove erano.
- **Negozio**: 100 app.

### Da sapere

Queste novità sono state provate in QEMU, non ancora su un PC vero. Point è stato provato con justos.dev, pypi.org e nodejs.org e con pagine di prova: altri siti possono vedersi male.

### Correzioni

- Eliminando più app dal Cestino, una ancora aperta non trattiene più le altre.
- Le app justScript rispondono a tasti e clic anche quando hanno un timer sempre in corso.

## Novità della 0.21.0

- **Widget**: si spostano trascinandoli sulla scrivania. In *Impostazioni › Widget* se ne creano di propri: un testo, l'ora, la data, un conto alla rovescia, un file di testo, memoria, batteria o disco, e cosa si apre con un clic. Funzionano anche i widget delle app Android, con il nuovo archivio di *App Android* dal Negozio: si aggiornano mentre l'app è aperta, uno per app, senza immagini né liste. Sono stati provati con un'app di prova.
- **Point, il browser di justOS**: è leggero, fatto per leggere, ed è quello che apre i link. Non esegue JavaScript: per i siti che lo chiedono c'è Firefox, nel Negozio.
- **Torrent**: un client di justOS, con ricerca su Internet Archive. Apre file `.torrent` e link magnet e riprende dopo un riavvio. Non accetta ancora connessioni in arrivo e non cifra il traffico.
- **Immagine più piccola**: Firefox e Wine non sono più preinstallati, e l'immagine passa da 5 a 3 GiB. Chi aggiorna tiene quello che ha già.
- **Negozio**: 99 app.
- **Terminale a schede**: più terminali nella stessa finestra.
- **File**: *Nuovo file*, e una ruota sopra i file trascinati per convertirli, modificarli o aprirli rilasciandoli.
- **Portoghese**: è la quarta lingua, dopo italiano, inglese e tedesco.
- **Più veloce**: i programmi Linux ridisegnano solo ciò che cambia, i file si leggono in anticipo, e la memoria usata dal sistema torna libera quando non serve più.

### Sui PC veri

Provato sul Dell Inspiron 1750 (Core 2 Duo, grafica GM45, Wi-Fi Intel 5100):

- **Wi-Fi** più stabile: si collega alle reti WPA2.
- **Schermo** alla sua risoluzione, 1600x900, già dall'avvio.
- **Sospensione**: il portatile si addormenta e si sveglia con il tasto di accensione. Il Wi-Fi dopo il risveglio è ancora da confermare.
- **Chiavette USB** che smettevano di rispondere: ora vengono riavviate.

Le novità di questa versione su widget, Point e Torrent sono state provate in QEMU, non ancora su un PC vero.

### Correzioni

- Le icone della barra non spariscono e non finiscono dietro le altre passandoci sopra in fretta (da confermare su un PC vero).
- `dpkg` lavora anche sui file senza permessi salvati.
- Rete Realtek RTL8168D/E e RTL810x: il circuito dell'orologio viene riacceso all'avvio (non confermato su una scheda vera).

## Novità della 0.20.0

- **Wi-Fi su un PC vero**: il primo driver Wi-Fi confermato su una scheda vera è quello nuovo per **Intel WiFi Link 5100**, su un Dell Inspiron 1750 del 2009. Sullo stesso portatile vanno installazione, tastiera, touchpad, schermo, audio, webcam e Firefox. È solo a 2,4 GHz, in 802.11b/g. Mancano la sospensione e l'accelerazione grafica.
- **JustOS Link dal browser**: Connect ora si chiama Link, e si usa anche senza installare niente, da un iPhone o da un altro computer sulla stessa rete. La finestra di Link mostra l'indirizzo da aprire; l'abbinamento è sempre con il codice a sei cifre. Ci sono trackpad, tastiera, schermo, file e appunti; batteria e notifiche restano all'app Android. La pagina viaggia in HTTP: usala solo su una rete di cui ti fidi.
- **Foto**: le foto si modificano e si spostano nel Cestino, e quelle scattate col telefono si vedono dritte. Catture, ritagli e disegni sono file PNG, le foto della Fotocamera JPEG.
- **Persiano e arabo** si leggono da destra a sinistra, con le lettere unite; c'è la tastiera persiana, e Alt+Maiusc passa alle lettere latine e torna indietro. Il testo mostra anche il cirillico, il greco e tutte le lettere latine accentate.
- **Dock**: le app si spostano trascinandole.
- **Ricerca**: un'impostazione trovata dal launchpad si apre alla sua pagina.
- **Accessibilità**: *Riduci movimento*, nelle Impostazioni.
- **Meno spazio**: aggiornamenti, copie di riserva e driver del sistema sono compressi.
- **Bluetooth**: voce a banda larga (mSBC) per le cuffie con microfono.
- **Audio**: il sistema si accorge di cuffie, linea e microfono collegati.

### Driver nuovi, da provare

**Tranne la Intel 5100, nessuno di questi è mai stato provato su una scheda vera da chi lo ha scritto.** Possono non funzionare: tieni a portata di mano una chiavetta con la versione precedente e raccontaci com'è andata in una [issue](https://github.com/justapps-it/justOS/issues).

- **Wi-Fi Intel**: WiFi Link 5300.
- **Wi-Fi Atheros e Qualcomm**: AR9285, AR9287, AR9485, AR9462 e AR9565 (solo 2,4 GHz), WCN7850.
- **Wi-Fi Realtek**: RTL8851BE, RTL8852BE-VT e RTL8922AE; chiavette RTL8811AU, RTL8821AU, RTL8812AU, RTL8814AU, RTL8188EU, RTL8188CUS e RTL8192CU.
- **Wi-Fi MediaTek**: MT7612, MT7632 e MT7662, chiavette e schede.
- **Dischi**: NVMe dietro Intel VMD.
- **Microfoni digitali** dei portatili Intel da Cannon Lake a Raptor Lake.

### Correzioni

- Tastiera e touchpad PS/2: le porte non vengono più spente dopo averle accese, e il mouse viene reimpostato all'avvio.
- Una scheda grafica Intel con due funzioni non risulta più come due schermi.
- Un disco NVMe o SATA che non risponde a un comando non blocca più il sistema: il comando scade e il disco riparte.
- Una nota eliminata non si perde più se nel Cestino ce n'è un'altra con lo stesso nome.
- Lo spazio che sveglia la schermata di blocco non finisce nella password.
- Quando un programma chiede di scrivere davvero sul disco e la scrittura fallisce, ora lo viene a sapere.
- L'installatore dice che cosa resta sul disco.

## Novità della 0.19.0

- **Fotocamera nelle app Android**: le app vedono le webcam USB sia con la vecchia API sia con `camera2`: anteprima, fotogrammi e foto JPEG, dopo aver chiesto il permesso. Serve il nuovo archivio di *App Android* dal Negozio. Provata in QEMU con una webcam emulata; mancano la registrazione video, la fotocamera come texture OpenGL e la torcia.
- **Immagini nelle app Android**: le JPEG che un'app apre dalla memoria ora si vedono.
- **Icone nuove** in tutto il sistema: cartelle, dischi, tipi di file e le app di justOS.
- **Interfaccia più veloce**: ombre, vetro e riquadri si disegnano in molto meno tempo, e le animazioni ridisegnano solo ciò che si muove. I testi grigi e i pannelli di vetro si leggono sopra qualsiasi sfondo.
- **Terminale**: si scorre indietro nell'output già passato.
- **Programmi Windows**: Direct2D disegna effetti, livelli, sfumature e metodi di fusione; ci sono DirectComposition e le animazioni di Windows. Paint.NET si apre con la tela e le sue finestre di strumenti. PowerToys si installa, ma non funziona ancora del tutto.
- **Programmi Linux**: i blocchi sui file bloccano davvero; `pidfd` e semafori con nome.
- **CD live**: contiene le chiavi dell'archivio di Debian, e dice quando un programma richiede di installare justOS.

### Driver nuovi, da provare

**Nessuno di questi è mai stato provato su una scheda vera da chi lo ha scritto**: sono verificati con modelli simulati, o soltanto compilati sulla base di documentazione e sorgenti pubblici. Su un PC vero possono non funzionare o lasciare lo schermo nero. Tieni a portata di mano una chiavetta con la versione precedente e raccontaci com'è andata in una [issue](https://github.com/justapps-it/justOS/issues).

- **Grafica AMD**: i monitor dalle Radeon HD 7700 alle RX 7000 e ai Ryzen AI 9, e il motore grafico per l'accelerazione dalle GCN 1 in poi.
- **Grafica Intel**: i monitor da Broadwell a Lunar Lake, USB-C compreso, e il motore grafico di Meteor Lake e Arrow Lake.
- **Grafica NVIDIA**: i monitor da Kepler ad Ampere e l'accelerazione delle GeForce GTX dalla serie 600 alla 10.
- **Monitor**: più schermi su una sola presa DisplayPort (MST), schermi dietro Thunderbolt e USB4, audio via HDMI e DisplayPort.
- **Wi-Fi**: 802.11n con aggregazione per le schede Intel, Realtek, MediaTek e Qualcomm; driver nuovi per Broadcom FullMAC e per QCA6390 e WCN6855.
- **Rete via cavo**: Atheros e Killer, Marvell Yukon 2, Broadcom NetXtreme e NetLink, Aquantia AQtion, adattatori USB Realtek e ASIX.
- **Hyper-V**: dischi, rete, tastiera e mouse.

### Correzioni

- L'orologio non guadagna più 13 secondi al giorno.
- I programmi compilati con musl possono usare tutte le richieste `ioctl` (prima la webcam non si apriva).
- I certificati HTTPS vengono controllati anche per l'uso a cui sono destinati.
- I dispositivi PCI che il firmware lascia addormentati vengono svegliati prima di cercarne il driver.
- Non c'è più il supporto ai pacchetti macOS (`.pkg`).

## Novità della 0.18.1

- **In inglese e tedesco**: tutto il sistema è in italiano, inglese e tedesco; la lingua si sceglie al primo avvio e in Impostazioni. C'è anche la tastiera tedesca.
- **JustShare dentro il sistema**: file, cartelle e testi ai computer con justOS e ai telefoni con l'app JustShare sulla stessa rete, come AirDrop. Chi riceve vede chi manda e un codice, e accetta o rifiuta. Se la connessione cade, si riparte da dove era arrivata.
- **Firefox dal live CD**: chi installa justOS da `justos.iso` scritta su una chiavetta trova già Firefox e i programmi Linux. Da un CD vero l'installazione va, ma senza Firefox. Wine è in `justos-img.zip`.
- **Pacchetti Debian**: i `.deb` hanno la loro icona e il loro installatore; `deb upgrade` li aggiorna, le dipendenze che non servono più se ne vanno e i pacchetti possono portare il proprio archivio. Google Chrome si apre dal suo `.deb`, con la sua sandbox.
- **Aggiornamenti da soli**: ogni sei ore justOS cerca le versioni nuove delle app, pacchetti Debian compresi; un'app aperta si aggiorna quando la chiudi.
- **Musica legge MP3 e FLAC**, oltre ai WAV, con titolo, artista e album presi dai file.
- **Widget delle app**: un'app può avere i propri widget sulla scrivania (`docs/widget.md`).
- **`compila`** nel Terminale compila ed esegue programmi in 25 linguaggi (C, C++, Python e altri), e **`fastfetch`** mostra le informazioni del sistema con il logo.
- **Giornale dopo un blocco**: se il sistema si ferma, al riavvio una notifica lo dice e `log crash` mostra cos'è successo; `log save` scrive il giornale sulle chiavette USB.
- **Console all'avvio**: Esc o D all'accensione salta la scrivania e lascia sullo schermo il giornale e la shell, per capire cosa non va.
- **Programmi Windows**: Wine disegna con Vulkan (DXVK e vkd3d) dove c'è una GPU che lo permette. Le finestre di Word sono sistemate ai bordi e si riducono sulla scrivania; chiudere la finestra di un programma lo ferma davvero.
- **Dischi**: si vedono anche le partizioni logiche dei dischi MBR, e una GPT rovinata si legge dalla sua copia di riserva. Dopo un taglio di corrente JustFS si ricostruisce da solo.
- **Rete**: se il primo server DNS tace risponde il secondo; l'indirizzo DHCP si rinnova; un cavo si vede come Ethernet nel centro di controllo.
- **Più monitor**, ognuno alla sua risoluzione, e scorrimento orizzontale con due dita.
- **Tastiere retroilluminate** dei portatili ThinkPad, ASUS e IdeaPad.
- **Wi-Fi delle università e delle aziende**: le reti WPA2/WPA3-Enterprise (802.1X), eduroam compresa. Si scrivono nome utente e password in Impostazioni › Wi-Fi (o `wifi connect <rete> <password> <utente>` nel terminale). Metodi EAP-PEAP con MSCHAPv2 ed EAP-TTLS con MSCHAPv2 o PAP, dentro un tunnel TLS 1.2; l'identità esterna è anonima (`anonymous@dominio`). Il certificato del server viene ricordato al primo accesso e un server diverso, dopo, viene rifiutato, come fanno Windows e Android. Le credenziali restano cifrate con la chiave della macchina.
- **Router vecchi**: le reti miste WPA/WPA2, con la chiave di gruppo TKIP, ora si collegano (prima: «non supportata»).

### Driver nuovi, da provare

Questi driver sono provati in QEMU o con dispositivi simulati, non ancora (o quasi) su hardware vero: se ne hai uno, raccontaci com'è andata in una [issue](https://github.com/justapps-it/justOS/issues).

- **Wi-Fi**: Intel dalla 7260 alla BE200, Realtek (RTL8821CE, 8822BE, 8822CE, 8723DE, 8852AE, 8852CE e le chiavette USB), MediaTek (MT7921, MT7922, MT7925) e Qualcomm Atheros (QCA6174, QCA9377); i primi passi per il Wi-Fi 6 di Qualcomm.
- **Grafica**: Intel integrata, AMD Radeon e NVIDIA.
- **Bluetooth**: i firmware di Intel, MediaTek e Qualcomm, i tasti e il microfono delle cuffie.
- **USB**: schede audio, adattatori di rete, webcam (anche per i programmi Linux, Windows e Android) e schermi touch.
- **Archiviazione**: lettori di schede Realtek, memorie UFS e dischi con settori da 4096 byte (solo con UEFI).
- **Macchine virtuali**: i dischi PVSCSI e la rete VMXNET3 di VMware, i dischi virtio SCSI e l'audio virtio.

### Correzioni

- Il testo dei riquadri nella prima configurazione non finisce più sotto il pallino della scelta.
- Il banner del Negozio scorre insieme alle schede.
- Le icone delle barre laterali non hanno più lo sfondo colorato.
- Molte correzioni di sicurezza e stabilità nel kernel, nella rete e nei driver.

## Novità della 0.18.0

- **App Android vere**: *App Android* dal Negozio fa girare gli `.apk` in una finestra di justOS. Provate: F-Droid (sfoglia e scarica il catalogo in HTTPS), NewPipe, KeePassDX, VLC, Thunderbird, Catima, Aegis, Markor, Binary Eye e le app Fossify (Orologio, Calendario, Galleria, Musica, File). **Organic Maps** scarica la mappa del mondo e la disegna con OpenGL ES; zoom, trascinamento e menu funzionano.
- **Android più completo**: le app vedono la rete (prima dicevano di essere offline), si fidano dei certificati HTTPS, seguono il fuso orario del sistema, mostrano le immagini WebP e PNG, chiedono i permessi in un popup. Sfumature, disegni ruotati e scalati, pulsanti con i colori di premuto e disattivato, testo centrato. I tocchi passano alle viste sotto i pannelli vuoti, come su Android.
- **Programmi Windows**: Chromium (pagine disegnate senza scheda grafica), Telegram Desktop e Zoom Workplace si installano e partono; appunti condivisi con justOS, il puntatore bloccato per i giochi, le finestre di aiuto invisibili di Windows non si vedono più. Steam si aggiorna da solo.
- **Microfono**: viene chiesto solo quando un programma registra davvero (VLC lo chiedeva appena partito).
- **Rete**: socket IPv6 anche per IPv4, attese di ricezione e invio sui socket (i download lunghi non si bloccano più), dati TCP fuori ordine gestiti anche quando i numeri di sequenza ricominciano da capo.
- **Terminale**: `ps` mostra la chiamata di sistema in cui aspetta ogni processo; `taskkill /im` chiude tutti i processi con quel nome.

### Correzioni

- Errori di pagina dovuti a voci vecchie della TLB, dopo che un programma ingrandiva la sua memoria.
- Un titolo lungo nella riga della finestra finisce prima dei menu (gli installer di Windows ci scrivevano sopra).
- Il Negozio segue i reindirizzamenti nei download (i file delle release di GitHub).

## Novità della 0.17.0

- **Microsoft Word, quello vero**: Word di Microsoft 365 parte con Wine, senza emulazioni, in una finestra di justOS. Si scrive nei documenti. Segue il tema del sistema (scuro o chiaro), anche nei colori di Windows con cui Word disegna la pagina, e riempie la finestra e si ridimensiona con lei; la riga del titolo resta quella di Word, con i pulsanti di justOS nella pillola, colorata come la riga del titolo. Le finestre di dialogo di Office si aprono nella loro finestra, senza le ombre nere e il doppio bordo. Wine disegna con Wayland, attraverso il compositore `justwl`, che gira fuori dal kernel. L'accesso con l'account Microsoft, che attiva la licenza, non è ancora provato.
- **Per chi arriva da Windows**: le scorciatoie di Windows funzionano come lì (Just+D mostra la scrivania, Just+L blocca, Just+V gli appunti, Just+. le emoji, Just+Maiusc+S la cattura, Alt+F4, Ctrl+Maiusc+Esc), la ricerca trova le app anche con i nomi di Windows, e al primo avvio una notifica porta alla guida *Da Windows a justOS*. Monitor attività ora si chiama Gestione attività.
- **Accessibilità**: una sezione nuova nelle Impostazioni con il contrasto elevato (finestre opache, testo e bordi più netti), la dimensione dell'interfaccia, la **lente d'ingrandimento** che segue il puntatore (2×, 3×, 4×, anche con Just++ e Just+-) e la **tastiera su schermo**, che galleggia sopra le finestre e scrive in quella davanti.
- **Emoji e appunti**: le emoji a colori (Noto Color Emoji) si vedono in tutto il sistema; Just+. apre un pannello con emoji e simboli, Just+V la cronologia delle ultime 25 cose copiate, da incollare con un clic.
- **Strumento di cattura**: Just+Maiusc+S ferma lo schermo; si ritaglia un'area, una finestra o tutto, anche con 3, 5 o 10 secondi di ritardo, e il ritaglio si apre per scriverci sopra.
- **App nuove**: **Paint** (pennelli, forme, secchiello, contagocce, annulla), **Registratore di suoni** (registra dal microfono in WAV), **Gestione disco** (dischi e partizioni disegnati in scala, espelli) e **Fotocamera** (con le webcam USB).
- **Schermata di blocco nuova**: a riposo c'è l'orologio grande e, nella barra, il prossimo evento del Calendario, la musica che suona e le notifiche arrivate. Basta premere un tasto per sbloccare: il PIN (di 4 o 6 cifre) o la password si scrivono con la tastiera, senza tastierino, sopra lo sfondo sfocato.
- **Prima configurazione con just UI**: a sinistra la colonna dei passaggi fa da barra di avanzamento (quelli fatti si possono riaprire), e c'è il logo di justOS.
- **Finestre divise**: le app con la barra laterale (File, Impostazioni, Negozio) la staccano in un pannello suo, con gli angoli che seguono quelli della finestra, così sembrano un pezzo solo.
- **Notifiche a pillola**: una notifica esce dalla barra come una pillola piccola sopra il dock, che resta visibile e usabile; con un clic la pillola si apre e prende il posto della barra.
- **Launchpad a cartelle**: senza niente di scritto il launchpad mostra le app divise in cartelle, come la Libreria app dell'iPhone ma con schede rettangolari: quattro icone grandi in fila (o tre e un gruppetto di quattro piccole), il nome sotto. Un clic sulla scheda la apre in un pannello con tutte le sue app. *Suggerite* tiene le ultime aperte.
- **Centro notifiche nella barra**: nel centro di controllo un gruppo di due pulsanti, *Controlli* e *Notifiche*, passa dai controlli alle notifiche ricevute, con il calendario del mese. Il numero accanto a *Notifiche* dice quante sono nuove. Un clic sull'ora o sulla data della scrivania blocca lo schermo.
- **La barra si sdoppia con la musica**: mentre suona un brano, accanto al dock compare una capsula con la copertina, l'equalizzatore e il tasto play/pausa.
- **Animazioni liquide**: la notifica e la capsula della musica escono dal dock come gocce che si separano, con un collo che si assottiglia finché si stacca; salgono e si allargano insieme, su una sola molla che va appena oltre e torna, e quello che tengono si mette a fuoco; rientrano senza rimbalzi. Un clic sulla mini notifica la fa rientrare nel dock mentre il dock, nello stesso momento, le cresce incontro e diventa la notifica intera. Per la musica il dock fa posto (rimpicciolendo un poco se serve, senza perdere icone) mentre esce la goccia; al rientro torna al centro mentre lei affonda. La barra cambia forma sulla stessa molla, e i suoi contenuti si sfocano e si mettono a fuoco mentre cambiano.
- **Widget sulla scrivania**: la scrivania tiene solo widget (le app sono nel launchpad). Nove widget (saluto, calendario, eventi, promemoria, note, musica con i comandi, sistema, batteria, spazio) in tre misure, su una griglia libera che lascia posto all'orologio, ai chip e al dock. Tasto destro → *Modifica i widget…*: si trascinano (scivolano alla cella libera più vicina), si ingrandiscono dall'angolo, si tolgono con il «−» e si aggiungono dalla galleria.
- **Cartelle del launchpad sulla scrivania**: una cartella si trascina fuori dal launchpad (o tasto destro → *Aggiungi alla scrivania*) e diventa un widget con le sue app, piccolo, medio o grande; un clic su un'app la apre, altrove la cartella si apre nel launchpad.
- **Ricerca in File**: Ctrl+F, la lente o basta scrivere. Trova per nome anche con le iniziali, un pezzo di parola o un errore di battitura, senza badare a maiuscole e accenti, e dentro i file di testo; nella cartella, nella Home o su tutti i dischi, con un filtro per tipo. I risultati arrivano mentre si scrive, con le lettere trovate illuminate, dove si trova ogni file e *Mostra nella cartella*.
- **Monitor attività nuovo**: a sinistra Processi, CPU, Memoria, Rete e Disco con i loro grafici. I processi sono divisi in app aperte, programmi e sistema, si ordinano per colonna e si cercano per nome; un'app si porta davanti o si chiude, un programma si termina dopo una conferma. Ogni processore ha il suo grafico, e ci sono la memoria divisa tra in uso, cache e libera, il traffico di rete e le letture e scritture dei dischi.
- **Editor di testo nuovo**: i file recenti a sinistra, annulla e ripeti, trova e sostituisci con le parole evidenziate, vai alla riga, testo più grande o più piccolo, carattere monospaziato e numeri di riga, e una barra di stato con riga, colonna e parole.
- **Note nuove**: fissate in cima e poi raggruppate per giorno, ricerca in tutto il testo con la riga trovata, elenchi che continuano da soli, eliminazione con conferma nel Cestino.
- **Calendario nuovo**: vista mese e settimana, un mese piccolo e gli eventi del giorno a lato, eventi con orario d'inizio e fine o per tutto il giorno, colorati, da modificare o togliere in una scheda.
- **Foto nuova**: album (Tutte, Preferite, Le mie immagini, Sfondi), griglia in tre taglie, foto aperta con la striscia delle vicine, i dettagli e le preferite. Ora legge anche PNG, JPEG e GIF, e una foto propria può diventare lo sfondo.
- **Musica nuova**: libreria con i preferiti, ricerca, Riproduci e Casuale, un lettore con casuale, ripeti, la barra del brano e il volume, e i comandi da tastiera.
- **Promemoria nuovi**: liste smart (Oggi, Programmati, Tutti, Contrassegnati, Completati), liste proprie colorate, un giorno di scadenza e un contrassegno per ogni promemoria, tutto anche da tastiera.
- **Orologio nuovo**: barra laterale con Ora del mondo, Sveglie, Cronometro e Timer; città da aggiungere e togliere, sveglie che si ripetono nei giorni scelti e si possono posticipare (suonano anche con l'Orologio ridotto a icona), giri del cronometro con il migliore e il peggiore, timer di qualsiasi durata con +1 e +5 minuti.
- **Calcolatrice nuova**: espressioni con la precedenza giusta e le parentesi, modo Scientifica (x², √, potenze, 1/x, π, e, fattoriale), cronologia dei calcoli e memoria nella barra laterale, copia e incolla.
- **Anteprima nuova**: le immagini della stessa cartella nella barra laterale, zoom e trascinamento, rotazione, dettagli, usa come sfondo.
- **Info sistema nuovo**: barra laterale con Panoramica, Memoria, Archiviazione, Dispositivi (con i dettagli e il filtro di quelli senza driver) e Aggiornamenti; «Copia le informazioni» per chiedere aiuto.
- **Terminale nuovo**: i comandi della shell nella barra laterale, da cercare e da inserire con un clic; selezione con il mouse, copia e incolla, «Pulisci» e «Copia tutto».
- **Negozio da tastiera**: frecce per scegliere un'app, Invio per la pagina e per installarla, Ctrl+1…0 per le categorie, basta scrivere per cercare; Ctrl+R controlla gli aggiornamenti.
- **Impostazioni da tastiera**: Tab passa da un controllo all'altro con un anello che lo mostra, Invio o Spazio lo premono, ←→ regolano il volume; Ctrl+↑↓ cambiano sezione.
- **Tema chiaro**: in Impostazioni → Aspetto si sceglie *Scuro*, *Chiaro* o *Automatico* (chiaro dalle 7 alle 19). Il chiaro vale per le finestre e i loro menu, anche dei programmi del Negozio e delle app justScript; la barra, il dock e la scrivania restano scuri.
- **Menu nelle finestre**: accanto al nome dell'app, nella riga del titolo, ci sono i menu dell'app (File, Modifica, Vista…) e *Finestra* (riduci, tutto schermo, chiudi), ognuno con le sue scorciatoie. Si aprono con un clic, si passa dall'uno all'altro scorrendo con il mouse, F10 apre il primo e le frecce li percorrono. Anche i programmi possono averli (la chiamata `WIN_MENU`, in justui `Window::set_menus`): Campo minato ha *Partita* e *Livello*, le app justScript *Vai* con le voci della barra laterale.
- **Scorciatoie con il tasto Just**: Just+W chiude la finestra, Just+Q l'app, Just+M la riduce, Just+F la mette a schermo intero, Just+frecce la affiancano o la ingrandiscono, Just+Spazio cerca, Just+E apre File, Just+, le Impostazioni. Tenendo premuto Just compare il pannello con tutte le scorciatoie dell'app in primo piano (anche con Just+K). Ctrl+Q non chiude più la finestra.
- **Sveglia nella barra dinamica**: quando suona una sveglia o finisce un timer la barra si apre con l'ora, il nome e due pulsanti, *Posticipa (9 min)* (o *Ancora* per il timer) e *Ferma*; P posticipa, Invio ferma. Le sveglie suonano anche con l'Orologio chiuso.
- **Provenienza nel Negozio**: un pallino nell'angolo dell'icona dice da dove viene l'app: blu per Windows, arancione per Linux, verde per Android. Le app justScript non lo hanno. Un filtro in cima (e il menu *Provenienza*) mostra solo le app di Windows, Linux, Android o justOS.
- **Icone vere nel Negozio**: LibreOffice, GIMP, Inkscape, Blender, Thunderbird e le altre app che vengono dai pacchetti Linux mostrano la loro icona invece delle iniziali.
- **Download nella barra dinamica**: quando un'app del Negozio comincia a scaricarsi la barra mostra per qualche secondo il nome e l'avanzamento, e quando è installata lo dice.
- **Chip**: una chiavetta USB collegata (aprila o espellila), la batteria quasi scarica, gli aggiornamenti pronti, il disco quasi pieno o un dispositivo Bluetooth connesso compaiono in alto a destra come pillole. Con un'app a tutto schermo il chip nuovo appare per qualche secondo al posto dell'orologio.
- **Just Chords preinstallata**: la prima delle Just Apps, scritta in justScript. Cerca gli accordi su Ultimate Guitar e Accordi e Spartiti, li traspone (tono e capo), li scrive in C D E o in Do Re Mi, e tiene una libreria di canzoni salvate o incollate a mano.
- **Rete per i programmi justScript**: `http.get` e `http.post` funzionano anche su justOS, in HTTP e HTTPS, se l'app ha il permesso della rete.
- **`os.run` e `os.env` nei programmi justScript**: `os.run` avvia i programmi di justOS e quelli di Debian (`ls`, `git`, `sh`…) e restituisce il codice d'uscita e quello che hanno scritto; `os.env` legge `HOME`, `USER`, `LANG`, `PATH` e le variabili date con `export` nel Terminale. Nel kernel: `SPAWN` con `SPAWN_CAPTURE` tiene l'output del programma (e dei programmi che avvia) per `PROC_OUTPUT`, e la chiamata `ENV` dà le variabili d'ambiente ai programmi di justOS.
- **Layout XML e risorse nelle app Android**: `dalvik` legge i layout in XML binario dell'`.apk` (`setContentView(R.layout.…)`, `<include>`, `<merge>`, `findViewById`, `LayoutInflater`, `android:onClick`) e la tabella `resources.arsc` (stringhe anche con argomenti, colori, dimensioni, numeri, array, `getIdentifier`). Provato con un'app impacchettata da `aapt` sull'host e in justOS (`make test-compat`).
- **Gruppi di processi nel Terminale per i programmi Linux**: `setpgid`, `getpgid`, `setsid`, `getsid` e `tcsetpgrp`/`tcgetpgrp` funzionano davvero; `kill(-pgid)` raggiunge tutto il gruppo, Ctrl+C e Ctrl+Z vanno al gruppo in primo piano e chi legge il terminale da dietro riceve `SIGTTIN` (o `EIO` se lo ignora). Corretto anche `kill` con un pid negativo, che prima non arrivava a nessuno.
- **Anteprima rapida in File**, come su macOS: Spazio su un file apre una scheda con la foto, le prime righe del testo o l'icona grande con tipo, dimensione e data; le frecce passano al file accanto, Invio lo apre, Spazio o Esc la chiudono.
- **Apri con e app predefinite**: nel tasto destro di File *Apri con* sceglie un'altra app per una volta; in Impostazioni → *App predefinite* si sceglie chi apre le immagini (Anteprima o Paint) e le pagine web (Firefox o l'Editor di testo).
- **Aggiornamenti nelle Impostazioni**: una sezione per cercare, scaricare e installare la versione nuova di justOS e riavviare, con le due copie del sistema e le app del Negozio da aggiornare.
- **Schermi touch**: il dito muove e clicca, il tocco lungo è il tasto destro, e toccare un campo di testo apre la tastiera su schermo. Funziona anche lo schermo touch di QEMU (driver `virtioinput`).
- **Webcam USB**: il driver `uvc` per le webcam (YUY2, NV12, MJPEG) con i trasferimenti isocroni di xHCI; la Fotocamera le usa e le accende solo mentre guarda. Non ancora provato su una webcam vera.
- **File in arrivo con Link nella barra**: mentre un file va al telefono o arriva, la barra mostra nome, telefono e avanzamento.
- **Pannelli galleggianti**: la tastiera su schermo e le emoji hanno solo il pulsante di chiusura.
- **Icone nuove**: Foto (sei petali colorati), File (una cartella), Musica (un equalizzatore), Calcolatrice (i simboli), Negozio e Link (Connect ora si chiama così).

### Correzioni

- Ctrl+Shift+L blocca lo schermo senza aprire subito il campo del PIN, e i tasti premuti nel primo istante non vengono scritti nella password.
- Il logo durante la configurazione è quello di justOS, non il marchio dell'azienda.
- Le notifiche non coprono più il dock: la barra resta raggiungibile anche mentre ne arriva una.
- Nella capsula della musica l'equalizzatore non si sovrappone più al tasto play/pausa.

## Novità della 0.16.0

- **Dischi di Windows**: le chiavette e i dischi in FAT12, FAT16, FAT32 ed exFAT si leggono e si scrivono (nomi lunghi, maiuscole e minuscole come su Windows); i dischi NTFS si leggono e si scrivono: i file compressi restano compressi, quelli sparsi restano sparsi, e si scrivono anche i file con molti nomi o in molti pezzi (liste di attributi); solo i file cifrati restano in sola lettura.
- **Touchpad dei portatili**: i touchpad I²C (HID over I2C, controller Intel e AMD) funzionano con i gesti di Windows: tocco per il clic, due dita per scorrere e per il tasto destro, tre dita, tocco e trascina, clickpad, palmi ignorati e accelerazione.
- **Avvio sicuro**: justOS parte con Secure Boot acceso, tramite shim firmato da Microsoft; la prima volta MokManager chiede di registrare la chiave di justOS (JUSTOS.CER). JustBoot, il kernel e i driver d'avvio sono firmati e verificati. Lo stato si vede in Informazioni sul sistema.
- **Wi-Fi Intel**: driver per le schede AX200, AX201, AX210 e AX211, con il firmware ufficiale di Intel; e il driver Realtek RTL8852BE ha ricezione e trasmissione. Non sono ancora stati provati su schede vere: se ne hai una, raccontaci com'è andata.
- **Cuffie e casse Bluetooth**: l'audio va verso le cuffie e le casse Bluetooth (A2DP).
- **just UI ovunque**: File, Negozio, Impostazioni e la shell hanno il nuovo aspetto di [just UI](https://github.com/justapps-it/justUi), con le icone nuove; i bottoni delle finestre stanno in una pillola, e anche i programmi GTK prendono il tema.
- **Programmi justScript**: i file `.as` di [justScript](https://github.com/justapps-it/justScript) partono con un doppio clic o dal Terminale, senza compilarli; con una vista aprono una finestra di just UI, con la barra laterale come le app del sistema.
- **Programmi Windows**: Wine verifica le firme dei pacchetti MSIX con la marca temporale e legge gli hive del registro di Windows; il servizio CER di AutoCAD parte (services.exe nella sessione 0).
- **Programmi Linux più compatibili**: i file aperti seguono il rename, anche della loro cartella; i thread e i processi nuovi ereditano lo stato della FPU. JustFS regge i file che crescono insieme.

## Novità della 0.15.0

- **Installazione accanto a Windows**: se il disco del PC ha spazio libero, l'installatore propone «Accanto a quello che c'è» (consigliato) oltre a «Su tutto il disco». justOS va in una partizione sua, Windows non si tocca, e il suo loader entra nel menu di avvio UEFI. Al primo riavvio parte justOS; poi si sceglie dal menu di avvio del PC (F12, F11 o Esc).
- **«Riavvia in Windows»** nel menu del logo, quando c'è Windows sullo stesso computer: riavvia direttamente in Windows, una volta.
- **Fuso orario e ora legale**: in Impostazioni → Data e ora si sceglie la città; l'ora si prende dalla rete.
- **Indirizzo IP statico**: in Impostazioni → Rete, oltre al DHCP, si scrivono a mano indirizzo, gateway e DNS.
- **Aggiornamenti con il popup**: a ogni versione si pubblica l'indice firmato con il sistema nuovo, così justOS avvisa da solo che è disponibile un aggiornamento.
- **Terminale**: Ctrl+Z sospende un programma Linux e ridà il prompt; `jobs`, `fg` e `bg` lo riprendono.
- **Programmi Linux più compatibili**: SIGSTOP, SIGTSTP e SIGCONT, fino a 65536 file aperti per processo, `statfs` con lo spazio vero del volume.
- **Il nuovo logo** (le quattro forme) nella barra e in Informazioni sul sistema.
- **AutoCAD 2027**: l'installer mostra le sue pagine e scarica i pacchetti; l'installazione si ferma ancora sui pacchetti MSIX, perché Wine non verifica le firme alla data della marca temporale come fa Windows. È il prossimo passo.

## Novità della 0.14.0

- **App Android**: nel Negozio, categoria *Android*, c'è **App Android**. Installa l'Android Translation Layer (il runtime di Android con il framework sopra GTK 4, circa 200 MB da scaricare): dopo, un doppio clic su un file `.apk` apre l'app in una finestra di justOS come le altre, con il mouse e la tastiera. Il primo avvio prepara il runtime, circa un minuto. Molte app usano parti di Android che non ci sono ancora e si chiudono subito: è l'inizio.
- **Blender 5.2** nel Negozio, la versione ufficiale di blender.org: modella, anima e fa il rendering in 3D anche senza scheda grafica, disegnando con il processore (Mesa llvmpipe, con AVX).
- **Programmi Windows con il 3D**: Direct3D e OpenGL disegnano con il processore su tutti i core; Wine Mono e Wine Gecko sono preinstallati (programmi .NET e pagine HTML nei programmi), e i caratteri hanno le misure di quelli di Windows.
- **I programmi Windows partono prima**: l'ambiente di Wine si prepara da solo, in silenzio, poco dopo l'accensione, così il primo doppio clic su un `.exe` non aspetta più.
- **Più programmi Windows moderni**: le funzioni di Windows che Wine 10 non ha e che Chromium/Electron chiama (penna e touch, finestre affiancate, ACL condizionali, AppContainer, UI Automation) ora rispondono come su un PC senza quei dispositivi, invece di far chiudere il programma.
- **Aggiornamenti di sicurezza di Debian**: justOS legge gli indici `.xz`, quindi i programmi Linux installati prendono anche le versioni corrette di `trixie-security` e `trixie-updates`. Si installano anche gli archivi `.tar.xz` e i `.deb` compressi con xz.
- **Pacchetti macOS recenti**: i `.pkg` con il contenuto compresso LZMA (`pbzx`) si aprono e i file vengono estratti.
- **Il Negozio mette in coda**: se premi «Installa» su un'app mentre un'altra si sta installando, aspetta il suo turno invece di dare errore.
- **Animazioni della barra più pulite**: quando la barra cambia forma (ricerca delle app, centro di controllo) non compaiono più il rettangolo nero e i blocchi grigi, né lo scatto alla fine.
- **JustOS Connect 1.2**: nuovo aspetto Material 3 e un logo nuovo; c'è anche una versione da scaricare dal browser, senza l'accesso alle notifiche.
- **Nuovo logo** di justOS.
- **Programmi Linux più compatibili**: `execve` da un programma con più thread, `ptrace` (il server di Wine lo usa), mount di tipo bind e contenitori, futex con eredità di priorità, `process_vm_readv` e `process_vm_writev`, `preadv2` e `pwritev2`, `mremap` e `MAP_32BIT` come su Linux, le richieste netlink sulle interfacce di rete. Un programma che apre il microfono non resta più bloccato in attesa della risposta al permesso.
- **AutoCAD**: l'installer web arriva alla sua finestra (Electron), che ora si apre, ma il contenuto resta ancora nero: ci sto lavorando.

![Un'app Android su justOS](https://raw.githubusercontent.com/justapps-it/justOS/main/docs/screenshots/android.png)

## Novità della 0.13.0

- **Il Negozio ha programmi veri**: LibreOffice Writer, GIMP, Inkscape, Thunderbird, il Visualizzatore di documenti, Gnumeric, Xournal++, Mousepad, Geany, FileZilla, Remmina, Ristretto e il Solitario arrivano dall'archivio firmato di Debian, con tutto quello che serve. Il Negozio mostra quanto pesano e l'avanzamento in percentuale; finita l'installazione il programma è nel launcher con il suo nome e la sua icona. **Rimuovi** toglie il programma e i pacchetti che erano arrivati con lui. LibreOffice e Thunderbird sono in italiano.
- **Molta meno memoria**:
  - la scrivania appena accesa usa circa 60 MiB;
  - con una dozzina di programmi aperti e chiusi resta sotto i 250 MiB;
  - la cache dei dischi si restituisce da sola quando la memoria serve ai programmi.
- **Firefox più leggero**: niente processi preparati in anticipo, un processo per sito, le estensioni nel processo principale, le schede scaricate quando la memoria scarseggia. Niente telemetria e niente storie sponsorizzate nella nuova scheda.
- **Wine più leggero e più veloce da preparare**: le DLL dei programmi Windows sono alleggerite, e la preparazione occupa 335 MiB invece di 1,4 GiB e richiede circa un minuto e un quarto invece di un minuto e mezzo.
- **Programmi Linux più compatibili**:
  - memoria condivisa e semafori System V, che molti programmi audio e Qt usano;
  - gli script d'installazione dei pacchetti Debian funzionano (debconf, ucf, gli aggiornamenti delle cache di icone, font e schemi);
  - i programmi Qt disegnano direttamente sullo schermo di justOS;
  - i giochi in /usr/games si trovano;
  - c'è /proc/version;
  - i programmi avviati dalla scrivania girano come utente normale e non come amministratore (VLC si rifiutava di partire);
  - i programmi Qt installano da soli il loro modulo Wayland;
  - i lucchetti sui file rispondono come su Linux (il database dei progetti di Audacity si apre).
- Nel Terminale `uninstall <nome>` rimuove anche i pacchetti Debian, e `install <nome>` mostra la percentuale.
- **Audacity** parte dal Negozio con la sua finestra.
- Non ancora: la finestra di VLC. VLC 3 la apre solo attraverso un server X (XWayland), che justOS non ha ancora; per ora VLC parte senza interfaccia.

![Audacity installato dal Negozio](https://raw.githubusercontent.com/justapps-it/justOS/main/docs/screenshots/audacity.png)

![LibreOffice installato dal Negozio](https://raw.githubusercontent.com/justapps-it/justOS/main/docs/screenshots/libreoffice.png)

## Novità della 0.12.0

- **La barra dinamica**: in basso al centro c'è una sola barra che cambia forma. È il dock con le app e lo stato, e con un'animazione diventa il **centro di controllo** (Wi-Fi e Bluetooth con le loro pagine, Non disturbare, volume, luminosità, musica, Blocca, Riavvia, Spegni), l'indicatore del **volume** e della luminosità, le **notifiche**, il **player musicale**, la conferma di spegnimento e la ricerca del **launchpad**. Il logo apre il launchpad; il clic destro sul logo apre il menu di sistema.
- **Nuova schermata di blocco**: un tastierino se la password è un PIN di 4–8 cifre, altrimenti il campo della password.
- **Finestre nuove**: cornice chiara smerigliata, pulsanti riduci, schermo intero e chiudi in alto a destra, ridimensionamento da bordi e angoli, riduzione «genie» verso l'icona nel dock. Doppio clic sulla barra del titolo per ingrandire; con lo **schermo intero** la barra si nasconde e torna portando il mouse in basso o premendo da solo il tasto Windows.
- **Avvio delle app**: mentre un'app si apre la sua icona saltella nel dock, senza notifiche. Se prima va preparato l'ambiente per i programmi Windows, la barra si trasforma e mostra l'avanzamento, il tempo che manca e Annulla (o Riprova se qualcosa va storto).
- **Nuovo sfondo predefinito**: «Enrosadira», le Dolomiti al tramonto.
- Spariscono il vecchio dock, l'isola, il vecchio centro di controllo e i pannelli; con loro le impostazioni «Dock compatto» e «Ingrandimento icone».

![La barra dinamica diventa il centro di controllo](https://raw.githubusercontent.com/justapps-it/justOS/main/docs/screenshots/centro-controllo.png)

## Novità della 0.11.0

- **JustOS Connect**: il telefono Android entra nel sistema. Scarica `justos-connect.apk` qui sotto (Android 8 o più recente), aprila sulla stessa rete del computer, tocca il tuo PC e scrivi il codice di sei cifre che compare nella finestra **JustOS Connect**. Da quel momento:
  - i **file** passano in entrambe le direzioni (sul telefono anche da *Condividi → JustOS Connect*; sul computer arrivano in *Scaricati*);
  - lo **schermo** del computer si vede sul telefono e si tocca per spostare il puntatore;
  - il telefono fa da **trackpad e tastiera**: un dito muove, un tocco clicca, due dita scorrono, con frecce, Esc, F1–F12 e volume;
  - **notifiche**, **batteria** e **appunti** del telefono arrivano sul computer, e dal computer si fa **squillare** il telefono per ritrovarlo.
  Tutto è cifrato (ECDH P-256 e AES-256-GCM). Nel Terminale c'è anche `connect`. Abbina il telefono sulla rete di casa, non su un Wi-Fi pubblico.
- **Bluetooth**: tastiere e mouse, classici e LE, con l'associazione da **Impostazioni → Bluetooth**; driver per gli adattatori USB e per i Realtek come l'RTL8852BE. Provato su un controller emulato.
- **Wi-Fi**: ricerca delle reti, WPA2 e WPA3 e connessione automatica, provate con un access point simulato. Il driver per la Realtek RTL8852BE carica il firmware ma non si collega ancora.

## Novità della 0.10.0

- **Permessi come su un telefono**: le app non ricevono più nessun permesso quando le installi. La prima volta che una vuole una cartella, la rete, la fotocamera, il microfono o mandare notifiche, compare un popup al centro della sua finestra con *Consenti*, *Solo questa volta* e *Non consentire* (già selezionato, anche con Esc). Dopo due *Non consentire* di fila l'app non chiede più. In **Impostazioni → Privacy** vedi ogni permesso e ogni app, con un interruttore per cambiare idea e *Chiedi di nuovo*.
- **Anche Firefox chiede il microfono**, con il suo nome e la sua icona, come i programmi Linux e Windows.
- **Il microfono funziona**: la scheda audio registra, e Firefox, `parec` e i programmi Windows ricevono il suono.
- **I programmi Windows hanno l'audio**: con Wine suonano (WASAPI e waveOut) e registrano.
- **I pacchetti `.deb` portano con sé quello che gli serve**: con un doppio clic justOS cerca nell'archivio di Debian le dipendenze che mancano, ti dice cosa aggiunge («Servono anche 9 pacchetti, 9,7 MB») e le installa. L'indice è verificato con la firma di Debian e ogni file con la sua impronta SHA-256. Nel Terminale c'è anche `deb get <nome>`: `deb get figlet`, `deb get cowsay`.
- Gli script che iniziano con `#!` (Perl, Python, shell) partono dal Terminale.

![Firefox chiede il microfono](https://raw.githubusercontent.com/justapps-it/justOS/main/docs/screenshots/permessi.png)

## Novità della 0.9.1

- **I programmi Linux hanno l'audio**: Firefox (YouTube, i siti, i suoni delle pagine) suona attraverso un piccolo server PulseAudio dentro il kernel, mescolato ai suoni di sistema e al volume delle Impostazioni. Senza scheda audio i programmi non si bloccano.
- **Firefox si presenta ai siti come Firefox per Windows**: le pagine di download propongono la versione `.exe`, che si avvia con un doppio clic grazie a Wine.
- I pacchetti `.deb` di Debian si installano con un doppio clic (o `deb install` nel Terminale), se le loro dipendenze sono già nel sistema.

## Novità della 0.9.0

- **La barra si trasforma**: invece di aggiungere una seconda barra, il dock stesso diventa un'isola al centro in basso per quello che succede (una notifica, il volume o la luminosità, un programma che si avvia, una canzone o un timer appena partiti, un timer che suona). Appena ci passi sopra con il puntatore torna la barra delle app; quando te ne vai l'isola ricompare.
- **Il dock non scatta più**: passandoci sopra, lo sfondo resta fermo e le icone crescono sul posto.
- **Più monitor**: con una scheda video che ne gestisce più di uno (per ora virtio-gpu nelle macchine virtuali), la scrivania si allarga su tutti; orologio e dock stanno sul monitor principale, le finestre passano da uno all'altro e si ingrandiscono sul loro. In Impostazioni → Schermo si sceglie il principale, l'ordine o la duplicazione, e la scelta resta.
- **Firefox apre le schede anche con 1 GiB di memoria**: un processo figlio condivide le pagine del padre finché uno dei due non scrive (`fork` copy-on-write), invece di copiarle tutte subito.
- **Firefox si chiude davvero**: prima, alla chiusura, restava bloccato un minuto e poi si fermava con un errore; ora esce da solo.
- **Sospensione anche sui portatili senza S3** (Modern Standby): s2idle, con i dispositivi fermi, lo schermo nero e i processori nel loro stato di riposo più profondo; si risveglia con il tasto di accensione, il coperchio, la tastiera o la sveglia.
- **Anteprime in File**: le immagini PNG, JPEG, GIF e QOI si vedono come miniature; il Visualizzatore apre anche PNG, JPEG e GIF.
- **La ricerca guarda anche dentro i file**: con Ctrl+Spazio, dopo i risultati per nome, la sezione *Contenuto* mostra i file di testo che contengono quello che scrivi, con la riga trovata.
- **Selettore di file dei programmi GTK** (Firefox compreso): si apre nella cartella home invece che su "Recenti" vuoto, i file recenti funzionano e non c'è più il Cestino che dava errore; le impostazioni dei programmi GTK restano da un avvio all'altro.
- **`help` del Terminale in italiano.**
- **Firefox, GTK e Wine in italiano**: menu, finestre di dialogo e messaggi dei programmi Linux e Windows sono tradotti; date e numeri seguono le regole italiane, e Firefox controlla l'ortografia in italiano.
- **Gli aggiornamenti arrivano da justapps-it**: l'indice firmato degli aggiornamenti si è spostato nella nuova casa del progetto. Chi ha installato la 0.8 vede l'annuncio della 0.9 in Info sistema, ma deve scaricarla a mano; dalla 0.9 in poi gli aggiornamenti si installano da soli.

![Programma che si avvia nella barra](https://raw.githubusercontent.com/justapps-it/justOS/main/docs/screenshots/isola.png)

## Cosa non va ancora

- I programmi Windows chiedono Wine, che ora si prende dal Negozio: è quello di Debian, solo a 64 bit, e su justOS non è ancora stato provato.
- Molti programmi Windows a 32 bit e quelli grandi (Steam, per esempio) si fermano: la compatibilità è agli inizi.
- I driver di Wi-Fi, Bluetooth e schede video sono scritti in gran parte senza hardware: quali sono stati provati, e come, è in [docs/driver.md](https://github.com/justapps-it/justOS/blob/main/docs/driver.md#hardware-supportato).
- La sospensione è confermata su un solo portatile, il Dell qui sopra; altrove è provata solo in QEMU.
- L'installazione su disco è confermata su un solo PC vero, il Dell qui sopra.
- Lo stato di ogni driver è in [docs/driver.md](https://github.com/justapps-it/justOS/blob/main/docs/driver.md#hardware-supportato), cosa manca e in che ordine nella [roadmap](https://github.com/justapps-it/justOS/blob/main/docs/roadmap.md).

## File

| File | Cosa farne |
|---|---|
| `justos-img.zip` | **Immagine di disco** (scompattata 3 GiB, BIOS e UEFI): si scrive su una chiavetta USB da almeno 4 GB (balenaEtcher, Rufus in modalità DD, `dd`) per avviare un PC vero, o si usa come disco di una macchina virtuale. Con Secure Boot acceso, la prima volta si registra la chiave di justOS: [come si fa](https://github.com/justapps-it/justOS/blob/main/docs/avvio-sicuro.md). |
| `justos.iso` | **CD live**: si avvia in una macchina virtuale o da un CD, con BIOS o UEFI, senza disco rigido. Il sistema gira in memoria: le modifiche si perdono allo spegnimento. |
| `SHA256SUMS` | le impronte dei file |

## Provarlo

- **QEMU**, immagine di disco: `qemu-system-x86_64 -m 2G -smp 4 -drive file=justos.img,format=raw -device ich9-intel-hda -device hda-output` (con `-accel kvm` su Linux o `-accel whpx` su Windows va molto più veloce).
- **QEMU**, CD live: `qemu-system-x86_64 -m 1G -cdrom justos.iso`
- **VirtualBox**: nuova macchina "Other/Unknown (64-bit)", nessun disco, `justos.iso` nel lettore CD.

Al primo avvio justOS fa qualche domanda (tema, tastiera, account), poi apre la scrivania. Documentazione nel [README](https://github.com/justapps-it/justOS#readme).
