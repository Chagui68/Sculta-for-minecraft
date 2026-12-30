//! Vanilla full-cube blocks with their average texture colour, and Minecraft data versions.

/// Side-texture average (display sRGB, averaged in linear light) of the opaque full cubes of 1.20.1.
/// Made by `scripts/minecraft_palette.py`.
#[rustfmt::skip]
const BLOCKS: &[(&str, [u8; 3])] = &[
    ("acacia_log", [105, 98, 88]), ("acacia_planks", [170, 91, 51]), ("acacia_wood", [105, 98, 88]),
    ("amethyst_block", [140, 104, 194]), ("andesite", [137, 137, 138]), ("bamboo_mosaic", [193, 172, 79]),
    ("bamboo_planks", [196, 175, 82]), ("basalt", [76, 75, 79]), ("bedrock", [95, 95, 95]),
    ("birch_log", [224, 223, 219]), ("birch_planks", [194, 177, 122]), ("birch_wood", [224, 223, 219]),
    ("black_concrete", [8, 10, 15]), ("black_terracotta", [37, 23, 16]), ("black_wool", [22, 22, 27]),
    ("blackstone", [44, 39, 46]), ("blue_concrete", [45, 47, 143]), ("blue_ice", [117, 168, 253]),
    ("blue_terracotta", [74, 60, 91]), ("blue_wool", [53, 58, 158]), ("bone_block", [229, 226, 208]),
    ("bookshelf", [134, 108, 78]), ("bricks", [153, 101, 89]), ("brown_concrete", [96, 60, 32]),
    ("brown_terracotta", [77, 51, 36]), ("brown_wool", [115, 72, 41]), ("calcite", [225, 226, 222]),
    ("cherry_planks", [227, 180, 174]), ("cherry_wood", [56, 34, 45]), ("chiseled_deepslate", [57, 57, 58]),
    ("chiseled_nether_bricks", [50, 25, 30]), ("chiseled_polished_blackstone", [57, 53, 62]), ("chiseled_quartz_block", [232, 227, 218]),
    ("chiseled_stone_bricks", [122, 121, 122]), ("clay", [161, 167, 180]), ("coal_block", [18, 17, 17]),
    ("coarse_dirt", [125, 90, 63]), ("cobbled_deepslate", [81, 81, 83]), ("cobblestone", [132, 132, 132]),
    ("cracked_deepslate_bricks", [69, 69, 70]), ("cracked_deepslate_tiles", [55, 55, 55]), ("cracked_nether_bricks", [43, 21, 25]),
    ("cracked_polished_blackstone_bricks", [47, 42, 50]), ("cracked_stone_bricks", [120, 119, 120]), ("crimson_hyphae", [98, 29, 37]),
    ("crimson_nylium", [112, 32, 32]), ("crimson_planks", [105, 50, 73]), ("crimson_stem", [98, 29, 37]),
    ("crying_obsidian", [49, 13, 92]), ("cyan_concrete", [21, 119, 136]), ("cyan_terracotta", [87, 91, 91]),
    ("cyan_wool", [21, 138, 145]), ("dark_oak_log", [62, 47, 27]), ("dark_oak_planks", [68, 44, 21]),
    ("dark_oak_wood", [62, 47, 27]), ("dark_prismarine", [53, 95, 78]), ("deepslate", [83, 83, 85]),
    ("deepslate_bricks", [75, 75, 75]), ("deepslate_tiles", [57, 57, 57]), ("diamond_block", [113, 238, 229]),
    ("diorite", [193, 193, 193]), ("dirt", [138, 99, 70]), ("dripstone_block", [136, 110, 94]),
    ("emerald_block", [57, 206, 99]), ("end_stone", [220, 224, 159]), ("end_stone_bricks", [220, 226, 164]),
    ("gilded_blackstone", [72, 56, 44]), ("glowstone", [184, 151, 111]), ("gold_block", [247, 211, 69]),
    ("granite", [152, 106, 89]), ("gray_concrete", [55, 58, 62]), ("gray_terracotta", [58, 42, 36]),
    ("gray_wool", [63, 69, 72]), ("green_concrete", [73, 91, 36]), ("green_terracotta", [76, 83, 42]),
    ("green_wool", [85, 110, 28]), ("hay_block", [168, 141, 39]), ("honeycomb_block", [231, 155, 51]),
    ("iron_block", [221, 221, 221]), ("jungle_log", [87, 69, 26]), ("jungle_planks", [164, 118, 84]),
    ("jungle_wood", [87, 69, 26]), ("lapis_block", [31, 69, 141]), ("lime_concrete", [94, 169, 25]),
    ("lime_terracotta", [104, 118, 53]), ("lime_wool", [113, 186, 26]), ("magenta_concrete", [169, 48, 159]),
    ("magenta_terracotta", [150, 88, 109]), ("magenta_wool", [190, 70, 181]), ("magma_block", [162, 77, 35]),
    ("mangrove_log", [85, 68, 41]), ("mangrove_planks", [119, 56, 50]), ("mangrove_wood", [85, 68, 41]),
    ("melon", [124, 148, 30]), ("moss_block", [91, 111, 46]), ("mossy_cobblestone", [114, 121, 103]),
    ("mossy_stone_bricks", [118, 123, 110]), ("mud", [61, 58, 61]), ("muddy_mangrove_roots", [70, 59, 50]),
    ("nether_bricks", [46, 23, 27]), ("nether_wart_block", [117, 4, 3]), ("netherite_block", [68, 64, 66]),
    ("netherrack", [99, 40, 40]), ("oak_log", [113, 88, 52]), ("oak_planks", [165, 134, 81]),
    ("oak_wood", [113, 88, 52]), ("obsidian", [21, 14, 35]), ("orange_concrete", [224, 97, 1]),
    ("orange_terracotta", [162, 84, 38]), ("orange_wool", [241, 119, 22]), ("packed_ice", [143, 180, 251]),
    ("packed_mud", [143, 107, 80]), ("pink_concrete", [214, 101, 143]), ("pink_terracotta", [162, 78, 79]),
    ("pink_wool", [238, 144, 173]), ("podzol", [128, 92, 62]), ("polished_andesite", [135, 137, 136]),
    ("polished_basalt", [92, 92, 94]), ("polished_blackstone", [55, 51, 60]), ("polished_blackstone_bricks", [51, 46, 55]),
    ("polished_deepslate", [76, 76, 76]), ("polished_diorite", [197, 197, 198]), ("polished_granite", [156, 109, 92]),
    ("prismarine", [104, 165, 150]), ("prismarine_bricks", [102, 173, 161]), ("pumpkin", [199, 119, 28]),
    ("purple_concrete", [100, 32, 156]), ("purple_terracotta", [118, 70, 86]), ("purple_wool", [123, 43, 173]),
    ("purpur_block", [171, 128, 171]), ("purpur_pillar", [173, 132, 173]), ("quartz_block", [236, 230, 223]),
    ("quartz_bricks", [235, 229, 222]), ("quartz_pillar", [236, 231, 224]), ("raw_gold_block", [224, 177, 61]),
    ("raw_iron_block", [173, 142, 116]), ("red_concrete", [142, 33, 33]), ("red_nether_bricks", [74, 8, 10]),
    ("red_sandstone", [188, 100, 31]), ("red_terracotta", [143, 61, 47]), ("red_wool", [161, 40, 35]),
    ("redstone_block", [182, 26, 5]), ("rooted_dirt", [148, 107, 82]), ("sandstone", [217, 204, 158]),
    ("sculk", [13, 31, 37]), ("sea_lantern", [184, 206, 197]), ("shroomlight", [242, 157, 93]),
    ("smooth_basalt", [75, 75, 79]), ("smooth_quartz", [237, 230, 224]), ("smooth_red_sandstone", [182, 98, 32]),
    ("smooth_sandstone", [224, 214, 171]), ("smooth_stone", [160, 160, 160]), ("snow_block", [249, 254, 254]),
    ("soul_soil", [78, 59, 48]), ("sponge", [197, 194, 75]), ("spruce_log", [60, 39, 18]),
    ("spruce_planks", [117, 86, 49]), ("spruce_wood", [60, 39, 18]), ("stone", [126, 126, 126]),
    ("stone_bricks", [124, 124, 124]), ("stripped_acacia_log", [175, 93, 60]), ("stripped_acacia_wood", [175, 93, 60]),
    ("stripped_birch_log", [197, 177, 119]), ("stripped_birch_wood", [197, 177, 119]), ("stripped_cherry_wood", [215, 145, 149]),
    ("stripped_crimson_hyphae", [138, 58, 90]), ("stripped_crimson_stem", [138, 58, 90]), ("stripped_dark_oak_log", [73, 57, 36]),
    ("stripped_dark_oak_wood", [73, 57, 36]), ("stripped_jungle_log", [172, 133, 85]), ("stripped_jungle_wood", [172, 133, 85]),
    ("stripped_mangrove_log", [120, 55, 48]), ("stripped_mangrove_wood", [120, 55, 48]), ("stripped_oak_log", [178, 145, 87]),
    ("stripped_oak_wood", [178, 145, 87]), ("stripped_spruce_log", [116, 90, 53]), ("stripped_spruce_wood", [116, 90, 53]),
    ("stripped_warped_hyphae", [58, 151, 148]), ("stripped_warped_stem", [58, 151, 148]), ("terracotta", [152, 94, 68]),
    ("tuff", [111, 111, 105]), ("warped_hyphae", [63, 69, 81]), ("warped_nylium", [81, 76, 71]),
    ("warped_planks", [45, 109, 104]), ("warped_stem", [63, 69, 81]), ("warped_wart_block", [23, 122, 122]),
    ("waxed_copper_block", [194, 109, 82]), ("waxed_exposed_copper", [164, 126, 105]), ("waxed_oxidized_copper", [84, 165, 135]),
    ("waxed_weathered_copper", [109, 155, 113]), ("white_concrete", [207, 213, 214]), ("white_terracotta", [210, 178, 161]),
    ("white_wool", [234, 237, 237]), ("yellow_concrete", [241, 175, 21]), ("yellow_terracotta", [186, 133, 35]),
    ("yellow_wool", [249, 198, 41]),
];

/// Blocks with an average colour that must not be picked for a plain colour: they glow, conduct
/// redstone, hurt, or look different from the top or once placed.
const NEVER_PICKED: &[&str] = &[
    "bedrock",
    "bookshelf",
    "crying_obsidian",
    "glowstone",
    "hay_block",
    "magma_block",
    "melon",
    "podzol",
    "pumpkin",
    "redstone_block",
    "sculk",
    "sea_lantern",
    "shroomlight",
    "soul_soil",
    "sponge",
];

/// `(release, data version)`, oldest first.
const DATA_VERSIONS: &[(&str, i32)] = &[
    ("1.16.5", 2586),
    ("1.17.1", 2730),
    ("1.18.2", 2975),
    ("1.19.2", 3120),
    ("1.19.4", 3337),
    ("1.20.1", 3465),
    ("1.20.2", 3578),
    ("1.20.4", 3700),
    ("1.20.6", 3839),
    ("1.21", 3953),
    ("1.21.1", 3955),
    ("1.21.3", 4082),
    ("1.21.4", 4189),
    ("1.21.5", 4325),
    ("1.21.6", 4435),
    ("1.21.7", 4438),
    ("1.21.8", 4440),
    ("1.21.9", 4554),
    ("1.21.10", 4556),
    ("1.21.11", 4671),
    ("26.1.1", 4788),
    ("26.1.2", 4790),
    ("26.2", 4903),
    ("26.3", 5023),
    ("26.4", 5136),
    ("26.4.1", 5141),
];

/// Data version of 1.20.1, the default target.
pub const DEFAULT_DATA_VERSION: i32 = 3465;

/// Data version of a release name (`1.20.1`), or the number itself (`3465`).
pub fn data_version(version: &str) -> Result<i32, String> {
    let v = version.trim();
    if let Some(&(_, n)) = DATA_VERSIONS.iter().find(|(name, _)| *name == v) {
        return Ok(n);
    }
    if let Some(n) = v
        .parse::<i32>()
        .ok()
        .filter(|n| (100..1_000_000).contains(n))
    {
        return Ok(n);
    }
    let names: Vec<&str> = DATA_VERSIONS.iter().map(|(name, _)| *name).collect();
    Err(format!(
        "unknown Minecraft version '{v}' (known: {}; or pass a numeric data version)",
        names.join(", ")
    ))
}

/// Data version of the release that added a block of [`BLOCKS`] newer than 1.16.
fn added_in(block: &str) -> i32 {
    let has = |words: &[&str]| words.iter().any(|w| block.contains(w));
    if has(&["bamboo", "cherry"]) {
        3463
    } else if block != "podzol" && (has(&["mangrove", "sculk"]) || block.ends_with("mud")) {
        3105
    } else if has(&[
        "amethyst",
        "calcite",
        "copper",
        "deepslate",
        "dripstone",
        "moss_block",
        "raw_gold",
        "raw_iron",
        "rooted_dirt",
        "smooth_basalt",
        "tuff",
    ]) {
        2724
    } else {
        0
    }
}

fn oklab(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| {
        let c = f32::from(c) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// The block that looks most like `rgba` in `data_version`: an opaque cube, or stained glass when
/// the colour is less than half opaque.
pub fn nearest_block(rgba: [u8; 4], data_version: i32) -> String {
    let want = oklab([rgba[0], rgba[1], rgba[2]]);
    let glass = rgba[3] < 128;
    let mut best = ("stone", f32::INFINITY);
    for &(name, rgb) in BLOCKS {
        let allowed = if glass {
            name.ends_with("_wool")
        } else {
            added_in(name) <= data_version && !NEVER_PICKED.contains(&name)
        };
        if !allowed {
            continue;
        }
        let have = oklab(rgb);
        let d: f32 = (0..3).map(|i| (want[i] - have[i]).powi(2)).sum();
        if d < best.1 {
            best = (name, d);
        }
    }
    match best.0.strip_suffix("_wool") {
        Some(dye) if glass => format!("minecraft:{dye}_stained_glass"),
        _ => format!("minecraft:{}", best.0),
    }
}

/// Display colour of a block state (`minecraft:oak_log[axis=y]`). Blocks outside the table take
/// the colour of the longest known name they contain (`stone_brick_stairs` looks like
/// `stone_bricks`), or a neutral grey.
pub fn block_color(state: &str) -> [u8; 4] {
    let id = state.split('[').next().unwrap_or(state);
    let name = id.rsplit(':').next().unwrap_or(id);
    let alpha = if name.contains("glass") || name == "water" || name == "ice" {
        110
    } else {
        255
    };
    let rgb = match name {
        "water" => Some([63, 118, 228]),
        "lava" => Some([207, 92, 20]),
        "grass_block" | "short_grass" | "grass" | "fern" | "vine" => Some([112, 154, 74]),
        "sand" | "suspicious_sand" => Some([219, 207, 163]),
        "gravel" => Some([132, 127, 127]),
        n if n.ends_with("leaves") => Some([72, 110, 45]),
        _ => BLOCKS
            .iter()
            .filter_map(|&(known, rgb)| {
                let stem = known
                    .trim_end_matches("_wool")
                    .trim_end_matches("_planks")
                    .trim_end_matches("_block")
                    .trim_end_matches('s');
                (known == name || name.contains(stem)).then_some((known == name, stem.len(), rgb))
            })
            .max_by_key(|&(exact, len, _)| (exact, len))
            .map(|(_, _, rgb)| rgb),
    };
    let [r, g, b] = rgb.unwrap_or([128, 128, 128]);
    [r, g, b, alpha]
}

/// Whether `name` is a namespaced block state such as `minecraft:oak_log[axis=y]`.
pub fn is_block_state(name: &str) -> bool {
    let (id, props) = match name.split_once('[') {
        Some((id, rest)) => match rest.strip_suffix(']') {
            Some(props) => (id, Some(props)),
            None => return false,
        },
        None => (name, None),
    };
    let word = |s: &str, extra: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || extra.contains(c))
    };
    id.split_once(':')
        .is_some_and(|(ns, path)| word(ns, "_-.") && word(path, "_-./"))
        && props.is_none_or(|p| {
            p.split(',').all(|kv| {
                kv.split_once('=')
                    .is_some_and(|(k, v)| word(k, "_") && word(v, "_"))
            })
        })
}

/// Whether nothing is drawn or pasted for this state.
pub fn is_air(state: &str) -> bool {
    matches!(
        state,
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | "minecraft:structure_void"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_pick_blocks_that_exist_in_the_target_version() {
        assert_eq!(
            nearest_block([142, 33, 33, 255], 3465),
            "minecraft:red_concrete"
        );
        assert_eq!(
            nearest_block([255, 255, 255, 60], 3465),
            "minecraft:white_stained_glass"
        );
        for &(name, rgb) in BLOCKS {
            let picked = nearest_block([rgb[0], rgb[1], rgb[2], 255], 2586);
            let picked = picked.trim_start_matches("minecraft:");
            assert_eq!(added_in(picked), 0, "{name} -> {picked}");
            assert!(!NEVER_PICKED.contains(&picked), "{name} -> {picked}");
        }
    }

    #[test]
    fn block_states_and_versions_parse() {
        assert!(is_block_state("minecraft:oak_log[axis=y]"));
        assert!(is_block_state("spb-revamped:wall/one"));
        for bad in ["steel", "Minecraft:Stone", "a:b[c]", "a:b[c=d", ":x", "x:"] {
            assert!(!is_block_state(bad), "{bad}");
        }
        assert_eq!(data_version("1.20.1"), Ok(DEFAULT_DATA_VERSION));
        assert_eq!(data_version("4189"), Ok(4189));
        assert!(data_version("1.99").is_err());
        assert_eq!(
            block_color("minecraft:stone_brick_stairs[half=top]"),
            block_color("minecraft:stone_bricks")
        );
        assert_eq!(block_color("minecraft:red_stained_glass")[3], 110);
    }
}
