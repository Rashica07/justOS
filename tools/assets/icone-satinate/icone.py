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
    tile("#5b5c62", "#2f3035")
    m = satin("#ffffff", "#e3e7f0", (2, -2))
    for s in (1, -1):
        sign(line([(-1.6 * s, 1.6), (-3.0 * s, 0), (-1.6 * s, -1.6)], .88), m, 0, "Parentesi")
    sign(line([(-.55, -2.25), (.55, 2.25)], .88), satin("#a4a6b0", "#8f919b", (2, -2)), .05, "Barra")


@icon("photos")
def _():
    # Grey mountains as wide as the tile, an orange sun.
    def peak(*pts):
        return soften(Polygon(pts), .45)
    tile("#ffffff", "#f1f3f7")
    sign(circ(1.05, 1.35, 1.55), satin("#ff9a45", "#ff7a2b", (2.6, .5)), 0, "Sole")
    part(peak((-8, -9), (-8, -3.4), (-1.45, 1.75), (4.2, -4.0), (4.2, -9)), satin("#a9acb7", "#8d909c", (1.6, -4)), .04, "Monte")
    part(peak((-3.6, -9), (-3.2, -5.2), (1.9, -.75), (8, -5.6), (8, -9)), satin("#6d6f79", "#4b4c51", (-.8, -4.2)), .12, "Monte davanti")


@icon("activity")
def _():
    # The graph of the load, as wide as the tile.
    tile("#5b5c62", "#2f3035")
    q = (bez((-6, -1.6), (-4.4, -1.6), (-3.6, -1.3), (-2.6, -.4), 20) + bez((-2.6, -.4), (-1.6, .6), (-1.2, 2.0), (-.5, 1.7), 20)[1:]
         + bez((-.5, 1.7), (.3, 1.3), (.3, -1.4), (1.2, -1.3), 20)[1:] + bez((1.2, -1.3), (2.0, -1.2), (2.4, .9), (6, 2.2), 20)[1:])
    part(Polygon([(-6, -9)] + q + [(6, -9)]), satin("#2f9e63", "#256f49", (1.8, -4.2)), .02, "Area")
    part(line(q, .62), satin("#5bf09a"), .1, "Linea")


@icon("window")
def _():
    # A program without an icon of its own: a plain box.
    tile("#ffffff")
    w, h = 2.75 * math.cos(math.radians(30)), 2.75

    def face(pts, top, bottom):
        sign(soften(Polygon([(x * w, y * h) for x, y in pts]).buffer(-.08), .12), satin(top, bottom, (2, -2.8)), 0, "Faccia")
    face([(0, 1.05), (1, .55), (0, .05), (-1, .55)], "#d3d6df", "#c3c6d0")
    face([(-1, .55), (0, .05), (0, -1.05), (-1, -.55)], "#a9acb7", "#8d909c")
    face([(1, .55), (0, .05), (0, -1.05), (1, -.55)], "#74767f", "#5b5c62")
    label = [(.52, .02), (.8, .16), (.8, -.12), (.52, -.26)]
    sign(soften(Polygon([(x * w, y * h) for x, y in label]), .06), satin("#ff8a35"), .1, "Etichetta")


@icon("camera")
def _():
    # The tile is an instant camera: its lens, the button, the slot.
    tile("#ffffff", "#eceff5")
    y = .85
    sign(circ(2.0, 0, y), satin("#6d6f79", "#4b4c51", (2.9, -1.2)), .06, "Ghiera")
    sign(circ(1.56, 0, y), satin("#3a3b41", "#232429", (y + 2, y - 2)), .14, "Obiettivo")
    sign(circ(1.0, 0, y), satin("#5f9dff", "#3358d8", (y + 1, y - 1)), .22, "Vetro")
    sign(circ(.3, -.4, y + .4), white(), .30, "Riflesso")
    sign(circ(.42, 2.8, 2.75), satin("#ff8a35"), 0, "Pulsante")
    sign(rr(5.0, .62, .31, 0, -2.6), ink(), 0, "Fessura")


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
    # The tile is the keyboard, one key pressed.
    tile("#5b5c62", "#2f3035")
    key, step = 1.22, 1.42
    m = satin("#ffffff", "#e3e7f0", (2, -2))
    for r in range(2):
        for i in range(5):
            pressed = (r, i) == (0, 3)
            sign(rr(key, key, .284, (i - 2) * step, (1 - r) * step), satin("#4f8dff") if pressed else m, 0, "Tasto")
    for x in (-2, 2):
        sign(rr(key, key, .284, x * step, -step), m, 0, "Tasto")
    sign(rr(3 * step - .2, key, .284, 0, -step), m, 0, "Barra")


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
    """The classic folder: its tab behind, a plain front."""
    x, top, low = 4.2, 3.45, -3.0
    back = Polygon([(-x, low), (-x, top), (-1.8, top)] + bez((-1.8, top), (-1.25, top), (-1.15, top - .75), (-.55, top - .75)) + [(x, top - .75), (x, low)])
    solid(back.buffer(-.5, join_style="mitre").buffer(.5, quad_segs=24), -1.0, 1.0, satin("#3f9df2", "#2f86e6"), .12, "Dietro")
    solid(rr(2 * x, 5.55, .5, 0, -.675), -1.0, 1.14, satin("#7ccaff", "#4ba3f7", (2.1, -3.45)), .12, "Davanti")


def on_folder(name):
    """A folder with a white symbol on its front."""
    def add(f):
        def draw():
            folder()
            sign(move(f(), 0, -.7), white(), .13)
        ICONS[name] = draw
        return draw
    return add


icon("folder")(folder)


@on_folder("folder-home")
def _():
    house = Polygon([(-2.0, .2), (0, 1.95), (2.0, .2), (1.45, .2), (1.45, -1.6), (-1.45, -1.6), (-1.45, .2)])
    return soften(house.buffer(.06), .16) - rr(.95, 1.9, .3, 0, -1.35)


@on_folder("folder-desktop")
def _():
    screen = rr(4.1, 2.75, .5, 0, .5) - rr(3.2, 1.85, .2, 0, .5)
    return union(screen, rr(.9, .8, .05, 0, -1.1), rr(2.2, .5, .25, 0, -1.5))


@on_folder("folder-documents")
def _():
    sheet = Polygon([(-1.4, -1.8), (-1.4, 1.8), (.45, 1.8), (1.4, .85), (1.4, -1.8)]).buffer(-.3, join_style="mitre").buffer(.3)
    return sheet - union(*(rr(w, .3, .15, -.8 + w / 2, .55 - i * .7) for i, w in enumerate((1.6, 1.6, 1.0))))


@on_folder("folder-downloads")
def _():
    return soften(union(line([(0, 1.6), (0, -1.15)], .72), line([(-1.35, -.1), (0, -1.45), (1.35, -.1)], .72)), .04)


@on_folder("folder-pictures")
def _():
    hills = Polygon([(-2.35, -1.45), (-.7, 1.05), (.4, -.45), (1.05, .25), (2.35, -1.45)]).buffer(-.14, join_style="mitre").buffer(.28)
    return union(hills, circ(.52, 1.35, 1.2))


@on_folder("folder-music")
def _():
    head = rot(affinity.scale(circ(.68), 1.15, .86), 20)
    beam = Polygon([(-.82, .85), (1.75, 1.25), (1.75, 2.0), (-.82, 1.6)])
    return soften(union(move(head, -1.3, -1.35), move(head, 1.27, -.95), box(-.82, -1.35, -.42, 1.3), box(1.35, -.95, 1.75, 1.7), beam), .06)


@on_folder("folder-videos")
def _():
    return Polygon([(-1.3, 1.75), (1.85, 0), (-1.3, -1.75)]).buffer(-.35, join_style="mitre").buffer(.5, quad_segs=20)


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


icon("file")(page)


@icon("file-text")
def _():
    page()
    for i, w in enumerate((3.7, 3.7, 3.7, 2.2)):
        sign(rr(w, .52, .26, w / 2 - 1.85, 1.0 - i * 1.15), satin("#a9acb7"), 0, "Riga")


@icon("file-pdf")
def _():
    page()
    sign(text("PDF", 1.5, 0, -.8), satin("#ff6459", "#f0483e", (0, -1.6)), 0, "PDF")


@icon("file-image")
def _():
    # The mountains and the sun of Photos.
    s = page()
    a = soften(Polygon([(-8, -9), (-8, -4.3), (-1.0, .55), (3.6, -4.2), (3.6, -9)]), .35)
    b = soften(Polygon([(-3.4, -9), (-3.0, -5.0), (1.45, -1.5), (8, -6.3), (8, -9)]), .35)
    solid(a & s, -1.0, 1.05, satin("#a9acb7", "#8d909c", (.6, -4)), .1, "Monte")
    solid(b & s, -1.0, 1.12, satin("#6d6f79", "#4b4c51", (-1.5, -4)), .1, "Monte davanti")
    sign(circ(.72, 1.05, .75), satin("#ff9a45", "#ff7a2b", (1.5, 0)), 0, "Sole")


@icon("file-audio")
def _():
    # The wave of Music.
    page()
    for i, h in enumerate((1.2, 2.7, 4.0, 2.2, 1.2)):
        sign(rr(.56, h, .28, (i - 2) * .92, -.8), satin("#a574ff", "#7d52f5", (1.2, -2.8)), 0, "Onda")


@icon("file-archive")
def _():
    # A zip down the middle, half open.
    page()
    for i in range(6):
        sign(rr(.62, .4, .12, -.31 if i % 2 else .31, 3.35 - i * .56), satin("#8d909c"), 0, "Dente")
    pull = rr(1.5, 2.3, .5, 0, -1.25) - rr(.62, .95, .25, 0, -1.6)
    sign(pull, satin("#ffb84a", "#ff9a2e", (0, -2.4)), .04, "Cursore")


@icon("file-code")
def _():
    # The sign of justScript's programs.
    page()
    for k in (1, -1):
        sign(line([(-1.0 * k, .25), (-1.95 * k, -.8), (-1.0 * k, -1.85)], .58), ink(), 0, "Parentesi")
    sign(line([(-.35, -2.25), (.35, .65)], .58), satin("#a4a6b0"), .05, "Barra")


@icon("file-exe")
def _():
    # A window: something that runs.
    page()
    w = rr(4.1, 3.3, .55, 0, -.9)
    sign(w, satin("#d3d6df", "#c3c6d0", (.7, -2.5)), 0, "Finestra")
    solid(w & box(-FAR, -.2, FAR, FAR), -.02, .2, ink(), .07, "Barra")
    for i, c in enumerate(("#ff8a35", "#c9ccd5", "#c9ccd5")):
        sign(circ(.19, -1.45 + i * .58, .28), satin(c), .14, "Tasto")


@icon("file-deb")
def _():
    # A package.
    page()
    w, h = 2.05 * math.cos(math.radians(30)), 2.05
    for pts, top, bottom in (([(0, 1.05), (1, .55), (0, .05), (-1, .55)], "#ffd79a", "#ffcd85"),
                             ([(-1, .55), (0, .05), (0, -1.05), (-1, -.55)], "#f2ab55", "#e79a40"),
                             ([(1, .55), (0, .05), (0, -1.05), (1, -.55)], "#cf8232", "#bd7226")):
        q = Polygon([(x * w, y * h - .8) for x, y in pts])
        sign(soften(q.buffer(-.06), .1), satin(top, bottom, (1, -3)), 0, "Faccia")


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
