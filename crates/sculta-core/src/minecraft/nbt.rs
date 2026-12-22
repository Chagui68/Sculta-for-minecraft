//! Named Binary Tag (big-endian, Java edition) reader and writer, with gzip.

use crate::codecs::{crc32, inflate_raw};
use crate::render::deflate_fixed;

/// Largest decompressed NBT document accepted on import.
const MAX_NBT_BYTES: usize = 128 * 1024 * 1024;
const MAX_NBT_DEPTH: usize = 64;

/// One NBT value. Compounds keep their field order.
#[derive(Debug, Clone, PartialEq)]
pub enum Nbt {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List(Vec<Nbt>),
    Compound(Vec<(String, Nbt)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Nbt {
    /// Field of a compound, if this is a compound that has it.
    pub fn get(&self, key: &str) -> Option<&Nbt> {
        match self {
            Self::Compound(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Any integer tag, widened.
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Byte(v) => Some(i64::from(v)),
            Self::Short(v) => Some(i64::from(v)),
            Self::Int(v) => Some(i64::from(v)),
            Self::Long(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Nbt]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    const fn id(&self) -> u8 {
        match self {
            Self::Byte(_) => 1,
            Self::Short(_) => 2,
            Self::Int(_) => 3,
            Self::Long(_) => 4,
            Self::Float(_) => 5,
            Self::Double(_) => 6,
            Self::ByteArray(_) => 7,
            Self::String(_) => 8,
            Self::List(_) => 9,
            Self::Compound(_) => 10,
            Self::IntArray(_) => 11,
            Self::LongArray(_) => 12,
        }
    }

    fn write_payload(&self, out: &mut Vec<u8>) -> Result<(), String> {
        let len = |n: usize| i32::try_from(n).map_err(|_| "NBT array too long".to_string());
        match self {
            Self::Byte(v) => out.extend_from_slice(&v.to_be_bytes()),
            Self::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
            Self::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
            Self::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
            Self::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
            Self::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
            Self::ByteArray(v) => {
                out.extend_from_slice(&len(v.len())?.to_be_bytes());
                out.extend_from_slice(v);
            }
            Self::String(s) => write_string(s, out)?,
            Self::List(items) => {
                let id = items.first().map_or(0, Self::id);
                if items.iter().any(|i| i.id() != id) {
                    return Err("NBT list mixes tag types".into());
                }
                out.push(id);
                out.extend_from_slice(&len(items.len())?.to_be_bytes());
                for item in items {
                    item.write_payload(out)?;
                }
            }
            Self::Compound(fields) => {
                for (key, value) in fields {
                    out.push(value.id());
                    write_string(key, out)?;
                    value.write_payload(out)?;
                }
                out.push(0);
            }
            Self::IntArray(v) => {
                out.extend_from_slice(&len(v.len())?.to_be_bytes());
                for i in v {
                    out.extend_from_slice(&i.to_be_bytes());
                }
            }
            Self::LongArray(v) => {
                out.extend_from_slice(&len(v.len())?.to_be_bytes());
                for i in v {
                    out.extend_from_slice(&i.to_be_bytes());
                }
            }
        }
        Ok(())
    }
}

/// Java's modified UTF-8: NUL as two bytes, supplementary characters as surrogate pairs.
fn write_string(s: &str, out: &mut Vec<u8>) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(s.len());
    for unit in s.encode_utf16() {
        match unit {
            1..=0x7F => bytes.push(unit as u8),
            0 | 0x80..=0x7FF => {
                bytes.extend_from_slice(&[0xC0 | (unit >> 6) as u8, 0x80 | (unit & 0x3F) as u8]);
            }
            _ => bytes.extend_from_slice(&[
                0xE0 | (unit >> 12) as u8,
                0x80 | ((unit >> 6) & 0x3F) as u8,
                0x80 | (unit & 0x3F) as u8,
            ]),
        }
    }
    let len = u16::try_from(bytes.len()).map_err(|_| "NBT string too long".to_string())?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&bytes);
    Ok(())
}

/// Serialize a named root compound and gzip it, the form every structure file uses on disk.
pub fn write_gzip(name: &str, root: &Nbt) -> Result<Vec<u8>, String> {
    let mut raw = vec![root.id()];
    write_string(name, &mut raw)?;
    root.write_payload(&mut raw)?;
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF];
    out.extend_from_slice(&deflate_fixed(&raw));
    out.extend_from_slice(&crc32(&raw).to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    Ok(out)
}

fn gunzip(data: &[u8]) -> Result<Vec<u8>, String> {
    let bad = || "truncated gzip data".to_string();
    if data.len() < 18 || data[2] != 8 {
        return Err("invalid gzip header".into());
    }
    let flags = data[3];
    let mut at = 10usize;
    if flags & 4 != 0 {
        let n = usize::from(*data.get(at).ok_or_else(bad)?)
            | usize::from(*data.get(at + 1).ok_or_else(bad)?) << 8;
        at += 2 + n;
    }
    for flag in [8, 16] {
        if flags & flag != 0 {
            let end = data.get(at..).and_then(|d| d.iter().position(|&b| b == 0));
            at += end.ok_or_else(bad)? + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    let trailer = data.len() - 8;
    let raw = inflate_raw(data.get(at..trailer).ok_or_else(bad)?, MAX_NBT_BYTES)?;
    if crc32(&raw).to_le_bytes() != data[trailer..trailer + 4] {
        return Err("gzip checksum mismatch".into());
    }
    Ok(raw)
}

/// Parse a gzipped or plain NBT document into its root name and value.
pub fn read(data: &[u8]) -> Result<(String, Nbt), String> {
    let unzipped;
    let data = if data.starts_with(&[0x1F, 0x8B]) {
        unzipped = gunzip(data)?;
        &unzipped[..]
    } else {
        data
    };
    let mut reader = Reader { data, at: 0 };
    let id = reader.u8()?;
    if id != 10 {
        return Err("not an NBT document (expected a root compound)".into());
    }
    let name = reader.string()?;
    let value = reader.payload(id, 0)?;
    Ok((name, value))
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.data.len());
        let end = end.ok_or_else(|| "truncated NBT data".to_string())?;
        let slice = &self.data[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.array::<1>()?[0])
    }

    /// An element count whose elements (at least `width` bytes each) fit in the remaining data.
    fn count(&mut self, width: usize) -> Result<usize, String> {
        let n = usize::try_from(i32::from_be_bytes(self.array()?)).unwrap_or(0);
        if n.saturating_mul(width) > self.data.len() - self.at {
            return Err("truncated NBT array".into());
        }
        Ok(n)
    }

    fn string(&mut self) -> Result<String, String> {
        let n = usize::from(u16::from_be_bytes(self.array()?));
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }

    fn payload(&mut self, id: u8, depth: usize) -> Result<Nbt, String> {
        if depth > MAX_NBT_DEPTH {
            return Err("NBT nesting too deep".into());
        }
        Ok(match id {
            1 => Nbt::Byte(i8::from_be_bytes(self.array()?)),
            2 => Nbt::Short(i16::from_be_bytes(self.array()?)),
            3 => Nbt::Int(i32::from_be_bytes(self.array()?)),
            4 => Nbt::Long(i64::from_be_bytes(self.array()?)),
            5 => Nbt::Float(f32::from_be_bytes(self.array()?)),
            6 => Nbt::Double(f64::from_be_bytes(self.array()?)),
            7 => {
                let n = self.count(1)?;
                Nbt::ByteArray(self.take(n)?.to_vec())
            }
            8 => Nbt::String(self.string()?),
            9 => {
                let item = self.u8()?;
                // An empty list may declare any element type, End included.
                let n = self.count(usize::from(item != 0))?;
                if item == 0 && n > 0 {
                    return Err("NBT list of End tags".into());
                }
                let mut items = Vec::new();
                for _ in 0..n {
                    items.push(self.payload(item, depth + 1)?);
                }
                Nbt::List(items)
            }
            10 => {
                let mut fields = Vec::new();
                loop {
                    let field = self.u8()?;
                    if field == 0 {
                        break;
                    }
                    let key = self.string()?;
                    fields.push((key, self.payload(field, depth + 1)?));
                }
                Nbt::Compound(fields)
            }
            11 => {
                let n = self.count(4)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(i32::from_be_bytes(self.array()?));
                }
                Nbt::IntArray(v)
            }
            12 => {
                let n = self.count(8)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(i64::from_be_bytes(self.array()?));
                }
                Nbt::LongArray(v)
            }
            other => return Err(format!("unknown NBT tag type {other}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tag_survives_a_gzip_round_trip() {
        let root = Nbt::Compound(vec![
            ("b".into(), Nbt::Byte(-3)),
            ("s".into(), Nbt::Short(-300)),
            ("i".into(), Nbt::Int(70_000)),
            ("l".into(), Nbt::Long(i64::MIN)),
            ("f".into(), Nbt::Float(1.5)),
            ("d".into(), Nbt::Double(-2.25)),
            (
                "ba".into(),
                Nbt::ByteArray((0..=255).cycle().take(5000).collect()),
            ),
            ("ñ".into(), Nbt::String("minecraft:stone".into())),
            ("empty".into(), Nbt::List(vec![])),
            ("list".into(), Nbt::List(vec![Nbt::Int(1), Nbt::Int(2)])),
            ("ia".into(), Nbt::IntArray(vec![1, -1])),
            ("la".into(), Nbt::LongArray(vec![i64::MAX, 0])),
        ]);
        let bytes = write_gzip("root", &root).expect("write");
        assert_eq!(read(&bytes).expect("read"), ("root".to_string(), root));
    }

    #[test]
    fn damaged_input_is_an_error_not_a_panic() {
        let root = Nbt::Compound(vec![("x".into(), Nbt::List(vec![Nbt::Int(1); 40]))]);
        let good = write_gzip("", &root).expect("write");
        for cut in 0..good.len() {
            assert!(read(&good[..cut]).is_err(), "cut at {cut}");
        }
        // A list that claims two billion entries must not allocate them.
        let bomb = [10, 0, 0, 9, 0, 1, b'x', 3, 0x7F, 0xFF, 0xFF, 0xFF];
        assert!(read(&bomb).is_err());
        assert!(write_gzip("", &Nbt::List(vec![Nbt::Int(1), Nbt::Byte(1)])).is_err());
    }
}
