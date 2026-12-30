# Le icone di justOS

`tools/assets/gen_pixicons.py` le mette nell'atlante delle icone
(`rootfs/system/gui/icons.qoi`) con i nomi di justOS; la tabella è `ICONS`
in quello script. Ci sono solo quelle che il sistema mostra: i simboli
dell'interfaccia (Wi-Fi, blocco, ricerca...) sono di Lucide.

La cartella ha il nome del tema icone **Ticly Sequoia** (quello di ArcBase
desktop), da cui le icone venivano. Ne resta una, `org.kde.kolourpaint.png`:
Disegno, nel Negozio.

Le altre sono di justOS, in plastica satinata: disegni piatti e
semplici, su una tessera di 824 su 1024 con gli angoli squircle, a cui solo
il materiale dà rilievo. Sono i file `justos-*.png`.

Una parte la disegna `tools/assets/icone-satinate/icone.py` con Blender
(senza aprirlo: basta il suo modulo per Python). Ogni icona è una funzione
con le sue forme e i suoi colori; `icone.py calendar` rifà
`justos-calendar.png`, `icone.py --blend icone.blend` salva anche il file di
Blender. Sono: `files` (File), `image-viewer` (Anteprima), `emoji`,
`calendar`, `clock`, `disks`, `snipping`, `paint`, `recorder`, `keyboard`
(Tastiera su schermo), `code` (i programmi justScript), `photos`, `camera`,
`activity`, `window` (i programmi senza un'icona loro), `justbrowse`
(Point, il browser: va in `rootfs/apps` e nel Negozio, non nell'atlante), le otto cartelle
(`folder`, `folder-home`...) e i nove tipi di file (`file`, `file-pdf`...).

`justos-update.png` (la versione di justOS: Info sistema e gli aggiornamenti)
la disegna `tools/assets/gen_update_icon.py`: lo sfondo Enrosadira e il
numero della versione in vetro scuro. Va rifatta quando la versione cambia.

Il giorno sul Calendario lo scrive il sistema (`draw_today` in
`system/kernel/src/gui/res.rs`): se cambia il disegno, cambiano le misure lì.

Le altre sono immagini fatte a mano: `justos-music.png`,
`justos-calculator.png`, `justos-text-editor.png`, `justos-notes.png`,
`justos-reminders.png`, `justos-store.png`, `justos-settings.png`,
`justos-info.png`, `justos-terminal.png`, `justos-trash.png`,
`justos-magnifier.png`, `justos-launcher.png` (il tasto Just della dock) e i
giochi del Negozio (`justos-game-*.png`, con i numeri in Allo). Restano di
prima `justos-link.png` (Link) e `just-chords.png` (Just Chords); i sorgenti
SVG di quelle sono in `tools/assets/src/icone-justos/app`.
