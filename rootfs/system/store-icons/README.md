# Icons of the catalog's apps

The Store shows these pictures for the apps of `store-catalog.json` that
justOS installs from Linux packages (`<id>.qoi`, 128 × 128, RGBA). They are
the apps' own icons, taken from their Ubuntu 24.04 packages
(`/usr/share/icons/hicolor`, the largest size; SVGs drawn at 256 pixels with
Chromium) and converted to QOI with `tools/assets/qoi.py`:

| File | Package | Icon |
|---|---|---|
| libreoffice.qoi | libreoffice-common | libreoffice-writer (512) |
| gimp.qoi | gimp-data | gimp (256) |
| inkscape.qoi | inkscape | org.inkscape.Inkscape (256) |
| blender.qoi | blender-data | blender.svg |
| evince.qoi | evince | org.gnome.Evince.svg |
| gnumeric.qoi | gnumeric-common | org.gnumeric.gnumeric (256) |
| xournalpp.qoi | xournalpp | com.github.xournalpp.xournalpp.svg |
| mousepad.qoi | mousepad | org.xfce.mousepad.svg |
| geany.qoi | geany-common | geany.svg |
| filezilla.qoi | filezilla-common | filezilla.svg |
| remmina.qoi | remmina-common | org.remmina.Remmina (512) |
| ristretto.qoi | ristretto | org.xfce.ristretto.svg |
| aisleriot.qoi | aisleriot | gnome-aisleriot (256) |
| thunderbird.qoi | papirus-icon-theme (GPL-3.0) | Papirus/64x64/apps/thunderbird.svg |

Thunderbird's Ubuntu package is a snap stub without an icon, hence Papirus.
Each icon keeps the license of the package it comes from (its
`/usr/share/doc/<package>/copyright`); the logos are trademarks of their
projects and are shown only to name the app that gets installed.

The Just Apps (`justchords.qoi`, `justclip.qoi`, `justconvert.qoi`,
`justcode.qoi`) are our own: drawn by us, taken from each app's repository
(`public/icons/icon-512.png`, for JustCode `desktop/build/icon.png`) and
shrunk to 128 x 128. Their `justos/assets/icon.png` is the same picture,
which the Store prefers when it installs the app.

`justbrowse.qoi` (Point) is our own too: a white pointer and its waves on a blue
tile, drawn by `tools/assets/icone-satinate/icone.py` (`justbrowse`) and
shrunk to 128 x 128. `rootfs/apps/justbrowse.qoi` is the same file, and
`app/assets/icon.png` in justBrowse's repository the same picture.
