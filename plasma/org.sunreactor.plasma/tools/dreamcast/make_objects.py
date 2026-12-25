"""The weather objects of the Dreamcast skin, built like the console menu's own models: thick
flat shapes with a bright face and a darker rim, few corners, soft light, no gloss.

    blender -b -P tools/dreamcast/make_objects.py -- KDE2027 OUT [name,name]

The question mark is the menu's own model (KDE2027/firmware/models.json, read only).
Renders one untrimmed PNG each; fit_objects.py trims them to one size and margin.
"""
import bpy, math, sys, json, pathlib
from mathutils import Euler, Vector

args = sys.argv[sys.argv.index("--") + 1:]
SRC, OUT = pathlib.Path(args[0]), pathlib.Path(args[1])
SIZE = 640
rad = math.radians

def lin(h):
    c = [int(h[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    return tuple(x / 12.92 if x <= .04045 else ((x + .055) / 1.055) ** 2.4 for x in c) + (1,)

def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    s = bpy.context.scene
    s.render.engine = "CYCLES"; s.cycles.device = "CPU"; s.cycles.samples = 24; s.cycles.use_denoising = True
    s.render.threads_mode = "FIXED"; s.render.threads = 2
    s.render.resolution_x = s.render.resolution_y = SIZE
    s.render.film_transparent = True; s.render.image_settings.color_mode = "RGBA"
    s.view_settings.view_transform = "Standard"
    w = bpy.data.worlds.new("w"); s.world = w; w.use_nodes = True
    b = w.node_tree.nodes["Background"]; b.inputs[0].default_value = (.86, .9, 1, 1); b.inputs[1].default_value = .72
    l = bpy.data.lights.new("s", "SUN"); l.energy = 1.7; l.color = (1, .97, .92); l.angle = .5
    o = bpy.data.objects.new("s", l); o.rotation_euler = (rad(48), rad(-26), 0); bpy.context.collection.objects.link(o)
    c = bpy.data.cameras.new("c"); c.lens = 120
    o = bpy.data.objects.new("c", c); o.location = (0, -12, 0); o.rotation_euler = (rad(90), 0, 0)
    bpy.context.collection.objects.link(o); s.camera = o
    root = bpy.data.objects.new("root", None); bpy.context.collection.objects.link(root)
    return root

def paint(face, rim):
    """The face looks along +Z of the shape, everything turned away from it takes the rim's colour."""
    m = bpy.data.materials.new("m"); m.use_nodes = True; t = m.node_tree
    p = t.nodes["Principled BSDF"]; p.inputs["Roughness"].default_value = .75
    p.inputs["Specular IOR Level"].default_value = .12
    g = t.nodes.new("ShaderNodeNewGeometry"); v = t.nodes.new("ShaderNodeVectorTransform")
    v.vector_type = "NORMAL"; v.convert_from = "WORLD"; v.convert_to = "OBJECT"
    x = t.nodes.new("ShaderNodeSeparateXYZ"); r = t.nodes.new("ShaderNodeValToRGB")
    e = r.color_ramp.elements; e[0].position = .55; e[0].color = lin(rim); e[1].position = .92; e[1].color = lin(face)
    t.links.new(g.outputs["Normal"], v.inputs[0]); t.links.new(v.outputs[0], x.inputs[0])
    t.links.new(x.outputs[2], r.inputs[0]); t.links.new(r.outputs[0], p.inputs["Base Color"])
    return m

def slab(root, loops, mat, depth=.16, bevel=.09, z=0.0, inset=True):
    """A flat outline made thick, its edge rounded in three steps."""
    c = bpy.data.curves.new("c", "CURVE"); c.dimensions = "2D"; c.fill_mode = "BOTH"
    c.extrude = depth; c.bevel_depth = bevel; c.bevel_resolution = 3; c.offset = -bevel if inset else 0
    for pts in loops:
        s = c.splines.new("POLY"); s.points.add(len(pts) - 1); s.use_cyclic_u = True
        for q, (x, y) in zip(s.points, pts): q.co = (x, y, 0, 1)
    o = bpy.data.objects.new("o", c); o.data.materials.append(mat); o.parent = root; o.location.z = z
    bpy.context.collection.objects.link(o); return o

def tube(root, pts, r, mat, z=0.0):
    """One bent bar with round ends: a single curve, so it has no seams."""
    c = bpy.data.curves.new("t", "CURVE"); c.dimensions = "3D"; c.bevel_depth = r; c.bevel_resolution = 6
    s = c.splines.new("POLY"); s.points.add(len(pts) - 1)
    for q, (x, y) in zip(s.points, pts): q.co = (x, y, 0, 1)
    o = bpy.data.objects.new("t", c); o.data.materials.append(mat); o.parent = root; o.location.z = z
    bpy.context.collection.objects.link(o)
    for x, y in (pts[0], pts[-1]):
        bpy.ops.mesh.primitive_uv_sphere_add(segments=28, ring_count=14, radius=r)
        b = bpy.context.object; b.data.materials.append(mat); b.parent = root; b.location = (x, y, z)
        bpy.ops.object.shade_smooth()

def arc(cx, cy, r, a0, a1, n):
    return [(cx + r * math.cos(rad(a0 + (a1 - a0) * i / n)), cy + r * math.sin(rad(a0 + (a1 - a0) * i / n))) for i in range(n + 1)]

def circle(cx, cy, r, n=28): return arc(cx, cy, r, 0, 360, n)[:-1]

def puff(root, outline, mat, depth, bevel, z=0.0):
    """A cloud's slab: rounded outwards, so the corners of its flat base stay clean."""
    slab(root, outline, mat, depth, bevel, z, inset=False)

def cloud(k=1.0, dx=0.0, dy=0.0):
    """Outline of three lobes on a flat, round-ended base."""
    lobes = [(-.98, -.22, .46), (-.28, .22, .72), (.62, .02, .58), (1.12, -.28, .40)]
    pts, reach = [], []
    for i in range(240):                       # the hull of the lobes seen from inside, straight below
        a = rad(i * 1.5); d = 0.0; ux, uy = math.cos(a), math.sin(a)
        for cx, cy, r in lobes + [(x, -.40, .28) for x in (-.9, -.6, -.3, 0, .3, .6, .9, 1.1)]:
            cy += .12; b = ux * cx + uy * cy; q = b * b - cx * cx - cy * cy + r * r
            if q > 0: d = max(d, b + math.sqrt(q))
        d -= .10
        reach.append(d)
    for i in range(240):                       # the notches between the lobes softened, or the rounding folds there
        d = sum(reach[(i + j) % 240] for j in range(-5, 6)) / 11; a = rad(i * 1.5)
        pts.append((dx + k * d * math.cos(a), dy + k * max(-.37, d * math.sin(a))))
    return [pts]

WHITE = ("#e2e4ee", "#9498c0"); GREY = ("#9296b8", "#5c6094"); SUN = ("#ffd23c", "#f0761a"); GOLD = ("#ffe272", "#d99a1e")
BLUE = ("#3f9bf0", "#1b57b8"); ICE = ("#d8f2ff", "#6fa9e0"); FOG = ("#ccd0e6", "#868bbd")

def drop(cx, cy, k):
    return [[(cx + k * x, cy + k * y) for x, y in [(0, .62)] + arc(0, -.12, .34, 28, -208, 16)]]

def sun(root, k=1.0, dx=0.0, dy=0.0, z=0.0):
    # blunt rays round a disc: rim and face as the menu's clock has them
    p = []
    for i in range(8):
        a = 45 * i + 22.5
        for da, r in ((-22.5, .84), (-13, .88), (-4.5, 1.38), (4.5, 1.38), (13, .88)):
            p.append((dx + k * r * math.cos(rad(a + da)), dy + k * r * math.sin(rad(a + da))))
    slab(root, [p], paint("#ff9a2a", "#d8560f"), .12 * k, .08 * k, z)
    slab(root, [circle(dx, dy, .72 * k, 24)], paint("#ffe066", "#f7a81c"), .12 * k, .09 * k, z + .17 * k)

def moon(root, k=1.0, dx=0.0, dy=0.0, z=0.0, turn=0):
    outer = arc(0, 0, 1.0, 55 + turn, 305 + turn, 34)
    inner = arc(.42 * math.cos(rad(turn)), .42 * math.sin(rad(turn)), .70, 288 + turn, 72 + turn, 24)
    slab(root, [[(dx + k * x, dy + k * y) for x, y in outer + inner]], paint(*GOLD), .16 * k, .08 * k, z, inset=False)

def rain(root, spots, k=.62):
    m = paint(*BLUE)
    for x, y in spots: slab(root, drop(x, y, k), m, .10, .07)

def flake(root, cx, cy, k):
    m = paint(*ICE)
    for a in (30, 90, 150):
        x, y = k * math.cos(rad(a)), k * math.sin(rad(a))
        tube(root, [(cx - x, cy - y), (cx + x, cy + y)], .085, m)

def ask(root):
    parts = json.load(open(SRC / "firmware/models.json"))["0x6e820"]
    for part in parts:
        ids = list(part["P"]); at = {int(q): i for i, q in enumerate(ids)}
        for colour in sorted({t[2] for t in part["T"]}):
            f = [tuple(at[q] for q in t[0]) for t in part["T"] if t[2] == colour and len(set(t[0])) == 3]
            me = bpy.data.meshes.new("q"); me.from_pydata([part["P"][q] for q in ids], [], list({tuple(sorted(x)): x for x in f}.values()))
            m = bpy.data.materials.new("q"); m.use_nodes = True; b = m.node_tree.nodes["Principled BSDF"]
            b.inputs["Base Color"].default_value = lin("#%06x" % (colour & 0xffffff)); b.inputs["Roughness"].default_value = .75
            b.inputs["Specular IOR Level"].default_value = .12
            me.materials.append(m); o = bpy.data.objects.new("q", me); o.parent = root; bpy.context.collection.objects.link(o)
    xs = [v for part in parts for v in part["P"].values()]
    lo, hi = [min(v[i] for v in xs) for i in range(3)], [max(v[i] for v in xs) for i in range(3)]
    s = 2.4 / (hi[1] - lo[1])
    for o in root.children:
        o.scale = (s,) * 3; o.location = Vector([-s * (a + b) / 2 for a, b in zip(lo, hi)])

def wind(root):
    m = paint(*FOG)
    tube(root, [(-1.35, .42), (.15, .42)] + arc(.15, .83, .41, -90, 165, 26), .17, m)
    tube(root, [(-1.55, -.02), (.95, -.02)] + arc(.95, .36, .38, -90, 165, 26), .17, m)
    tube(root, [(-1.1, -.46), (.35, -.46)] + arc(.35, -.85, .39, 90, -165, 26), .17, m)

def bars(root, rows):
    m = paint(*FOG)
    for x0, x1, y in rows: tube(root, [(x0, y), (x1, y)], .18, m)

LOW = dict(k=.92, dy=.42)
DRAW = {
    "clear_day": lambda r: sun(r),
    "clear_night": lambda r: moon(r),
    "partly_day": lambda r: (sun(r, .82, .55, .62, -.45), puff(r, cloud(.92, -.12, -.30), paint(*WHITE), .2, .13)),
    "partly_night": lambda r: (moon(r, .84, .14, .62, -.45, -22), puff(r, cloud(.92, -.12, -.30), paint(*WHITE), .2, .13)),
    "cloudy": lambda r: (puff(r, cloud(.78, .55, .50), paint(*GREY), .16, .12, -.45), puff(r, cloud(.95, -.12, -.15), paint(*WHITE), .2, .13)),
    "drizzle": lambda r: (puff(r, cloud(**LOW), paint(*WHITE), .2, .13), rain(r, [(-.45, -.62), (.45, -.62)], .5)),
    "rain": lambda r: (puff(r, cloud(**LOW), paint(*WHITE), .2, .13), rain(r, [(-.75, -.62), (.02, -.80), (.80, -.62)])),
    "heavy_rain": lambda r: (puff(r, cloud(**LOW), paint(*GREY), .2, .13), rain(r, [(-.98, -.60), (-.34, -.86), (.32, -.60), (.96, -.86)], .66)),
    "thunderstorm": lambda r: (puff(r, cloud(**LOW), paint(*GREY), .2, .13),
        slab(r, [[(.30, .10), (-.42, -.72), (-.02, -.72), (-.26, -1.42), (.56, -.44), (.12, -.44), (.62, .10)]], paint("#ffe04a", "#e8971a"), .10, .05, .42)),
    "snow": lambda r: (puff(r, cloud(**LOW), paint(*WHITE), .2, .13), flake(r, -.74, -.70, .27), flake(r, .06, -.92, .27), flake(r, .86, -.70, .27)),
    "mist": lambda r: (puff(r, cloud(.85, -.05, .50), paint(*WHITE), .2, .13), bars(r, [(-1.2, .7, -.38), (-.75, 1.15, -.80)])),
    "fog": lambda r: bars(r, [(-.85, 1.05, .69), (-1.25, .75, .23), (-.75, 1.25, -.23), (-1.1, .45, -.69)]),
    "atmospheric": wind,
    "unknown": ask,
    "ball": lambda r: tube(r, [(0, 0), (0, .001)], 1.2, paint("#f0f1f8", "#8d92bd")),
}
for name in (args[2].split(",") if len(args) > 2 else DRAW):
    root = reset(); DRAW[name](root)
    # upright, turned a little to the left and seen from slightly above, as the menu's models rest
    root.rotation_mode = "QUATERNION"
    root.rotation_quaternion = Euler((0, 0, rad(-15))).to_quaternion() @ Euler((rad(90 + 7), 0, 0)).to_quaternion()
    root.scale = (.74,) * 3
    bpy.context.scene.render.filepath = str(OUT / f"{name}.png"); bpy.ops.render.render(write_still=True)
