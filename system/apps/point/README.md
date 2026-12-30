# Point

Il browser di justOS: schede, segnalibri, cronologia, vista di lettura,
ricerca nella pagina, zoom, download e blocco della pubblicità, con un motore
scritto per justOS (`libs/justpage`) e gli script delle pagine in QuickJS
(`libs/justjs`). Com'è fatto: `docs/programmi.md`.

Tiene i suoi dati in `~/.justbrowse`: `settings.json`, `bookmarks.json`,
`history.json`, `cookies`, `local/` (i dati dei siti), `cache/` ed
`extensions/` (filtri `.txt` nel formato di Adblock Plus, solo le regole
semplici, o `.json` con `block`, `hide`, `css` e `redirect`).

Non ci sono: video e audio nella pagina, WebGL,
caratteri scaricati dai siti, invio di file.
