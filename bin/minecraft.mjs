import { extname } from "node:path";

/** Lowercase extension without its dot, `geo.json` counting as one. */
export function exportExt(path) {
  return path.toLowerCase().endsWith(".geo.json") ? "geo.json" : extname(path).slice(1).toLowerCase();
}

export const NO_TEXTURE =
  "the WASM build does not write the texture of .json and .geo.json models; use .bbmodel, which embeds it, or the native sculta binary";
