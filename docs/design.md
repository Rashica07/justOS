# Il design di justOS

La guida di stile di justOS e delle sue app: colori, carattere, misure,
componenti, icone, logo e movimento. I valori sono **presi dal codice**, con
il file da cui vengono: se il codice e questa pagina non dicono la stessa
cosa, ha ragione il codice e la pagina va corretta. Come funziona la
grafica, invece, è in [gui.md](gui.md).

Le misure sono in **unità**: un'unità è un pixel, o due sugli schermi ad alta
densità. I colori sono `#RRGGBB`, con l'opacità a parte.

I percorsi corti:

| Nome | File |
|---|---|
| `color` | `system/libs/justkit/src/color.rs` |
| `kit` | `system/libs/justkit/src/kit.rs` |
| `text` | `system/libs/justkit/src/text.rs` |
| `ui` | `system/kernel/src/gui/ui.rs` (per i programmi `system/libs/justui/src/ui.rs`) |
| `wm` | `system/kernel/src/gui/wm.rs` |
| `bar` | `system/libs/justshell/src/bar.rs` |

## In breve

1. **Vetro**: lo sfondo sfocato sotto una tinta, una linea sottile attorno e
   un riflesso in alto.
2. **Bianco e nero**: l'accento è bianco sullo scuro e quasi nero sul chiaro.
   Il colore serve per gli stati, le icone delle app e il marchio.
3. **Il gioco degli angoli**: gli elementi vicini hanno angoli grandi fuori e
   piccoli dove si toccano, così sembrano un pezzo solo.

Le tabelle descrivono quello che il codice fa oggi. Quello che è una proposta
sta solo in *Regole proposte*, in fondo.

## Colori

### Testo e superfici

| Ruolo | Funzione | Scuro | Chiaro | Dove |
|---|---|---|---|---|
| Testo | `text()` | `#FFFFFF` | `#1D1D1F` | `color` |
| Testo secondario | `muted()` | `#B4B4BC` | `#4E4E54` | `color` `MUTED` |
| Testo tenue, didascalie | `faint()` | `#A6A6AE` | `#59595F` | `color` `FAINT` |
| Testo delle righe | `dim()` | `#CCCCCC` | `#3A3A3C` | `color` `DIM` |
| Testo sopra l'accento | `ink()` | `#000000` | `#FFFFFF` | `color` `INK` |
| Contenuto della finestra | `well()` | nero 35 % | bianco 35 % | `ui` `DARK`, `LIGHT` |
| Linea sottile | `line()` | bianco 12 % | nero 10 % | `ui` |
| Riflesso in alto | `sheen()` | bianco 18 % | bianco 60 % | `ui` |
| Riga o scheda | `fg_pm(35)` | bianco 3,5 % | nero 3 % | `kit` `row_box` |
| Elemento scelto | `selected()` | bianco 16 % | nero 10 % | `color` (con un accento scelto: quel colore al 38 %, 22 % nel chiaro) |
| Campo di testo | `field()` | nero 45 % | bianco 75 % | `color` |
| Interruttore spento | `knob()` | `#4A4A53` | `#D1D1D6` | `color` `KNOB` |

Un bianco «a una certa opacità» si scrive `color::fg(percento)`: nel chiaro
diventa nero a tre quarti di quell'opacità.

### Vetro

| Superficie | Scuro | Chiaro | Costante (`color`) |
|---|---|---|---|
| Finestra | `#10121A` 84 % | `#F4F4F7` 90 % | `FRAME_GLASS` |
| Barra laterale | `#10121A` 84 % | `#EAEAEE` 91 % | `SIDE_GLASS` |
| Contenuto accanto alla barra laterale | `#0C0E14` 86 % | `#F7F7F9` 91 % | `MAIN_GLASS` |
| Barra dinamica | `#10121A` 82 % | `#F4F4F7` 86 % | `BAR_GLASS` |

Una prova in `color` (`text_is_legible_on_every_glass`) controlla che i grigi
del testo arrivino a un contrasto di 4,5 su ogni vetro, con lo sfondo
peggiore. Chi cambia un vetro o un grigio la fa girare.

### Stati

| Stato | Colore | Costante (`color`) |
|---|---|---|
| Riuscito, attivo | `#4ADE80` | `SUCCESS` |
| Attenzione | `#FCD34D` | `WARNING` |
| Errore | `#F87171` | `DANGER` |
| Pulsante pericoloso | fondo `#EF4444` 14 %, bordo 30 %, testo `#FCA5A5` | `DANGER_FILL`, `DANGER_BORDER`, `DANGER_TEXT` |

Gli avvisi di `kit` mettono da soli l'icona giusta (`circle-check`,
`triangle-alert`, `circle-alert`, `info`).

### Accento

Lo sceglie l'utente in Impostazioni → Aspetto (`ACCENTS` in
`gui/apps/prefs.rs`): Neutro (bianco o nero), Viola `#8652FF`, Blu `#0A84FF`,
Turchese `#30B0C7`, Verde `#30D158`, Giallo `#FFB020`, Arancione `#FF6A14`,
Rosa `#FF375F`. Si legge con `color::accent()`; il testo sopra con
`color::on_accent()`, che sceglie bianco o nero secondo la luminosità.

### Contrasto elevato

`ui::HC_DARK` e `ui::HC_LIGHT`: superfici piene, linee visibili (70 %), testo
bianco o nero puro. Chi usa le funzioni di `ui` li ha senza fare niente.

## Carattere

**Allo** (di Josh Puckett, licenza OFL 1.1) per tutto; **DejaVu Sans Mono**
per il terminale e il codice. Licenze in `system/kernel/assets/LICENSES.md`.
I caratteri sono immagini già pronte: esistono solo queste misure, e
`text::font(misura, peso)` prende la più vicina.

| Peso | Misure |
|---|---|
| Regular | 12, 14, 16, 17, 20, 24, 30 |
| Medium | 13, 15, 18, 22, 32 |
| Bold | 11, 13, 14, 15, 16, 18, 20, 22 |

| Uso | Carattere |
|---|---|
| Titolo di una riga | Bold 16 (`Strong16`) |
| Descrizione di una riga | Regular 12 (`Small`) |
| Testo normale, campi | Regular 14 (`Body`) |
| Campo di ricerca | Regular 16 (`Text16`) |
| Pulsante principale | Bold 14 (`Strong`) |
| Altri pulsanti, voci di un gruppo | Medium, chiesto a 14 |
| Voce scelta di un gruppo | Bold 15 (`Strong15`) |
| Titoletto di sezione, tag | Bold 11 (`Caps`); i titoletti in maiuscolo con 1 unità tra le lettere |
| Codici | Regular 30 (`Text30`), 7 unità tra le cifre |

Un testo che non ci sta finisce con «…» (`Kit::text_fit`). I testi si scrivono
in italiano nel codice e si traducono in `justlang` (`en.txt`, `de.txt`): il
tedesco è spesso più lungo, quindi un pulsante prende la larghezza dal testo.

## Misure

### Angoli (`kit::size`)

| Cosa | Raggio |
|---|---|
| Finestra (`FRAME_RAD` in `wm`), pannello | 26 fuori, 10 dove due pannelli si guardano |
| Scheda, riga di un elenco | 24 fuori, 6 dentro |
| Widget nella finestra | 22 |
| Gruppo di pulsanti | 20 fuori, 6 dentro, 14 accanto a quello scelto |
| Menu | 18 |
| Avviso, elenco compatto | 14 |
| Campo di testo, ricerca | 12 |
| Tag | 4 (quello «success» è una pillola) |
| Pulsante | metà dell'altezza (pillola) |

Gli angoli di un gruppo si chiedono a `justkit::corners` e
`justkit::group_corners`, non si scrivono a mano.

### Altezze e spazi

| Cosa | Unità | Dove |
|---|---|---|
| Riga del titolo della finestra | 60 | `wm` `TITLE_H` |
| Pulsanti della finestra | 28, distanti 8 | `wm` `CTL_BTN`, `CTL_GAP` |
| Spazio tra barra laterale e contenuto | 9 | `justdk` `WIN_PANE_GAP` |
| Pulsante | 40 | `kit` `BUTTON_HEIGHT` |
| Margine ai lati del testo di un pulsante | 21 | `kit` `button_size` |
| Riga di un elenco | 57, con descrizione 74 | `kit` `row_height` |
| Riga con interruttore | 68, con descrizione 74 | `kit` `setting_height` |
| Margini di una riga | 22 ai lati, 18 sopra e sotto | `kit` `ROW_PAD_X`, `ROW_PAD_Y` |
| Interruttore | 54 × 34 | `kit` `TOGGLE_W`, `TOGGLE_H` |
| Voce di un gruppo | 46 | `kit` `SEGMENT_HEIGHT` |
| Spazio tra le voci di un gruppo | 3 | `justui` `segments` |
| Barra delle schede | 70 | `kit` `TAB_BAR_HEIGHT` |
| Avviso a comparsa | 60 | `kit` `TOAST_HEIGHT` |
| Pannello laterale | 384 | `kit` `SIDE_PANEL_WIDTH` |
| Finestra più piccola | 460 × 320 | `justshell` `wm.rs` `MIN_W`, `MIN_H` |
| Barra dinamica | alta 68, a 28 dal bordo, angoli 22 | `bar` `IDLE_H`, `BOTTOM`, `DOCK_R` |

Sotto le 860 unità (`COMPACT_WIDTH`) il pannello laterale diventa un foglio
dal basso.

## Componenti

Tutti in `justkit::Kit`. Il kernel li usa con `ui::kit()`, i programmi con
`justui::ui`, justScript con i suoi componenti.

| Componente | Quando | Aspetto |
|---|---|---|
| `button` Primary | l'azione principale | pillola piena nel colore d'accento |
| `button` Secondary | le altre azioni | bianco 6 %, bordo 12 % |
| `button` Danger | cancella, disinstalla | rosso tenue |
| `button` Ghost | barre degli strumenti | niente fondo finché non c'è il puntatore |
| `segment` | una scelta tra poche, la barra laterale | il scelto è una pillola di vetro più chiara |
| `row`, `setting` | elenchi, impostazioni | icona, titolo, descrizione, poi freccia o interruttore |
| `modular` | schede | bianco 3,5 %, ombra morbida |
| `field` | testo, password, ricerca, codici | nero 45 %; la ricerca grigia senza bordo |
| `alert`, `tag`, `pill` | stati | vedi *Stati* |
| `toast` | una conferma che passa | pillola di vetro |
| `empty` | un elenco vuoto | bordo tratteggiato, icona, titolo, spiegazione |
| `spinner` | attesa | un giro ogni 0,8 s |
| `bar` | avanzamento | si riempie in proporzione, senza animazione |

Stati di ogni controllo: sotto il puntatore più chiaro (i pulsanti salgono di
un'unità), scelto con un riflesso in alto, disabilitato al 40 %
(`color::fade`).

**Finestre.** Con una barra laterale la finestra è divisa in due pannelli:
titolo a sinistra, pulsanti a destra. La chiusura è sempre arancione
(`#FF5A1F`, `CTL_CLOSE` in `wm`).

**Conferme.** Come in Note (`gui/apps/notes.rs`): la domanda con il nome della
cosa («Eliminare «Spesa»?»), poi «Annulla» e «Elimina».

## Icone

Due famiglie.

**Simboli dell'interfaccia: [Lucide](https://lucide.dev).** Si chiamano per
nome (`icon("wifi")`), con i nomi di lucide.dev; la tabella è
`system/libs/arcc-core/src/ui/icons.rs`.
- Un colore solo, di regola quello del testo accanto. Nelle righe (`row`)
  no: l'icona è `#BBBBBB` (`ROW_ICON`) e la freccia è `faint()`.
- Misure usate dai componenti: 16 nei campi, 18 nei pulsanti e nei gruppi, 20
  nelle righe, 26 nel pulsante galleggiante (`fab`), 13 nei tag.
- Le cifre dell'orologio e qualche disegno della scrivania sono invece a pixel
  morbidi.

**Icone delle app, delle cartelle e dei file: di justOS, in plastica
satinata.** Forme piatte e semplici su una tessera squircle di 824 su 1024; il
rilievo lo dà solo il materiale. Regole e script in
`tools/assets/src/ticly-sequoia/README.md`.

## Logo

Quattro forme in una griglia 2 × 2 (`draw_mark` in `gui/splash.rs`), su un
quadrato di 98:

- celle di 46, spazio di 6, angoli di 5, angolo esterno di 40;
- in alto a sinistra e in basso a destra: quadrato con l'angolo esterno tondo;
- in alto a destra: quadrato;
- in basso a sinistra: **cerchio arancione `#FF5A1F`**, uguale in tutti gli usi
  qui sotto.

| Uso | Colore delle altre tre forme | Altezza |
|---|---|---|
| Avvio | crema `#F2EFE6` su `#171615` → `#0D0C0C` | 64 |
| Errore grave | crema `#F2EFE6` | 44 |
| Installazione | `knob_glyph()`: bianco o quasi nero | 56 |
| Barra dinamica all'accensione | bianco (quasi nero nel chiaro), che pulsa | 44 (`MARK_H`) |

Il logo con la scritta è `rootfs/system/gui/logo.qoi` (`res::draw_logo`),
usato nella configurazione iniziale; il banner è
`docs/brand/justos-banner.png`.

## Movimento

Il movimento segue il tempo, non i fotogrammi. Curve in
`system/libs/justshell/src/anim.rs`: `EASE` per i movimenti normali, `SPRING`
(una molla che supera di circa il 4 %) quando qualcosa cambia forma, `SETTLE`
per chiudere, senza rimbalzo.

| Cosa | Durata | Dove |
|---|---|---|
| Menu | 140 ms | `gui/desktop.rs` |
| Finestra: chiudi | 170 ms | `Fx::ms` in `gui/desktop.rs` |
| Finestra: ingrandisci | 230 ms | `Fx::ms` |
| Finestra: riduci, riapri | 380 ms | `Fx::ms` |
| Finestra: apri | 420 ms | `Fx::ms` |
| Barra dinamica: cambio di forma | 600 ms | `bar` `MORPH_MS` |

Chiudere è più veloce che aprire. Un'animazione si può interrompere e
riparte da dove si trova.

## Regole proposte

Non sono scritte nel codice: sono la lettura di chi ha fatto questa guida, da
confermare o cambiare.

1. Una sola azione principale (pillola piena) per schermata.
2. Nelle app niente colori scritti a mano: le funzioni di `color` e `ui`
   seguono tema, accento e contrasto.
3. Uno stato non si dice solo con il colore: anche un'icona o una parola.
4. Il pulsante di una conferma dice il verbo («Elimina»), non «OK».
5. Un componente che manca si aggiunge a `justkit`, non dentro un'app.
6. Per l'interfaccia solo simboli di Lucide; lo stile satinato solo per app,
   cartelle e file.
7. Il logo si ridimensiona in proporzione; non si ridisegna, non si inclina e
   il cerchio resta arancione.

## Da decidere

Punti in cui il codice o i documenti non sono d'accordo. Qui sono solo
elencati: decide chi cura il design.

1. **Icone delle righe nel tema chiaro.** `Kit::row_content` le disegna
   sempre `#BBBBBB` (`ROW_ICON`): sul chiaro il contrasto è circa 1,8, ne
   servono 3.
2. **`well_pane` dei programmi** (`justui`) ha il bordo bianco fisso, quasi
   invisibile nel tema chiaro; quella del kernel segue il tema.
3. **Contrasto elevato solo nel sistema.** La chiamata `THEME` dice chiaro o
   scuro, non il contrasto: le finestre dei programmi restano normali.
4. **Tre arancioni.** `#FF5A1F` (logo, chiusura), `#FF5A14` (widget e barra),
   `#FF6A14` (accento Arancione).
5. **`ui::ORANGE` non è arancione** ma il giallo di `WARNING`, e
   `ORANGE_GRAD` è bianco: nomi rimasti da uno stile precedente.
6. **Due tavolozze uguali**, in `gui/ui.rs` e in `justui`, da tenere pari a
   mano. Potrebbero stare in `justkit`.
7. **`WINDOW_RADIUS` (18) non è usato**: le finestre hanno 26.
8. **Barre laterali** da 196 a 280 unità, una misura per app.
9. **`gui.md` da aggiornare**: la barra dinamica cambia forma in 600 ms (dice
   520) e la finestra si riduce in 380 (dice 450); la barra e i widget seguono
   il tema (dice che restano scuri); l'elemento scelto di un gruppo è vetro
   chiaro, non una pillola bianca. Anche il commento in testa a `gui/ui.rs`
   dice che il tema chiaro non c'è più.
10. **Nessuna impostazione «riduci movimento»** trovata nelle Impostazioni.
11. **Colori scritti a mano nelle app**: `#60A5FA`, `#A78BFA`, `#FB923C`,
    `#FF3B30`, `#EF4444`, `#DC2626`, `#34C759`, `#8E8E93`. Alcuni sono scelte
    dell'app (le tinte di Disegno), altri sono rossi e verdi di stato che non
    passano da `DANGER` e `SUCCESS`.
12. **Il colore del marchio.** `BRAND` è viola (`#8652FF`) e segna il cursore
    della ricerca e alcune scelte della scrivania; il logo è arancione.
