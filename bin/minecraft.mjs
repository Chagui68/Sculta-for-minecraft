import { extname } from "node:path";

/** Lowercase extension without its dot, double ones such as `geo.json` counting as one. */
export function exportExt(path) {
  const double = /\.(geo\.json|animation\.json|rig\.json|datapack\.zip|preview\.html)$/i.exec(path);
  return double ? double[1].toLowerCase() : extname(path).slice(1).toLowerCase();
}

export const NO_TEXTURE =
  "the WASM build does not write the texture of .json and .geo.json models; use .bbmodel, which embeds it, or the native sculta binary";
