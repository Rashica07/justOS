# Point

Il browser di justOS: schede, segnalibri, cronologia, vista di lettura,
ricerca nella pagina, zoom, download e blocco della pubblicità, con un motore
scritto per justOS (`libs/justpage`) e gli script delle pagine in QuickJS
(`libs/justjs`). Com'è fatto: `docs/programmi.md`.

Tiene i suoi dati in `~/.justbrowse`: `settings.json`, `bookmarks.json`,
`history.json`, `cookies`, `local/` (i dati dei siti), `cache/` ed
`extensions/` (filtri `.txt` nel formato di Adblock Plus, solo le regole
semplici, o `.json` con `block`, `hide`, `css` e `redirect`).

Le pagine possono: usare i propri caratteri, mostrare video e audio (MP4 con
H.264 e AAC), animazioni CSS e `animate()`, tele 2D, riquadri (`iframe`),
aprire WebSocket ed EventSource, tenere dati in `localStorage` e `indexedDB`,
far lavorare i Worker, leggere misure vere degli elementi, sapere che cosa si
vede (`IntersectionObserver`), far scrivere testo formattato e ricevere file,
essere fatte di componenti (`shadow DOM`, `slotchange`, `::part`), usare le
query dei contenitori e `clip-path`, gestire i cookie con `cookieStore`.

Le parole scritte nella barra degli indirizzi vanno al motore di ricerca
scelto in *Impostazioni*.

Non ci sono, per ora: WebGL, WebAssembly, `AudioContext`, `CompressionStream`,
Service Worker, video WebM, HE-AAC con SBR, caratteri a colori. Limiti:

- i Worker lavorano nello stesso filo della pagina;
- `BroadcastChannel` e `SharedWorker` non passano da una scheda all'altra, e
  due schede dello stesso sito hanno ognuna la sua copia di `indexedDB`;
- da un campo che accetta più file se ne sceglie uno;
- le trasformazioni 3D sono approssimate;
- `clip-path` non ha `path()` e `url()`, non si anima e non limita i clic;
- le forme dentro un `<svg>` della pagina non prendono lo stile dalle classi
  della pagina; le immagini JPEG XL non si vedono.
