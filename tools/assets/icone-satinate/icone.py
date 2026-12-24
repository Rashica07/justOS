#!/usr/bin/env python3
"""justOS's icons in satin plastic: flat, bold drawings to which only the
material gives relief, as in the Store's icon. Where it can, the tile itself
is the thing (the Store's bag, the mail's envelope, the emoji's face).

Needs Blender's Python module, shapely and fonttools (`pip install bpy shapely fonttools`).

Usage: icone.py [--size 256] [--samples 96] [--out folder] [--blend file] [names...]
  Renders the icons (all, or the named ones) as justos-<name>.png. With --blend it
  also saves a Blender file with a scene for each icon: shapes as editable
  curves, materials, lights and camera, ready for F12.

The pictures are used by tools/assets/gen_pixicons.py.
"""
import argparse
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from kit import *  # noqa: E402,F403

ICONS = {}
FAR = 6  # beyond the tile's edge


def icon(name):
    def add(f):
        ICONS[name] = f
        return f
    return add


def white():
    return satin("#ffffff")


def ink():
    return satin("#4b4c51")


# ------------------------------------------------------------------ apps


@icon("files")
def _():
    # The tile is a folder: a sheet looks out of its pocket.
    tile("#4a8ffb", "#3f82f6")
    sign(rr(6.5, 6, .7, 0, -.2), white(), 0, "Foglio")
    edge = [(-FAR, 1.75), (-1.2, 1.75)] + bez((-1.2, 1.75), (-.3, 1.75), (-.3, .75), (.6, .75)) + [(FAR, .75)]
    part(Polygon([(-FAR, -FAR)] + edge + [(FAR, -FAR)]), satin("#8bd0ff", "#58a4ff", (1.7, -4.2)), .22, "Tasca")


@icon("image-viewer")
def _():
    # The tile is the picture.
    tile("#86dcff", "#5cb8ff")
    sign(circ(1.05, 1.55, 1.75), satin("#ffd84a"), 0, "Sole")
    far = Polygon([(-FAR, -FAR), (-FAR, -.6)] + bez((-FAR, -.6), (-3.2, 1.6), (-1.9, 1.6), (.4, -1.2)) + [(FAR, -FAR)])
    near = Polygon([(-2.6, -FAR)] + bez((-2.6, -4.2), (.2, -.9), (1.7, -1.6), (FAR, .9)) + [(FAR, -FAR)])
    part(far, satin("#4a8dff"), 0, "Collina lontana")
    part(near, satin("#2f62ee"), .08, "Collina vicina")


@icon("messages")
def _():
    tile("#6fe88f", "#26c257")
    b = union(circ(2.75, 0, .3), Polygon([(-2.6, -.6), (-2.75, -3.05), (-.1, -2.3)]).buffer(-.4, join_style="mitre").buffer(.52))
    sign(soften(b, .12), white(), 0, "Fumetto")
    for y, w, x in ((.85, 2.9, 0), (-.35, 1.8, -.55)):
        sign(rr(w, .62, .31, x, y), satin("#35c964"), .14, "Riga")


@icon("mail")
def _():
    # The tile is the envelope.
    tile("#5cb3ff", "#3a7bff")
    flap = Polygon([(-FAR, FAR), (-FAR, 3.6), (-.75, -.75)] + bez((-.75, -.75), (-.3, -1.12), (.3, -1.12), (.75, -.75), 16) + [(FAR, 3.6), (FAR, FAR)])
    part(flap, satin("#f2fbff"), .06, "Lembo")


@icon("calendar")
def _():
    # The tile is the sheet. The day here is only an example: the system
    # writes today's over it (gui/res.rs, draw_today).
    tile("#ffffff")
    part(box(-FAR, 1.35, FAR, FAR), satin("#ff7d74", "#fb4b55", (4.2, 1.3)), .05, "Testata")
    solid(text("LUN", 1.15, 0, 2.55), .05, .07, white(), .025, "Giorno")
    solid(text("17", 3.1, 0, -1.3), 0, .07, ink(), .025, "Numero")


@icon("clock")
def _():
    # The tile is the dial.
    tile("#ffffff")
    for a in range(0, 360, 90):
        sign(rot(rr(.5, 1.0, .25, 0, 3.05), a), satin("#d5dae4"), 0, "Tacca")
    for a, n, up in ((-60, 1.7, 0), (60, 2.5, .02)):
        sign(rot(line([(0, 0), (0, n)], .85), -a), ink(), up, "Lancetta")
    sign(circ(.66), satin("#ff7a33"), .12, "Perno")


@icon("code")
def _():
    tile("#8f8bff", "#5a4bf5")

    def brace(s):
        p = bez((-1.35, 2.35), (-2.35, 2.35), (-2.3, 1.75), (-2.3, 1.1)) + bez((-2.3, 1.1), (-2.3, .35), (-2.5, 0), (-3.05, 0))[1:]
        p += [(x, -y) for x, y in reversed(p)][1:]
        return line([(x * s, y) for x, y in p], .78)
    for s in (1, -1):
        sign(brace(s), white(), 0, "Graffa")
    sign(circ(.68), satin("#ffb14a"), 0, "Punto")


@icon("disks")
def _():
    # An external drive, from the front.
    tile("#5b5c62", "#2f3035")
    top = union(poly([(-2.1, 2.3), (2.1, 2.3), (3.05, -.6), (-3.05, -.6)], .35), box(-2.9, -1.2, 2.9, -.5))
    sign(soften(top, .1), satin("#b4bccb", "#8f98aa", (2.3, -.6)), 0, "Coperchio")
    sign(rr(6.1, 2.1, .6, 0, -1.4), satin("#ffffff", "#e3e7f0", (-.4, -2.4)), .08, "Fronte")
    sign(circ(.34, 2.1, -1.4), satin("#35d873"), .2, "Spia")
    sign(rr(2.2, .42, .21, -1.35, -1.4), satin("#a9b0bf"), .2, "Fessura")


def scissors(k, x, y, a):
    """The two halves of a pair of scissors (blade, handle), their pivot at
    (x, y), and the pivot."""
    def at(q):
        return move(rot(scale(q, k), a), x, y)
    halves = []
    for m in (-1, 1):
        blade = Polygon([(-.34, -.5)] + bez((-.4, .2), (-.42, 1.6), (-.2, 2.9), (.22, 3.6), 20) + [(.34, .3), (.34, -.5)])
        blade = rot(affinity.scale(soften(blade, .07), m, 1, origin=(0, 0)), -15 * m)
        hole = rot(move(affinity.scale(circ(.56), .84, 1.18), 0, -2.35), -24 * m)
        loop = rot(move(affinity.scale(circ(1.0), .88, 1.12), 0, -2.35), -24 * m)
        stem = rot(line([(0, 0), (0, -1.45)], .56), -24 * m)
        halves.append((at(blade), at(soften(union(loop, stem) - hole, .05))))
    return halves, at(circ(.2))


def dashes(w, h, r, x, y, n, t):
    """The outline of a round rectangle in `n` dashes."""
    ring = rr(w, h, r, x, y).exterior
    step, start = ring.length / n, ring.project(Point(x, y + h / 2))
    for i in range(n):
        pts = [ring.interpolate((start + (i - .29 + .58 * j / 12) * step) % ring.length) for j in range(13)]
        yield LineString(pts).buffer(t / 2, cap_style="flat").buffer(-.06).buffer(.06)


@icon("snipping")
def _():
    # Scissors that cut along the dashes.
    tile("#ffffff")
    halves, pivot = scissors(.74, 1.05, -.95, 45)
    around = union(*(q for half in halves for q in half)).buffer(.32)
    for d in dashes(5.2, 4.6, .9, -.35, .55, 18, .44):
        left = d - around
        for g in getattr(left, "geoms", [left]):
            if g.area > .12:
                sign(soften(g, .05) if g.area > .2 else g, satin("#a9aebb"), 0, "Tratto")
    for i, (blade, handle) in enumerate(halves):
        sign(blade, satin("#6b6d76" if i else "#8d8f99"), .04 + .1 * i, "Lama")
        sign(handle, satin("#ff5f86"), .06 + .1 * i, "Manico")
    sign(pivot, white(), .3, "Perno")


@icon("paint")
def _():
    # A brush that draws a loop.
    tile("#ffffff")
    red = satin("#ff6459")
    loop = bez((-3.0, -1.5), (-1.2, -1.6), (-.2, .4), (-.6, 1.6), 40) + bez((-.6, 1.6), (-.95, 2.5), (-2.1, 2.2), (-2.1, .8), 40)[1:]
    loop += bez((-2.1, .8), (-2.1, -1.0), (-1.5, -2.5), (.25, -2.0), 40)[1:]
    sign(line(loop, .7), red, 0, "Tratto")

    def at(q):
        return move(rot(scale(q, .88), -40), .2, -2.0)
    handle = bez((-.34, 2.5), (-.5, 3.9), (-.36, 6.1), (0, 6.1)) + bez((0, 6.1), (.36, 6.1), (.5, 3.9), (.34, 2.5))[1:]
    tip = bez((-.49, 1.75), (-1.05, .9), (-.6, .35), (0, -.25)) + bez((0, -.25), (.6, .35), (1.05, .9), (.49, 1.75))
    sign(at(Polygon(handle)), satin("#ffc64d", "#ffa52e", (3, 0)), .1, "Manico")
    sign(at(rr(.98, .95, .12, 0, 2.15)), satin("#c3cad8"), .14, "Ghiera")
    sign(at(soften(Polygon(tip), .07)), red, .1, "Setole")


@icon("recorder")
def _():
    # A voice being recorded; the red line is now.
    tile("#5b5c62", "#2f3035")
    for i, h in enumerate((1.0, 2.3, 1.5, 3.6, 2.2)):
        sign(rr(.5, h, .25, -3.2 + i * .8, 0), white(), 0, "Voce")
    for i in range(3):
        sign(circ(.25, 1.6 + i * .8, 0), satin("#8b8d97"), 0, "Silenzio")
    sign(union(line([(.85, -2.5), (.85, 2.4)], .32), circ(.5, .85, 2.6)), satin("#ff5a55"), .06, "Adesso")


@icon("emoji")
def _():
    # The tile is the face.
    tile("#ffe45e", "#ffc02e")
    brown = satin("#7a4a12")
    for x in (-1.35, 1.35):
        sign(rr(.95, 1.55, .475, x, 1.25), brown, 0, "Occhio")
    m = Polygon(arc_pts(2.45, 180, 360, 0, -.45)).buffer(-.3, join_style="mitre").buffer(.3)
    sign(m, brown, 0, "Bocca")
    sign(m.buffer(-.22) & circ(1.35, 0, -3.2), satin("#ff6f66"), .1, "Lingua")


# ---------------------------------------------------------------- system


@icon("search")
def _():
    tile("#c48dff", "#8d4dff")
    x, y, d = -.6, .6, math.sqrt(.5)
    sign(circ(2.0, x, y), satin("#d9b8ff"), -.06, "Lente")
    sign(union(circ(2.4, x, y) - circ(1.65, x, y), line([(x + 2.2 * d, y - 2.2 * d), (2.65, -2.65)], .98)), white(), 0, "Lente")


@icon("apps")
def _():
    # The shapes of the Just logo, in colour.
    tile("#ffffff")
    g, a = 1.42, 2.5
    q = Polygon([(-a / 2, -a / 2), (a / 2, -a / 2), (a / 2, a / 2)] + arc_pts(a, 90, 180, a / 2, -a / 2))
    sign(move(soften(q, .28), -g, g), satin("#4f8dff"), 0, "App")
    sign(rr(a, a, .5, g, g), satin("#3ecf72"), 0, "App")
    sign(rr(a, a, .5, -g, -g), satin("#a866ff"), 0, "App")
    sign(circ(a / 2, g, -g), satin("#ff7a33"), 0, "App")


@icon("games")
def _():
    # The tile is the gamepad.
    tile("#ff93c4", "#f5529a")
    sign(soften(union(rr(3.1, 1.08, .3, -1.6, .15), rr(1.08, 3.1, .3, -1.6, .15)), .1), white(), 0, "Croce")
    sign(circ(.78, 1.35, -.75), white(), 0, "Tasto")
    sign(circ(.78, 2.55, 1.0), satin("#ffe45e"), 0, "Tasto")


@icon("window")
def _():
    # The tile is the window.
    tile("#74a8ff", "#5a8dfb")
    part(box(-FAR, -FAR, FAR, 1.75), white(), .04, "Contenuto")
    for i in range(3):
        sign(circ(.38, -2.3 + i * 1.15, 2.85), white(), 0, "Tasto")
    sign(rr(4.6, .7, .35, -.35, .25), satin("#c9d6ee"), .04, "Riga")
    sign(rr(3.0, .7, .35, -1.15, -1.25), satin("#c9d6ee"), .04, "Riga")


@icon("screenshot")
def _():
    tile("#ffffff")
    for a in range(4):
        c = line([(1.15, 2.65)] + arc_pts(1.1, 90, 0, 1.55, 1.55, 24) + [(2.65, 1.15)], .72)
        sign(rot(c, a * 90), ink(), 0, "Angolo")
    sign(circ(1.15), satin("#4f9dff"), 0, "Scatto")


@icon("archive")
def _():
    # The tile is the box.
    tile("#e9b06d", "#d48f48")
    part(box(-FAR, 1.35, FAR, FAR), satin("#ffd9a0", "#fbc781", (4.2, 1.3)), .1, "Coperchio")
    sign(rr(3.0, 1.0, .5, 0, -.35), satin("#fff4e2"), 0, "Maniglia")


@icon("computer")
def _():
    tile("#aab6cc", "#7886a3")
    sign(rr(6.1, 4.3, .75, 0, .75), white(), 0, "Schermo")
    sign(rr(5.0, 3.2, .35, 0, .75), satin("#66bdff", "#4a7dff", (2.4, -.9)), .1, "Immagine")
    sign(rr(3.0, .78, .39, 0, -2.45), white(), 0, "Piede")


@icon("usb")
def _():
    # The USB trident.
    tile("#6fdde2", "#27a9c4")
    w = .56
    s = union(line([(0, -2.3), (0, 2.2)], w), circ(.82, 0, -2.6),
              Polygon([(-.95, 1.95), (.95, 1.95), (0, 3.6)]).buffer(-.12, join_style="mitre").buffer(.18),
              line([(0, -1.35), (-1.7, -.2), (-1.7, .7)], w), circ(.62, -1.7, .95),
              line([(0, -.75), (1.7, .4), (1.7, 1.2)], w), rr(1.15, 1.15, .18, 1.7, 1.6))
    sign(soften(s, .05), white(), 0, "Tridente")


@icon("wifi")
def _():
    tile("#66c9ff", "#3a8dff")

    def fan(r0, r1):
        return soften((circ(r1, 0, -2.5) - circ(r0, 0, -2.5)) & Polygon([(0, -2.5), (-9, 6.5), (9, 6.5)]), .3)
    sign(fan(4.05, 5.2), white(), 0, "Onda")
    sign(fan(2.1, 3.25), white(), 0, "Onda")
    sign(circ(.82, 0, -2.05), white(), 0, "Punto")


@icon("lock")
def _():
    tile("#ffcb62", "#ff9d2e")
    pts = [(-1.4, 0), (-1.4, 1.35)] + arc_pts(1.4, 180, 0, 0, 1.35) + [(1.4, 0)]
    sign(line(pts, .82), satin("#ffeccb"), -.04, "Arco")
    sign(rr(4.9, 3.7, .95, 0, -1.2), white(), .04, "Corpo")
    sign(rr(.78, 1.5, .39, 0, -1.2), satin("#ffab3d"), .16, "Toppa")


@icon("user")
def _():
    tile("#6be6d3", "#25b8aa")
    sign(circ(1.6, 0, 1.05), white(), 0, "Testa")
    part(circ(3.25, 0, -4.35), white(), .02, "Spalle")


@icon("keyboard")
def _():
    tile("#aab0bd", "#7f8694")
    for r in range(2):
        for i in range(3):
            sign(rr(1.65, 1.5, .45, (i - 1) * 2.12, 1.95 - r * 1.95), white(), 0, "Tasto")
    sign(rr(5.89, 1.5, .45, 0, -1.95), white(), 0, "Barra")


@icon("help")
def _():
    tile("#66d6f2", "#2ea0e6")
    q = arc_pts(1.55, 170, -35, 0, 1.45) + bez((1.27, .56), (.75, -.1), (0, -.15), (0, -1.0), 16)
    sign(line(q, 1.12), white(), 0, "Punto interrogativo")
    sign(circ(.7, 0, -2.75), white(), 0, "Punto")


@icon("power")
def _():
    tile("#ff8a80", "#f6485a")
    sign(arc(2.4, 130, 410, 1.0, 0, -.3), white(), 0, "Anello")
    sign(line([(0, 2.6), (0, .3)], 1.0), white(), 0, "Tratto")


@icon("refresh")
def _():
    # Two arrows that chase each other.
    tile("#74e79b", "#2bbd62")
    r = 2.25
    for k in (0, 180):
        a = math.radians(40)
        head = Polygon([(-1.2, 0), (1.2, 0), (0, 1.75)]).buffer(-.18, join_style="mitre").buffer(.2)
        head = move(rot(head, 40 + 180 - 14), r * math.cos(a), r * math.sin(a))
        s = union(arc(r, 160, 40, .95), head)
        sign(rot(soften(s, .06), k), white(), 0, "Freccia")


# --------------------------------------------------------------- folders


def folder():
    """The folder of the File app, in blue, on its own."""
    x, top, bot = 4.23, 3.3, -3.4
    back = Polygon([(-x, bot + .9), (-x, top), (-1.35, top)] + bez((-1.35, top), (-.55, top), (-.55, top - .95), (.3, top - .95), 16) + [(x, top - .95), (x, bot + .9)])
    solid(back.buffer(-.6, join_style="mitre").buffer(.6, quad_segs=24), -1.0, 1.0, satin("#4a92fb", "#3a7df5"), EDGE, "Dietro")
    solid(rr(2 * x, 4.75, .85, 0, bot + 2.375), -1.0, 1.08, satin("#86ccff", "#58a4ff", (1.4, bot)), EDGE, "Davanti")


def on_folder(name):
    def add(f):
        def draw():
            folder()
            sign(move(f(), 0, -1.02), satin("#f2fbff"), .07)
        ICONS[name] = draw
        return draw
    return add


icon("folder")(folder)


@on_folder("folder-home")
def _():
    s = Polygon([(-1.75, .15), (0, 1.75), (1.75, .15), (1.35, .15), (1.35, -1.5), (-1.35, -1.5), (-1.35, .15)])
    return soften(union(s.buffer(.06), s), .16) - rr(.85, 1.7, .3, 0, -1.4)


@on_folder("folder-desktop")
def _():
    return union(rr(3.7, 2.2, .45, 0, .4), rr(2.0, .5, .25, 0, -1.3))


@on_folder("folder-documents")
def _():
    return union(rr(3.3, .58, .29, 0, 1.05), rr(3.3, .58, .29, 0, 0), rr(2.0, .58, .29, -.65, -1.05))


@on_folder("folder-downloads")
def _():
    return soften(union(line([(0, 1.35), (0, -.9)], .66), line([(-1.25, -.05), (0, -1.25), (1.25, -.05)], .66)), .04)


@on_folder("folder-pictures")
def _():
    hills = Polygon([(-2.05, -1.35), (-.6, .85), (.35, -.45), (.9, .15), (2.05, -1.35)]).buffer(-.12, join_style="mitre").buffer(.24)
    return union(hills, circ(.46, 1.15, 1.0))


@on_folder("folder-music")
def _():
    return union(*(rr(.56, h, .28, (i - 2) * .92, 0) for i, h in enumerate((1.2, 2.5, 1.7, 3.0, 1.4))))


@on_folder("folder-videos")
def _():
    return Polygon([(-1.05, 1.5), (1.65, 0), (-1.05, -1.5)]).buffer(-.3, join_style="mitre").buffer(.42, quad_segs=20)


# ------------------------------------------------------------ file types


def page():
    """The sheet of the file types, as large as the ones that stay (text,
    PDF, code): 142 x 198 of 256 pixels. Returns its outline."""
    w, h, c = 5.68, 7.92, 1.8
    x, y = w / 2, h / 2
    s = Polygon([(-x, -y), (-x, y), (x - c, y), (x, y - c), (x, -y)]).buffer(-.45, join_style="mitre").buffer(.45, quad_segs=20)
    solid(s, -1.0, 1.0, satin("#ffffff", "#f3f5fa"), .1, "Pagina")
    f = Polygon([(x - c, y - .1), (x - c, y - c), (x - .1, y - c)])
    solid(f.buffer(-.05, join_style="mitre").buffer(.05), -.05, .14, satin("#cdd6e6"), .05, "Piega")
    return s


@icon("file-image")
def _():
    s = page()
    m = satin("#4a8dff")
    a = Polygon([(-FAR, -FAR), (-FAR, -1.9)] + bez((-FAR, -1.9), (-2.6, .5), (-1.4, .2), (.3, -2.0)) + [(FAR, -FAR)])
    b = Polygon([(-2.2, -FAR)] + bez((-2.2, -4.2), (.2, -2.0), (1.2, -2.3), (FAR, .6)) + [(FAR, -FAR)])
    solid(a & s, -1.0, 1.04, satin("#7cc4ff"), .1, "Collina lontana")
    solid(b & s, -1.0, 1.1, m, .1, "Collina vicina")
    sign(circ(.75, -.95, 1.45), satin("#ffc93d"), 0, "Sole")


@icon("file-audio")
def _():
    page()
    for i, h in enumerate((1.3, 3.0, 2.0, 3.6, 1.6)):
        sign(rr(.56, h, .28, (i - 2) * .92, -.95), satin("#ff6fae"), 0, "Onda")


@icon("file-exe")
def _():
    # A window: something that runs.
    page()
    w = rr(3.9, 3.3, .6, 0, -1.05)
    sign(w, satin("#c9d6ee"), 0, "Finestra")
    solid(w & box(-FAR, -.45, FAR, FAR), -.02, .2, satin("#5a8dfb"), .07, "Barra")
    for i in range(3):
        sign(circ(.19, -1.3 + i * .58, .08), white(), .06, "Tasto")


# -------------------------------------------------------- apps in the store


@icon("game-disegno")
def _():
    tile("#ffffff")
    wave = bez((-2.9, -2.55), (-2.1, -1.5), (-1.6, -1.6), (-1.0, -2.45)) + bez((-1.0, -2.45), (-.5, -3.1), (.2, -3.0), (.8, -2.4))[1:] + bez((.8, -2.4), (1.4, -1.8), (2.0, -1.9), (2.9, -2.6))[1:]
    sign(line(wave, .66), satin("#4f8dff"), 0, "Tratto")

    def d(s):
        return move(rot(s, -45), -1.75, -1.0)
    body = Polygon([(-.78, 1.35), (.78, 1.35), (.78, 5.1), (-.78, 5.1)])
    sign(d(soften(union(Polygon([(0, -.12), (.78, 1.4), (-.78, 1.4)]), body), .06)), satin("#ffe0b0"), .1, "Legno")
    sign(d(body & box(-2, 1.35, 2, 4.45)), satin("#ffb52e"), .13, "Matita")
    sign(d(rr(1.56, 1.35, .5, 0, 5.0)), satin("#ff6f66"), .13, "Gomma")
    sign(d(soften(Polygon([(0, -.12), (.3, .5), (-.3, .5)]), .04)), ink(), .13, "Mina")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("names", nargs="*")
    p.add_argument("--size", type=int, default=256)
    p.add_argument("--samples", type=int, default=96)
    p.add_argument("--out", default=os.path.join(HERE, "..", "src", "ticly-sequoia"))
    p.add_argument("--blend")
    a = p.parse_args()
    os.makedirs(a.out, exist_ok=True)
    first = bpy.data.scenes[0]
    # Not Blender's own cube, light and camera.
    for o in list(bpy.data.objects):
        bpy.data.objects.remove(o)
    for name in a.names or ICONS:
        s = scene(name, a.size, a.samples)
        with bpy.context.temp_override(scene=s):
            ICONS[name]()
        if a.samples:
            s.render.filepath = os.path.join(a.out, f"justos-{name}.png")
            bpy.ops.render.render(write_still=True, scene=name)
    if a.blend:
        bpy.data.scenes.remove(first)
        for s in bpy.data.scenes:
            s.cycles.samples = 96
            s.render.filepath = f"//justos-{s.name}.png"
        bpy.ops.wm.save_as_mainfile(filepath=os.path.abspath(a.blend), compress=True)


if __name__ == "__main__":
    main()
