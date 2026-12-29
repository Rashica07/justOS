"""The workshop of justOS's satin icons: flat shapes in low relief, materials, lights and camera,
in Blender (the `bpy` module, or Blender's own Python with shapely added).

Units: the picture is 10.44 wide, a tile 8.46, its face at z = 0; x goes
right, y up, z towards the camera, which looks straight down the z axis.
Flat shapes are shapely polygons; `solid` gives them a thickness and round
edges as a Blender curve, so they stay editable in the .blend file.
"""
import math
import os

import bpy
from mathutils import Vector
from shapely import affinity
from shapely.geometry import LineString, Point, Polygon, box
from shapely.ops import unary_union

PICTURE = 10.44
TILE = 8.46

# ---------------------------------------------------------------- shapes


def rr(w, h, r, x=0, y=0):
    """A rectangle with round corners, centred on (x, y)."""
    r = min(r, w / 2 - 1e-3, h / 2 - 1e-3)
    return box(x - w / 2 + r, y - h / 2 + r, x + w / 2 - r, y + h / 2 - r).buffer(r, quad_segs=24)


def circ(r, x=0, y=0):
    return Point(x, y).buffer(r, quad_segs=48)


def line(pts, w):
    """A stroke with round ends and joins."""
    return LineString(pts).buffer(w / 2, quad_segs=20)


def arc_pts(r, a0, a1, x=0, y=0, n=72):
    return [(x + r * math.cos(math.radians(a0 + (a1 - a0) * i / n)), y + r * math.sin(math.radians(a0 + (a1 - a0) * i / n))) for i in range(n + 1)]


def arc(r, a0, a1, w, x=0, y=0):
    return line(arc_pts(r, a0, a1, x, y), w)


def soften(shape, r):
    """Rounds every corner, outer and inner, with radius `r`."""
    return shape.buffer(-r, quad_segs=20).buffer(2 * r, quad_segs=20).buffer(-r, quad_segs=20)


def poly(pts, r=0.0):
    p = Polygon(pts)
    return p.buffer(-r, join_style="mitre").buffer(r, quad_segs=20) if r else p


def bez(p0, p1, p2, p3, n=24):
    out = []
    for i in range(n + 1):
        t = i / n
        u = 1 - t
        out.append(tuple(u**3 * a + 3 * u * u * t * b + 3 * u * t * t * c + t**3 * d for a, b, c, d in zip(p0, p1, p2, p3)))
    return out


def union(*s):
    return unary_union(s)


def rot(s, a, at=(0, 0)):
    return affinity.rotate(s, a, origin=at)


def move(s, x, y):
    return affinity.translate(s, x, y)


def scale(s, k, at=(0, 0)):
    return affinity.scale(s, k, k, origin=at)


FONTS = {}


def text(s, h, x, y, weight=800):
    """Text in Allo, justOS's font: capitals `h` tall, centred on (x, y)."""
    from fontTools.pens.recordingPen import DecomposingRecordingPen
    from fontTools.ttLib import TTFont
    from fontTools.varLib.instancer import instantiateVariableFont
    if weight not in FONTS:
        file = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "fonts", "Allo.ttf")
        FONTS[weight] = instantiateVariableFont(TTFont(file), {"wght": weight, "opsz": 32})
    glyphs, names = FONTS[weight].getGlyphSet(), FONTS[weight].getBestCmap()
    left, out = 0, Polygon()
    for ch in s:
        pen = DecomposingRecordingPen(glyphs)
        glyphs[names[ord(ch)]].draw(pen)
        pts = []
        for op, a in pen.value:
            if op == "moveTo":
                pts = [a[0]]
            elif op == "lineTo":
                pts.append(a[0])
            elif op == "qCurveTo":
                on = pts[-1]
                for i, c in enumerate(a[:-1]):
                    e = a[-1] if i == len(a) - 2 else ((c[0] + a[i + 1][0]) / 2, (c[1] + a[i + 1][1]) / 2)
                    for j in range(1, 11):
                        t = j / 10
                        pts.append(tuple((1 - t) ** 2 * p + 2 * t * (1 - t) * q + t * t * r for p, q, r in zip(on, c, e)))
                    on = e
            elif op == "closePath":
                out = out.symmetric_difference(move(Polygon(pts).buffer(0), left, 0))
        left += glyphs[names[ord(ch)]].width
    x0, y0, x1, y1 = out.bounds
    k = h / (y1 - y0)
    return move(affinity.scale(move(out, -(x0 + x1) / 2, -(y0 + y1) / 2), k, k, origin=(0, 0)), x, y)


def squircle(side):
    """The tile's outline: corners of continuous curvature, as wide on the
    diagonal as a circle of radius 215 on a tile of 824."""
    r = side * 215 / 824
    e, n = r * 1.45, 3.07
    m = side / 2 - e
    q = []
    for i in range(49):
        t = math.pi / 2 * i / 48
        q.append((m + e * math.cos(t) ** (2 / n) if i < 48 else m, m + e * math.sin(t) ** (2 / n)))
    pts = []
    for k in range(4):
        c, s = [(1, 0), (0, 1), (-1, 0), (0, -1)][k]
        pts += [(x * c - y * s, x * s + y * c) for x, y in q]
    return Polygon(pts)


# ------------------------------------------------------------- materials


def rgb(hexa):
    v = [int(hexa[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    return tuple(c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in v) + (1.0,)


def material(name, color, bottom=None, span=(4.2, -4.2), **inputs):
    """A Principled material, reused when it is the same. With `bottom` the
    colour goes from `color` at height span[0] to `bottom` at span[1]."""
    key = f"{name} {color}" + (f" {bottom} {span[0]:.1f} {span[1]:.1f}" if bottom else "")
    if key in bpy.data.materials:
        return bpy.data.materials[key]
    m = bpy.data.materials.new(key)
    m.use_nodes = True
    nt = m.node_tree
    p = nt.nodes["Principled BSDF"]
    p.inputs["Base Color"].default_value = rgb(color)
    for k, v in inputs.items():
        p.inputs[k.replace("_", " ")].default_value = v
    m.diffuse_color = rgb(color)
    if bottom:
        geo = nt.nodes.new("ShaderNodeNewGeometry")
        sep = nt.nodes.new("ShaderNodeSeparateXYZ")
        rng = nt.nodes.new("ShaderNodeMapRange")
        ramp = nt.nodes.new("ShaderNodeValToRGB")
        for i, n in enumerate((geo, sep, rng, ramp)):
            n.location = (-1100 + i * 230, 200)
        rng.inputs["From Min"].default_value = span[1]
        rng.inputs["From Max"].default_value = span[0]
        ramp.color_ramp.elements[0].color = rgb(bottom)
        ramp.color_ramp.elements[1].color = rgb(color)
        nt.links.new(geo.outputs["Position"], sep.inputs[0])
        nt.links.new(sep.outputs["Y"], rng.inputs["Value"])
        nt.links.new(rng.outputs[0], ramp.inputs[0])
        nt.links.new(ramp.outputs[0], p.inputs["Base Color"])
    return m


def satin(color, bottom=None, span=(4.2, -4.2)):
    """Satin plastic, justOS's own material: it alone gives the relief."""
    return material("Plastica satinata", color, bottom, span, Roughness=0.5, Specular_IOR_Level=0.35)


# --------------------------------------------------------------- objects


def put(name, data, mat):
    o = bpy.data.objects.new(name, data)
    data.materials.append(mat)
    bpy.context.scene.collection.objects.link(o)
    return o


def solid(shape, z, h, mat, bevel=None, name="Forma"):
    """`shape` raised from height `z` to `z + h`, its edges rounded by
    `bevel` (as much as fits, if not given)."""
    bevel = min(h / 2, 0.16 if bevel is None else bevel)
    # An outline moves in by `bevel` at its top: corners tighter than that
    # would fold over themselves, so they are opened first; a shape too thin
    # for the bevel gets a smaller one.
    for _ in range(12):
        opened = shape.buffer(-bevel * 1.12, quad_segs=20).buffer(bevel * 1.12, quad_segs=20)
        if opened.area > shape.area * 0.985:
            break
        bevel *= 0.8
    shape = opened
    c = bpy.data.curves.new(name, "CURVE")
    c.dimensions = "2D"
    c.fill_mode = "BOTH"
    c.extrude = h / 2 - bevel
    c.bevel_depth = bevel
    c.bevel_resolution = 8
    c.offset = -bevel
    for p in getattr(shape, "geoms", [shape]):
        p = p.simplify(0.0015)
        for ring in (p.exterior, *p.interiors):
            pts = list(ring.coords)[:-1]
            s = c.splines.new("POLY")
            s.points.add(len(pts) - 1)
            s.points.foreach_set("co", [v for x, y in pts for v in (x, y, 0, 1)])
            s.use_cyclic_u = True
    o = put(name, c, mat)
    o.location.z = z + h / 2
    return o


EDGE = 0.17


def tile(top, bottom=None):
    return solid(squircle(TILE), -1.0, 1.0, satin(top, bottom), EDGE, "Tessera")


def part(shape, mat, up=0.0, name="Parte"):
    """A part of the tile itself: `shape`, cut to the tile's outline and as
    thick as the tile (and `up` more), in another colour."""
    return solid(shape & squircle(TILE), -1.0, 1.02 + up, mat, EDGE, name)


def cut_part(shape, mat, up=0.0, name="Parte"):
    """Like `part`, for a thin layer that runs off the tile: where it meets
    the tile's edge its corners stay sharp, instead of being rounded short of
    it. The two solids are cut as meshes, so it is not an editable curve."""
    def mesh(o):
        m = bpy.data.objects.new(o.name, bpy.data.meshes.new_from_object(o))
        bpy.context.scene.collection.objects.link(m)
        m.location = o.location
        bpy.data.objects.remove(o)
        return m
    o = mesh(solid(shape, -1.0, 1.02 + up, mat, .03, name))
    outline = mesh(solid(squircle(TILE), -1.001, 1.022 + up, mat, EDGE, name + " (bordo)"))
    outline.hide_render = True
    cut = o.modifiers.new("Bordo", "BOOLEAN")
    cut.operation, cut.solver, cut.object = "INTERSECT", "EXACT", outline
    return o


def sign(shape, mat, up=0.0, name="Simbolo"):
    """A flat symbol on the tile, in low relief."""
    return solid(shape, -0.02 + up, 0.16, mat, 0.075, name)


# ----------------------------------------------------------------- scene


def light(name, at, size, power, color=(1, 1, 1)):
    if name not in bpy.data.objects:
        d = bpy.data.lights.new(name, "AREA")
        d.shape = "DISK"
        d.size, d.energy, d.color = size, power, color
        o = bpy.data.objects.new(name, d)
        o.location = at
        o.rotation_euler = (-Vector(at)).to_track_quat("-Z", "Y").to_euler()
    bpy.context.scene.collection.objects.link(bpy.data.objects[name])
    return bpy.data.objects[name]


def world():
    """The room the icons reflect: bright above, darker below."""
    if "Studio" in bpy.data.worlds:
        return bpy.data.worlds["Studio"]
    w = bpy.data.worlds.new("Studio")
    w.use_nodes = True
    nt = w.node_tree
    co = nt.nodes.new("ShaderNodeTexCoord")
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    ramp = nt.nodes.new("ShaderNodeValToRGB")
    add = nt.nodes.new("ShaderNodeMapRange")
    add.inputs["From Min"].default_value = -1
    e = ramp.color_ramp.elements
    e[0].color, e[1].color = (0.22, 0.23, 0.27, 1), (1.0, 1.0, 1.0, 1)
    e[0].position, e[1].position = 0.2, 0.56
    nt.links.new(co.outputs["Generated"], sep.inputs[0])
    nt.links.new(sep.outputs["Y"], add.inputs["Value"])
    nt.links.new(add.outputs[0], ramp.inputs[0])
    nt.links.new(ramp.outputs[0], nt.nodes["Background"].inputs[0])
    nt.nodes["Background"].inputs[1].default_value = 0.85
    return w


def scene(name, size, samples):
    s = bpy.data.scenes.new(name)
    bpy.context.window.scene = s if bpy.context.window else s
    s.world = world()
    s.render.engine = "CYCLES"
    s.cycles.samples = samples
    s.cycles.use_denoising = True
    s.cycles.max_bounces = 6
    s.render.film_transparent = True
    s.render.resolution_x = s.render.resolution_y = size
    s.render.image_settings.file_format = "PNG"
    s.render.image_settings.color_mode = "RGBA"
    s.view_settings.view_transform = "Standard"
    if "Camera" not in bpy.data.objects:
        d = bpy.data.cameras.new("Camera")
        d.type, d.ortho_scale = "ORTHO", PICTURE
        o = bpy.data.objects.new("Camera", d)
        o.location.z = 30
    s.collection.objects.link(bpy.data.objects["Camera"])
    s.camera = bpy.data.objects["Camera"]
    light("Luce principale", (-2.5, 9, 12), 7, 470)
    # Seen in flat faces it would wash out metal and shiny plastic.
    light("Luce frontale", (0, 1, 16), 14, 1010).visible_glossy = False
    return s
