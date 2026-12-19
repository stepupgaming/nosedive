"""Renders the turbine in Blender: a ring, a fan whose blades turn on their own axis, and a fire behind it.

The metal and the fire are separate pictures, so the app can set the light, the opening and the turning on their own.

blender -b --factory-startup -P tools/art/turbine/render.py -- <folder> test|sheet|large|lamp
"""

import math
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

out, job = Path(sys.argv[sys.argv.index("--") + 1]), sys.argv[sys.argv.index("--") + 2]
out.mkdir(parents=True, exist_ok=True)

BLADES = 8
TURNS, OPENINGS = 12, 20  # the steps in the sheet
SHUT, OPEN = math.radians(13), math.radians(52)
HUB, TIP = 0.235, 0.835

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene


def metal(name, colour, rough, coat=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*colour, 1)
    b.inputs["Metallic"].default_value = 1
    b.inputs["Roughness"].default_value = rough
    b.inputs["Coat Weight"].default_value = coat
    return m


def mesh(name, verts, faces, material, smooth=True):
    d = bpy.data.meshes.new(name)
    d.from_pydata(verts, [], faces)
    d.validate()
    o = bpy.data.objects.new(name, d)
    scene.collection.objects.link(o)
    d.materials.append(material)
    if smooth:
        d.polygons.foreach_set("use_smooth", [True] * len(d.polygons))
    return o


def lathe(name, profile, material, steps=256, closed=True):
    """A shape turned round the z axis from (radius, height) points."""
    n = len(profile)
    verts = [
        (r * math.cos(2 * math.pi * i / steps), r * math.sin(2 * math.pi * i / steps), z)
        for i in range(steps)
        for r, z in profile
    ]
    last = n if closed else n - 1
    faces = [
        (i * n + k, ((i + 1) % steps) * n + k, ((i + 1) % steps) * n + (k + 1) % n, i * n + (k + 1) % n)
        for i in range(steps)
        for k in range(last)
    ]
    return mesh(name, verts, faces, material)


def blade(material):
    """One wide, swept fan blade along +x, lying flat, with its turning axis on x."""
    U, V = 40, 24
    top, bottom = [], []
    for i in range(U + 1):
        u = i / U
        r = HUB * 0.8 + (TIP - HUB * 0.8) * u
        # a little wider than its share of the circle, so shut blades overlap
        half = math.pi / BLADES * r * 1.2
        sweep = 0.10 * math.sin(u * math.pi * 0.9) - 0.07 * u**2
        for j in range(V + 1):
            v = 2 * j / V - 1
            y = v * half + sweep
            # the tip follows the ring
            x = math.sqrt(max(r * r - (y * u) ** 2, 1e-6)) if u > 0.5 else r
            x = r + (x - r) * max(0, (u - 0.5) * 2)
            thick = 0.013 * (1 - v * v) ** 0.5 + 0.0015
            camber = 0.05 * (1 - v * v) * (0.4 + 0.6 * u)
            top.append((x, y, camber + thick))
            bottom.append((x, y, camber - thick))
    verts, n, w = top + bottom, len(top), V + 1
    faces = []
    for i in range(U):
        for j in range(V):
            a = i * w + j
            faces += [(a, a + w, a + w + 1, a + 1), (n + a, n + a + 1, n + a + w + 1, n + a + w)]
    for i in range(U):
        a, b = i * w, i * w + V
        faces += [(a, n + a, n + a + w, a + w), (b, b + w, n + b + w, n + b)]
    for j in range(V):
        a, b = j, U * w + j
        faces += [(a, a + 1, n + a + 1, n + a), (b, n + b, n + b + 1, b + 1)]
    return mesh("blade", verts, faces, material)


dark = metal("ring", (0.15, 0.16, 0.18), 0.34, 0.1)
steel = metal("blade", (0.085, 0.09, 0.102), 0.36)
nose = metal("nose", (0.1, 0.105, 0.118), 0.5)

# the ring: a rounded lip that falls away inside
lip = []
for k in range(33):
    a = math.pi * k / 32
    lip.append((0.925 + 0.075 * math.cos(a), 0.16 + 0.085 * math.sin(a)))
lathe("ring", [*lip, (0.85, -0.5), (1.0, -0.5)], dark)

# the lamp: a glass tube set into the inner side of the ring, black while it is off
glass = metal("lamp", (0.012, 0.013, 0.015), 0.25)
shine = glass.node_tree.nodes["Principled BSDF"].inputs
shine["Emission Color"].default_value = (1, 1, 1, 1)
bpy.ops.mesh.primitive_torus_add(
    major_segments=256, minor_segments=24, major_radius=0.878, minor_radius=0.021, location=(0, 0, 0.218)
)
tube = bpy.context.object
tube.data.materials.append(glass)
bpy.ops.object.shade_smooth()

# the nose cone
cone = [(HUB * math.sin(a), 0.1 + 0.26 * math.cos(a)) for a in (math.pi / 2 * k / 32 for k in range(1, 33))]
lathe("nose", [(0.0005, 0.36), *cone, (HUB, -0.4)], nose, closed=False)

first = blade(steel)
blades = [first]
for k in range(1, BLADES):
    o = bpy.data.objects.new(f"blade{k}", first.data)
    scene.collection.objects.link(o)
    blades.append(o)

# the fire at the back: white-hot by the nose, deep orange at the ring
fire = bpy.data.materials.new("fire")
fire.use_nodes = True
t = fire.node_tree
t.nodes.clear()
where, size, ramp, glow, end = (
    t.nodes.new(x)
    for x in (
        "ShaderNodeNewGeometry",
        "ShaderNodeVectorMath",
        "ShaderNodeValToRGB",
        "ShaderNodeEmission",
        "ShaderNodeOutputMaterial",
    )
)
size.operation = "LENGTH"
t.links.new(where.outputs["Position"], size.inputs[0])
t.links.new(size.outputs["Value"], ramp.inputs[0])
t.links.new(ramp.outputs["Color"], glow.inputs["Color"])
t.links.new(glow.outputs[0], end.inputs[0])
e = ramp.color_ramp.elements
e[0].position, e[0].color = 0.3, (1.0, 0.52, 0.15, 1)
e[1].position, e[1].color = 0.88, (0.42, 0.018, 0.001, 1)
middle = e.new(0.58)
middle.color = (1.0, 0.19, 0.016, 1)
bpy.ops.mesh.primitive_circle_add(vertices=128, radius=0.9, fill_type="NGON", location=(0, 0, -0.42))
bpy.context.object.data.materials.append(fire)


def light(name, place, size, power, size_y=None):
    d = bpy.data.lights.new(name, "AREA")
    d.energy, d.size = power, size
    if size_y:
        d.shape, d.size_y = "RECTANGLE", size_y
    o = bpy.data.objects.new(name, d)
    o.location = place
    o.rotation_euler = (Vector((0, 0, 0)) - Vector(place)).to_track_quat("-Z", "Y").to_euler()
    scene.collection.objects.link(o)
    return o


lamps = [
    light("key", (-2.2, 2.6, 3.2), 3.2, 170),
    light("edge", (2.6, -2.8, 1.1), 1.2, 110, 4),
    light("top", (0.4, 0.8, 5), 1.6, 45),
]
world = bpy.data.worlds.new("world")
scene.world = world
world.use_nodes = True
sky = world.node_tree.nodes["Background"]

camera = bpy.data.cameras.new("camera")
camera.type = "ORTHO"
camera.ortho_scale = 2.32
eye = bpy.data.objects.new("camera", camera)
eye.location = (0, 0, 6)
scene.collection.objects.link(eye)
scene.camera = eye

scene.render.engine = "CYCLES"
prefs = bpy.context.preferences.addons["cycles"].preferences
prefs.compute_device_type = "OPTIX"
prefs.get_devices()
for d in prefs.devices:
    d.use = d.type == "OPTIX"
scene.cycles.device = "GPU"
scene.cycles.use_denoising = True
scene.cycles.max_bounces = 6
scene.render.use_persistent_data = True
scene.render.film_transparent = True
scene.view_settings.view_transform = "Standard"
scene.render.image_settings.file_format = "PNG"
scene.render.image_settings.color_mode = "RGBA"


def pose(opened, turned):
    """opened: 0 to 1. turned: a share of the way to the next blade."""
    pitch = SHUT + (OPEN - SHUT) * opened
    for k, o in enumerate(blades):
        o.matrix_world = Matrix.Rotation(2 * math.pi * (k + turned) / BLADES, 4, "Z") @ Matrix.Rotation(-pitch, 4, "X")


def shoot(name, opened, turned, size, samples, layers=("metal", "fire")):
    pose(opened, turned)
    scene.render.resolution_x = scene.render.resolution_y = size
    scene.cycles.samples = samples
    for layer in layers:
        lit = layer == "metal"
        for lamp in lamps:
            lamp.hide_render = not lit
        sky.inputs["Color"].default_value = (0.5, 0.56, 0.66, 1)
        sky.inputs["Strength"].default_value = 0.3 if lit else 0
        glow.inputs["Strength"].default_value = 1.75 if layer == "fire" else 0
        shine["Emission Strength"].default_value = 3 if layer == "lamp" else 0
        scene.render.filepath = str(out / f"{name}_{layer}.png")
        bpy.ops.render.render(write_still=True)


if job == "test":
    for i, p in enumerate((0, 0.35, 0.7, 1)):
        shoot(f"t{i}", p, 0, 640, 64, ("metal", "fire", "lamp"))
elif job == "large":
    for i, p in enumerate((0, 0.5, 1)):
        shoot(f"large{i}", p, 0, 2048, 256)
elif job == "lamp":
    # its light on the blades, over all the places they turn through
    for a in range(TURNS):
        shoot(f"lamp{a:02}", 0.4, a / TURNS, 800, 128, ("lamp",))
else:
    for p in range(OPENINGS):
        for a in range(TURNS):
            shoot(f"s{p:02}_{a:02}", p / (OPENINGS - 1), a / TURNS, 400, 64)
