"""Print the block table of crates/sculta-core/src/minecraft/blocks.rs: the average colour of every opaque full cube.

Usage: python scripts/minecraft_palette.py minecraft-client-1.20.1.jar palette.txt    (needs numpy and pillow)
"""
import io, json, sys, zipfile
import numpy as np
from PIL import Image
z = zipfile.ZipFile(sys.argv[1]); names = set(z.namelist())
B = "assets/minecraft/"
def load(p):
    return json.loads(z.read(B + p)) if B + p in names else None
def strip(s): return s.split(":")[-1]
def resolve(model):
    tex, parents, m = {}, [], strip(model)
    while m:
        j = load(f"models/{m}.json")
        if j is None: break
        for k, v in j.get("textures", {}).items(): tex.setdefault(k, v)
        parents.append(m); m = strip(j["parent"]) if "parent" in j else None
    def look(v):
        for _ in range(8):
            if not v.startswith("#"): return strip(v)
            v = tex.get(v[1:], "")
            if not v: return None
    return parents, {k: look(v) for k, v in tex.items()}
CUBES = {"block/cube", "block/cube_all", "block/cube_column", "block/cube_bottom_top", "block/cube_column_horizontal", "block/orientable"}
SKIP = ("infested", "glazed", "command_block", "structure_block", "jigsaw", "spawner", "leaves", "ore", "shulker", "beacon", "slime", "honey_block",
        "glass", "barrier", "suspicious", "budding", "powder", "sand", "gravel", "frosted", "mycelium", "farmland", "observer", "piston", "dispenser", "dropper", "furnace",
        "smoker", "loom", "barrel", "crafting", "cartography", "fletching", "smithing", "jukebox", "note_block", "tnt", "target", "redstone_lamp", "lodestone",
        "respawn_anchor", "chiseled_bookshelf", "bookshelf", "sculk_shrieker", "sculk_catalyst", "bee", "copper", "ice", "coral", "wet_sponge", "lectern", "grass", "dried_kelp", "spawn", "pearlescent", "ochre", "verdant", "reinforced", "ancient_debris", "podzol", "dirt_path", "magma", "crying", "carved", "jack", "pumpkin", "melon", "light")
KEEP = {"sandstone", "smooth_sandstone", "red_sandstone", "smooth_red_sandstone", "packed_ice", "blue_ice", "pumpkin", "melon", "sea_lantern", "glowstone", "shroomlight", "magma_block", "crying_obsidian", "bookshelf", "podzol", "dried_kelp_block", "slime_block", "redstone_block", "waxed_copper_block", "waxed_exposed_copper", "waxed_weathered_copper", "waxed_oxidized_copper", "budding_amethyst", "reinforced_deepslate", "grass_block"}
KEEP -= {"budding_amethyst", "reinforced_deepslate", "slime_block", "grass_block"}
out = []
def lin(c): return np.where(c <= .04045, c / 12.92, ((c + .055) / 1.055) ** 2.4)
def srgb(c): return np.where(c <= .0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - .055)
for n in sorted(names):
    if not n.startswith(B + "blockstates/"): continue
    block = n[len(B) + 12:-5]
    if block not in KEEP and any(s in block for s in SKIP): continue
    v = json.loads(z.read(n)).get("variants")
    if not v: continue
    first = next(iter(v.values())); first = first[0] if isinstance(first, list) else first
    parents, tex = resolve(first["model"])
    if not CUBES & set(parents): continue
    side = tex.get("side") or tex.get("all") or tex.get("north") or tex.get("front")
    if not side or f"{B}textures/{side}.png" not in names: continue
    im = np.asarray(Image.open(io.BytesIO(z.read(f"{B}textures/{side}.png"))).convert("RGBA"))[:16, :16] / 255.0
    if im[..., 3].min() < 1: continue
    c = srgb(lin(im[..., :3]).reshape(-1, 3).mean(0)) * 255
    out.append((block, *(int(round(x)) for x in c)))
print(len(out)); 
with open(sys.argv[2], "w", newline="\n") as f:
    for b, r, g, bl in out: f.write(f'    ("{b}", [{r}, {g}, {bl}]),\n')
print(" ".join(o[0] for o in out))
