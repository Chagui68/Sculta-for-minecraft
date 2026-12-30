# Minecraft formats

Sculta for Minecraft reads and writes six Minecraft formats, and writes four more for animations, on top of everything Sculta does. They work in `load()`, `sculta eval --out`, `sculta inspect`, `sculta convert`, the MCP `export` tool and the WASM build.

| Format | Extension | What it is for | Texture |
| --- | --- | --- | --- |
| Sponge schematic | `.schem` | WorldEdit, FAWE. Writes version 2, reads 1 to 3 | – |
| Litematica | `.litematic` | Litematica. Writes version 6 | – |
| Vanilla structure | `.nbt` | Structure blocks, `/place template`, data packs, mods | – |
| Java model | `.json` | Block and item models of resource packs and mods | PNG next to it |
| Bedrock geometry | `.geo.json` | Bedrock entities and blocks, GeckoLib | PNG next to it |
| Bedrock animations | `.animation.json` | Bedrock entities, GeckoLib. Export only | – |
| Blockbench project | `.bbmodel` | Editing and animating in Blockbench | Inside the file |
| Display data pack | `.datapack.zip` | An animated entity made of block displays, without mods or plugins. Export only | – |
| Display rig | `.rig.json` | The same entity, for a plugin that poses the displays itself. Export only | – |
| Display preview | `.preview.html` | Watching that entity and its clips in a browser. Export only | – |

## Coordinates

- **1 metre is 1 block, and 1/16 m is one model pixel.** Start a script with `p = 1/16` and write sizes as `8*p`.
- Sculta's front (`-Y`) becomes north (`-Z`), the side entity models look towards. Z is up in Sculta and Y is up in Minecraft; the exporters convert.
- The origin of the scene is the middle of the block's floor for Java models, and the entity's feet for Bedrock.
- Remember `--scene`: without it, `sculta eval` exports only the last part. `sculta convert` always exports all of them.

## Structures

```bash
sculta convert examples/minecraft/house.sculta house.schem
sculta convert statue.glb statue.litematic --blocks 64 --mc-version 1.20.1
```

- **Which block:** a part or a material named after a block uses it, properties included: `mat("minecraft:oak_log[axis=y]")`. Anything else gets the vanilla full block whose average colour is nearest, among those that exist in the target version.
- **Size:** one block per metre. `--blocks N` scales the model so its longest side is `N` blocks.
- **Overlaps:** a later part replaces an earlier one. A part named `minecraft:air` carves.
- Solids are filled. Shapes too thin to contain a block's centre keep the blocks their surface crosses.
- From one structure format to another, every block goes through with its properties, including the buried ones.
- Block entities (chest contents, signs), entities and biomes are not read or written.

## Models

```bash
sculta convert examples/minecraft/lamp.sculta lamp.json --texture mymod:block/lamp
sculta convert creature.sculta -o creature.geo.json,creature.bbmodel
```

Boxes, turned or not, become cubes. What happens to every other shape depends on the format:

| Shape | `.json` | `.geo.json` | `.bbmodel` |
| --- | --- | --- | --- |
| Box | Cube | Cube | Cube |
| Box turned 22.5° or 45° around one axis | Turned cube | Turned cube | Turned cube |
| Box turned by other angles | Turned cube up to 45° around one axis from 1.21.6; otherwise rebuilt from cubes | Turned cube | Turned cube |
| Free-form | Rebuilt from cubes | `poly_mesh` | Mesh |

- **`--cubes`** rebuilds free-form shapes from cubes in every format. GeckoLib ignores `poly_mesh`, so use it there, or read the mesh yourself.
- **`--blocks N`** sets how many cubes the longest side gets when a shape is rebuilt. The default is one per pixel, up to 96.
- **Java models** may reach one block past each side of their own block. Larger ones are scaled down, with a warning.
- **Bones:** `group("body/arm")` makes bones `body` and `arm`, one inside the other. `pivot((x, y, z))` sets the point a bone turns around. A part and a group with the same path share one bone.
- **GeckoLib** loads the `.geo.json` files with cubes, and the `.animation.json` files.

### Animations

```text
leg = box(4*p, 4*p, 12*p, at=(0, 0, 6*p)) | group("leg", pivot=(0, 0, 12*p))
animate("walk", "leg", rot=[(t/4, 30*cos(t*pi/2), 0, 0) for t in range(5)])
animate("walk", "leg", rot=[(0, 30, 0, 0), (0.5, -30, 0, 0), (1, 30, 0, 0)], pos=[(0, 0, 0, 0)], length=1, loop=true)
```

- `animate(clip, part)` moves a part or a group around its pivot. A key is `(time, x, y, z)`: seconds, then degrees for `rot`, scene units from rest for `pos`, and factors for `scale`. Values run straight between keys, so use a comprehension for curves.
- Several calls with the same clip name build one clip. Naming the same part again replaces its keys, as the second line does above.
- The clip lasts until its last key unless `length` says more, and starts over unless `loop=false`.
- `sculta convert mob.sculta -o mob.geo.json,mob.animation.json` writes the model and its clips. A `.bbmodel` holds both.
- A turn is written with the angles closest to those of the key before, so nothing spins the long way round.
- Reading a `.bbmodel` keeps its bone clips. Keys with Molang expressions are skipped, and curved ones become straight, with a warning. `load_scene()` does not bring clips into a script.

### Textures

- Flat colours are packed in one small PNG. Images the model already has are packed with them.
- A part with UVs from `unwrap()` and one colour gets a blank sheet with one texel per model pixel, so you can paint it. Mirrored copies share the sheet.
- The PNG takes the name of the model. If you have painted over it, Sculta does not overwrite it: the new one gets the suffix `_sculta`.
- `--texture mymod:block/lamp` is the id written in a Java model. Put the PNG in `assets/mymod/textures/block/lamp.png`.

### Importing

- Textures are looked for next to the model, and in the resource pack or mod that contains it. A missing one is reported and replaced by a plain image.
- Java models follow their `parent` files. Flat items (`item/generated`) take the shape of their texture.
- Items the game draws in code, such as chests and shields, have no model to import.

## Entities made of block displays

```bash
sculta convert examples/minecraft/golem.sculta -o golem.preview.html,golem.datapack.zip,golem.rig.json --mc-version 1.21.11
```

A script with parts, groups and [`animate()`](#animations) becomes an entity: every box is a block display, every group a bone. [`golem.sculta`](../../examples/minecraft/golem.sculta) is a whole one, with a clip for standing, one for walking and one that plays once.

- **Blocks:** a part takes the block its material is named after, `mat("minecraft:oak_log[axis=y]")`, or the one of the nearest colour. A display shows one block, so a box of several materials takes the most common. A block state that points somewhere is seen from an entity that looks south.
- **Light:** a material with `emissive` shines in the dark.
- **Shapes:** a box stays one display, whatever its angle. Anything else is rebuilt from cubes; `--blocks N` sets how many go along its longest side. One entity takes up to 4096 displays, but each one costs the server time while a clip plays, so build from boxes. On a desktop computer, 14 displays took 0.25 ms of the 50 ms of a tick, and 328 took 4.6 ms.
- **Front:** the front of the scene (`-Y`) is where the entity looks, and its origin is at the feet.

### Preview

`golem.preview.html` is one file that opens in any browser, without a connection. Pick a clip, pause it, drag the time or slow it down; drag the model to turn it and use the wheel to come closer. It shows the same poses the data pack plays, with the average colour of each block instead of its texture. It is for watching: to change something, edit the script and convert again.

### Data pack

Put `golem.datapack.zip` in the `datapacks` folder of the world and run `/reload`. The name of the file is the namespace.

| Function | What it does |
| --- | --- |
| `golem:summon` | Summons one where the command runs, looking the same way |
| `golem:play/walk` | Plays a clip. There is one function for each |
| `golem:stop` | Back to the resting pose |
| `golem:turn` | Turns the displays to where the entity looks, after you turn it |
| `golem:remove` | Removes it |

- Each one acts on the golem that runs it, or else on the closest one: `execute as @e[tag=golem.root,distance=..5] run function golem:play/walk`.
- The entity is a display with the tag `golem.root` that carries the others, so `tp` moves it whole. `ride @e[tag=golem.root,limit=1] mount <mob>` puts it on a mob, which carries it without turning it.
- Looping clips go on until another one starts. A clip with `loop=false` goes back to rest by itself.
- There is a pose every two ticks and the client draws the way between them, so a key that falls on an odd tick (0.05 s, 0.15 s…) is rounded off.
- **Pass `--mc-version` with your release.** The default, 1.20.1, makes a pack for 1.19.4 to 1.20.6. 1.21 changed the names of its folders, and 26.3 the way it writes block states: an older pack shows no blocks there.

### Rig

`golem.rig.json` has the displays at rest, the bones with their pivots and the keys of each clip, in the format of the [MultiverseCreatures](https://github.com/SlimefunNewHorizons/MultiverseCreatures) model viewer. Its bosses are posed by the plugin with the same data, but the plugin does not load this file by itself.

- Bones only turn, and only the outermost group travels. Other `pos` keys and all `scale` keys are left out, with a warning; the data pack and the preview have them.
- Names are in capitals and the outermost group is `ROOT`. If there are several, one is made around them.
- `LEG_R`, `SHIN_R`, `LEG_L` and `SHIN_L` walk on their own in the plugin, and `CAPE`, `HAIR` and `SKIRT` sway. Use the four legs or none.
- Blocks are written as materials (`OAK_LOG`), so block states and blocks of mods are lost, with a warning.

## Versions

`--mc-version` takes a release or a numeric data version. The default is 1.20.1 (3465).

Known releases: 1.16.5, 1.17.1, 1.18.2, 1.19.2, 1.19.4, 1.20.1, 1.20.2, 1.20.4, 1.20.6, 1.21, 1.21.1, 1.21.3, 1.21.4, 1.21.5, 1.21.6, 1.21.7, 1.21.8, 1.21.9, 1.21.10, 1.21.11, 26.1.1, 26.1.2, 26.2, 26.3, 26.4, 26.4.1.

It decides the data version written in structures, which blocks may be chosen by colour, which angles a Java model accepts, and the format of a data pack.

## Command options

| Option | Applies to | Meaning |
| --- | --- | --- |
| `--blocks <1..=512>` | Structures, rebuilt shapes | Longest side in blocks, or in cubes |
| `--cubes` | `.geo.json`, `.bbmodel` | Build every shape from cubes |
| `--mc-version <version>` | Structures, `.json`, `.datapack.zip` | Target release |
| `--texture <id>` | `.json` | Texture id |

These belong to `sculta convert`. `sculta eval --out`, the MCP `export` tool and `sculta-cad convert` write the same formats with the default options.

## What has been checked

- `.schem`, `.litematic` and `.nbt` files open in the Python libraries litemapy and nbtlib with the expected blocks. 168 vanilla structures were imported.
- Java, Bedrock and Blockbench models made of cubes were compared in Blockbench.
- `.animation.json` files were read with the GeckoLib 4.4.9 parser: times, order and signs match.
- The data pack of `golem.sculta` was run in servers of 1.20.1, 1.21.4, 26.2 and 26.4.1. Every display was in the pose the preview shows, at every tick of every clip. How it looks in a client was not compared.
- Its `.rig.json` was opened in the MultiverseCreatures viewer.
- `poly_mesh` and Blockbench meshes were read back by Sculta. They have not been tested in Bedrock Edition.
