//! The single texture of an exported model: flat colours, existing images, or both together.

use crate::codecs::{crc32, inflate_zlib};
use crate::render::encode_rgba_png;
use std::collections::HashMap;

const MAX_PIXELS: usize = 1 << 26;

/// The sorted UV corners of an unwrapped part, as bits.
pub(super) type Layout = Vec<[u32; 2]>;

/// Where a face takes its colour from until [`Atlas::finish`] places everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// A rectangle of flat colour; UVs run `0..1` across it.
    Swatch(usize),
    /// An existing image; UVs run `0..1` across it, `v` down.
    Image(usize),
}

#[derive(Default)]
pub(super) struct Atlas {
    /// Only the colours matter, not the room to paint on them.
    pub flat: bool,
    swatches: Vec<([usize; 2], [u8; 4])>,
    shared: HashMap<[u8; 4], usize>,
    sheets: HashMap<(Layout, [u8; 4]), Source>,
    images: Vec<Vec<u8>>,
}

/// The finished PNG and, per source, the pixel rectangle `[x, y, w, h]` it landed on.
pub(super) struct Packed {
    pub png: Vec<u8>,
    pub size: [usize; 2],
    colors: Vec<[u8; 4]>,
    swatches: Vec<[f64; 4]>,
    images: Vec<[f64; 4]>,
}

impl Packed {
    /// Pixel position of a source-relative UV.
    pub fn place(&self, source: Source, uv: [f64; 2]) -> [f64; 2] {
        let [x, y, w, h] = match source {
            Source::Swatch(i) => self.swatches[i],
            Source::Image(i) => self.images[i],
        };
        [x + uv[0] * w, y + uv[1] * h]
    }

    /// The flat colour of a source, unless it is an image.
    pub fn color(&self, source: Source) -> Option<[u8; 4]> {
        match source {
            Source::Swatch(i) => self.colors.get(i).copied(),
            Source::Image(_) => None,
        }
    }
}

impl Atlas {
    /// A rectangle of its own for one cube side, so it can be painted over later.
    pub fn swatch(&mut self, size: [usize; 2], color: [u8; 4]) -> Source {
        let size = if self.flat { [1; 2] } else { size };
        self.swatches.push((size, color));
        Source::Swatch(self.swatches.len() - 1)
    }

    /// The blank sheet of an unwrapped part. Parts with the same layout, such as mirrored limbs, share it.
    pub fn sheet(&mut self, layout: Layout, size: [usize; 2], color: [u8; 4]) -> Source {
        if let Some(&found) = self.sheets.get(&(layout.clone(), color)) {
            return found;
        }
        let source = self.swatch(size, color);
        self.sheets.insert((layout, color), source);
        source
    }

    /// One small patch for every face of the same colour.
    pub fn shared(&mut self, mut color: [u8; 4]) -> Source {
        // Smooth vertex colours would otherwise need one patch per face.
        if self.shared.len() >= 1024 && !self.shared.contains_key(&color) {
            color = color.map(|c| c & 0xF0 | c >> 4);
        }
        if let Some(&i) = self.shared.get(&color) {
            return Source::Swatch(i);
        }
        let source = self.swatch([2, 2], color);
        self.shared.insert(color, self.swatches.len() - 1);
        source
    }

    pub fn image(&mut self, png: &[u8]) -> Source {
        let found = self.images.iter().position(|i| i == png);
        Source::Image(found.unwrap_or_else(|| {
            self.images.push(png.to_vec());
            self.images.len() - 1
        }))
    }

    /// State to return to with [`Self::rewind`]; shared patches must not be added in between.
    pub fn mark(&self) -> [usize; 2] {
        [self.swatches.len(), self.images.len()]
    }

    pub fn rewind(&mut self, [swatches, images]: [usize; 2]) {
        self.swatches.truncate(swatches);
        self.images.truncate(images);
    }

    pub fn finish(self) -> Result<Packed, String> {
        // One untouched image keeps its bytes.
        if let ([png], true) = (&self.images[..], self.swatches.is_empty()) {
            let size = png_size(png).ok_or("texture is not a PNG image")?;
            return Ok(Packed {
                png: png.clone(),
                size,
                colors: Vec::new(),
                swatches: Vec::new(),
                images: vec![[0.0, 0.0, size[0] as f64, size[1] as f64]],
            });
        }
        let decoded = self.images.iter().map(|png| decode_png(png));
        let decoded: Vec<([usize; 2], Vec<u8>)> = decoded.collect::<Result<_, _>>()?;
        let sizes: Vec<[usize; 2]> = decoded
            .iter()
            .map(|d| d.0)
            .chain(self.swatches.iter().map(|s| s.0))
            .collect();
        let (size, spots) = shelves(&sizes)?;
        let mut rgba = vec![0u8; size[0] * size[1] * 4];
        for (i, (&[w, h], &[x, y])) in sizes.iter().zip(&spots).enumerate() {
            for row in 0..h {
                let to = ((y + row) * size[0] + x) * 4;
                let line = &mut rgba[to..to + w * 4];
                match decoded.get(i) {
                    Some((_, pixels)) => line.copy_from_slice(&pixels[row * w * 4..][..w * 4]),
                    None => {
                        let color = self.swatches[i - decoded.len()].1;
                        line.chunks_exact_mut(4)
                            .for_each(|p| p.copy_from_slice(&color));
                    }
                }
            }
        }
        let mut rects: Vec<[f64; 4]> = sizes
            .iter()
            .zip(&spots)
            .map(|(s, p)| [p[0] as f64, p[1] as f64, s[0] as f64, s[1] as f64])
            .collect();
        let swatches = rects.split_off(decoded.len());
        Ok(Packed {
            png: encode_rgba_png(size[0], size[1], &rgba),
            size,
            colors: self.swatches.iter().map(|s| s.1).collect(),
            swatches,
            images: rects,
        })
    }
}

/// Place rectangles in rows, tallest first, inside a power-of-two sheet.
fn shelves(sizes: &[[usize; 2]]) -> Result<([usize; 2], Vec<[usize; 2]>), String> {
    let area: usize = sizes.iter().map(|s| s[0] * s[1]).sum();
    let widest = sizes.iter().map(|s| s[0]).max().unwrap_or(1);
    let width = widest
        .max((area as f64).sqrt().ceil() as usize)
        .max(16)
        .next_power_of_two();
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i][1]));
    let mut spots = vec![[0, 0]; sizes.len()];
    let (mut x, mut y, mut row) = (0, 0, 0);
    for i in order {
        let [w, h] = sizes[i];
        if x + w > width {
            y += row;
            (x, row) = (0, 0);
        }
        spots[i] = [x, y];
        x += w;
        row = row.max(h);
    }
    let height = (y + row).max(16).next_power_of_two();
    if width * height > MAX_PIXELS {
        return Err(format!("texture of {width} x {height} pixels is too large"));
    }
    Ok(([width, height], spots))
}

/// Text chunk that marks a file as ours: `tEXt`, `Sculta`, then the checksum of all before it.
const MARK: &[u8] = b"tEXtSculta\0";

/// Add the mark in front of the closing chunk.
pub(super) fn sign(mut png: Vec<u8>) -> Vec<u8> {
    if is_signed(&png) || !png.ends_with(b"\0\0\0\0IEND\xAE\x42\x60\x82") {
        return png;
    }
    let end = png.split_off(png.len() - 12);
    let mut chunk = MARK.to_vec();
    chunk.extend_from_slice(format!("{:08x}", crc32(&png)).as_bytes());
    png.extend_from_slice(&(chunk.len() as u32 - 4).to_be_bytes());
    png.extend_from_slice(&chunk);
    png.extend_from_slice(&crc32(&chunk).to_be_bytes());
    png.extend_from_slice(&end);
    png
}

/// Whether Sculta wrote this PNG and nothing has changed it since.
pub(super) fn is_signed(png: &[u8]) -> bool {
    // Length, mark, eight digits and checksum, then the closing chunk.
    let Some(at) = png.len().checked_sub(12 + 4 + MARK.len() + 8 + 4) else {
        return false;
    };
    let digits = png[at + 4..].strip_prefix(MARK).and_then(|d| d.get(..8));
    digits.is_some_and(|d| d == format!("{:08x}", crc32(&png[..at])).as_bytes())
}

pub(super) fn png_size(png: &[u8]) -> Option<[usize; 2]> {
    let head = png.strip_prefix(b"\x89PNG\r\n\x1a\n")?.get(..16)?;
    let int = |i: usize| u32::from_be_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
    (&head[4..8] == b"IHDR").then(|| [int(8) as usize, int(12) as usize])
}

/// A stand-in for a missing texture, in a pale colour of its own.
pub(super) fn plain(name: &str, [w, h]: [usize; 2]) -> Vec<u8> {
    let [r, g, b, _] = crc32(name.as_bytes()).to_le_bytes().map(|c| c / 3 + 160);
    encode_rgba_png(w, h, &[r, g, b, 255].repeat(w * h))
}

/// Decode a non-interlaced PNG to RGBA8.
pub(super) fn decode_png(png: &[u8]) -> Result<([usize; 2], Vec<u8>), String> {
    let bad = || "damaged PNG texture".to_string();
    let [w, h] = png_size(png).ok_or("texture is not a PNG image")?;
    if w == 0 || h == 0 || w.saturating_mul(h) > MAX_PIXELS {
        return Err(bad());
    }
    let (mut idat, mut palette, mut alpha) = (Vec::new(), &png[..0], &png[..0]);
    let mut at = 8;
    while let Some(head) = png.get(at..at + 8) {
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let data = png.get(at + 8..at + 8 + len).ok_or_else(bad)?;
        match &head[4..] {
            b"IDAT" => idat.extend_from_slice(data),
            b"PLTE" => palette = data,
            b"tRNS" => alpha = data,
            b"IEND" => break,
            _ => {}
        }
        at += len + 12;
    }
    let (&[depth, color, _, _, interlace], idat) = (
        png.get(24..29)
            .and_then(|b| b.first_chunk())
            .ok_or_else(bad)?,
        idat,
    );
    let channels = match color {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return Err(bad()),
    };
    if interlace != 0 || !matches!(depth, 1 | 2 | 4 | 8 | 16) {
        return Err("interlaced PNG textures are not supported; save the texture again".into());
    }
    let bits = channels * usize::from(depth);
    let (stride, bpp) = ((w * bits).div_ceil(8), bits.div_ceil(8));
    let mut raw = inflate_zlib(&idat, (stride + 1) * h)?;
    if raw.len() != (stride + 1) * h {
        return Err(bad());
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    let mut above = vec![0u8; stride];
    for line in raw.chunks_exact_mut(stride + 1) {
        let (filter, line) = line.split_first_mut().ok_or_else(bad)?;
        for i in 0..stride {
            let left = if i >= bpp { line[i - bpp] } else { 0 };
            let corner = if i >= bpp { above[i - bpp] } else { 0 };
            let up = above[i];
            let add = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => {
                    let (a, b, c) = (i16::from(left), i16::from(up), i16::from(corner));
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc {
                        left
                    } else if pb <= pc {
                        up
                    } else {
                        corner
                    }
                }
                _ => return Err(bad()),
            };
            line[i] = line[i].wrapping_add(add);
        }
        above.copy_from_slice(line);
        // Sample `i` of the row, as stored; 16-bit samples keep their high byte.
        let sample = |i: usize| match depth {
            8 => line[i],
            16 => line[i * 2],
            d => {
                let d = usize::from(d);
                line[i * d / 8] >> (8 - d - i * d % 8) & ((1 << d) - 1)
            }
        };
        let full = if depth < 8 {
            255 / ((1 << depth) - 1)
        } else {
            1
        };
        for x in 0..w {
            let s = |c: usize| sample(x * channels + c);
            rgba.extend_from_slice(&match color {
                0 => {
                    let g = s(0);
                    let clear = depth <= 8 && alpha.get(1) == Some(&g);
                    [g * full, g * full, g * full, if clear { 0 } else { 255 }]
                }
                2 => [s(0), s(1), s(2), 255],
                3 => {
                    let i = usize::from(s(0));
                    let p = palette.get(i * 3..i * 3 + 3).ok_or_else(bad)?;
                    [p[0], p[1], p[2], alpha.get(i).copied().unwrap_or(255)]
                }
                4 => [s(0), s(0), s(0), s(1)],
                _ => [s(0), s(1), s(2), s(3)],
            });
        }
    }
    Ok(([w, h], rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_and_colours_share_one_sheet() {
        let picture: Vec<u8> = (0..20 * 9 * 4).map(|i| (i * 7 % 251) as u8 | 1).collect();
        let png = encode_rgba_png(20, 9, &picture);
        assert_eq!(decode_png(&png), Ok(([20, 9], picture.clone())));

        let signed = sign(png.clone());
        assert!(is_signed(&signed) && !is_signed(&png));
        assert_eq!(decode_png(&signed), Ok(([20, 9], picture.clone())));
        let mut painted = signed;
        painted[60] ^= 1;
        assert!(!is_signed(&painted));

        let mut only = Atlas::default();
        assert_eq!(only.image(&png), only.image(&png));
        assert_eq!(
            only.finish().expect("pack").png,
            png,
            "one image is passed through"
        );

        let mut both = Atlas::default();
        let (image, red) = (both.image(&png), both.shared([200, 10, 20, 255]));
        assert_eq!(both.shared([200, 10, 20, 255]), red);
        let packed = both.finish().expect("pack");
        let ([w, _], rgba) = decode_png(&packed.png).expect("decode");
        let texel = |[x, y]: [f64; 2]| &rgba[(y as usize * w + x as usize) * 4..][..4];
        assert_eq!(texel(packed.place(red, [0.5, 0.5])), [200, 10, 20, 255]);
        assert_eq!(texel(packed.place(image, [0.0, 0.0])), &picture[..4]);
        assert_eq!(
            texel(packed.place(image, [0.96, 0.95])),
            &picture[picture.len() - 4..]
        );
    }
}
