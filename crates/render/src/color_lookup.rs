//! Three-dimensional RGB lookup tables for bitmap adjustment layers.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use base64::{engine::general_purpose::STANDARD, Engine as _};

/// Stored in the adjustment's effects list to select the LUT renderer.
pub const EFFECT_ID: &str = "bitmap_color_lookup";
/// Stores the validated domain and table in the shape's object data.
pub const DATA_KEY: &str = "bitmap.color_lookup";
/// The maximum input size for a .cube file.
pub const MAX_CUBE_BYTES: usize = 24 * 1024 * 1024;
const MAX_SIZE: usize = 65;
const VERSION: u8 = 1;
const HEADER_BYTES: usize = 2 + 6 * 4;
const MAX_ENCODED: usize = (HEADER_BYTES + MAX_SIZE.pow(3) * 12).div_ceil(3) * 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CubeError {
    FileTooLarge,
    Unsupported,
    Invalid,
}

impl std::fmt::Display for CubeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::FileTooLarge => "The LUT file is too large",
            Self::Unsupported => "The LUT must have one 3D table with an edge of 2 to 65 entries",
            Self::Invalid => "The LUT has invalid headers or entries",
        })
    }
}

impl std::error::Error for CubeError {}

/// Validate a .cube file and encode its RGB table for storage in a document.
pub fn encode_cube(bytes: &[u8]) -> Result<String, CubeError> {
    if bytes.len() > MAX_CUBE_BYTES {
        return Err(CubeError::FileTooLarge);
    }
    let source = std::str::from_utf8(bytes).map_err(|_| CubeError::Invalid)?;
    let mut size = None;
    let mut min = None;
    let mut max = None;
    let mut table = Vec::new();
    for line in source.trim_start_matches('\u{feff}').lines() {
        let line = line.split_once('#').map_or(line, |(part, _)| part);
        let mut words = line.split_ascii_whitespace();
        let Some(first) = words.next() else { continue };
        match first {
            "TITLE" if table.is_empty() => (),
            "LUT_3D_SIZE" if size.is_none() => {
                let n: usize = words
                    .next()
                    .and_then(|word| word.parse().ok())
                    .ok_or(CubeError::Invalid)?;
                if words.next().is_some() {
                    return Err(CubeError::Invalid);
                }
                if !(2..=MAX_SIZE).contains(&n) {
                    return Err(CubeError::Unsupported);
                }
                size = Some(n);
                table.reserve_exact(n.pow(3));
            }
            "LUT_1D_SIZE" | "LUT_1D_INPUT_RANGE" => return Err(CubeError::Unsupported),
            "DOMAIN_MIN" if table.is_empty() && min.is_none() => min = Some(triple(words)?),
            "DOMAIN_MAX" if table.is_empty() && max.is_none() => max = Some(triple(words)?),
            "LUT_3D_INPUT_RANGE" if table.is_empty() && min.is_none() && max.is_none() => {
                min = Some([number(words.next())?; 3]);
                max = Some([number(words.next())?; 3]);
                if words.next().is_some() {
                    return Err(CubeError::Invalid);
                }
            }
            _ => {
                let n = size.ok_or(CubeError::Invalid)?;
                if table.len() >= n.pow(3) {
                    return Err(CubeError::Invalid);
                }
                table.push(triple(std::iter::once(first).chain(words))?);
            }
        }
    }
    let size = size.ok_or(CubeError::Invalid)?;
    let min = min.unwrap_or([0.0; 3]);
    let max = max.unwrap_or([1.0; 3]);
    if table.len() != size.pow(3) || !valid_domain(min, max) {
        return Err(CubeError::Invalid);
    }
    let mut packed = Vec::with_capacity(HEADER_BYTES + table.len() * 12);
    packed.extend([VERSION, size as u8]);
    for value in min
        .into_iter()
        .chain(max)
        .chain(table.into_iter().flatten())
    {
        packed.extend(value.to_le_bytes());
    }
    Ok(STANDARD.encode(packed))
}

fn number(word: Option<&str>) -> Result<f32, CubeError> {
    word.and_then(|word| word.parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .ok_or(CubeError::Invalid)
}

fn triple<'a>(mut words: impl Iterator<Item = &'a str>) -> Result<[f32; 3], CubeError> {
    let result = [
        number(words.next())?,
        number(words.next())?,
        number(words.next())?,
    ];
    if words.next().is_some() {
        return Err(CubeError::Invalid);
    }
    Ok(result)
}

fn valid_domain(min: [f32; 3], max: [f32; 3]) -> bool {
    min.into_iter().zip(max).all(|(min, max)| {
        let span = max - min;
        span.is_finite() && span > 0.0
    })
}

struct Coordinate {
    low: usize,
    high: usize,
    fraction: f32,
}

pub(crate) struct Lut {
    table: Vec<[f32; 3]>,
    coordinates: [[Coordinate; 256]; 3],
}

impl Lut {
    fn decode(encoded: &str) -> Option<Self> {
        let bytes = STANDARD.decode(encoded).ok()?;
        let [VERSION, size, data @ ..] = bytes.as_slice() else {
            return None;
        };
        let size = usize::from(*size);
        if !(2..=MAX_SIZE).contains(&size) || bytes.len() != HEADER_BYTES + size.pow(3) * 12 {
            return None;
        }
        let mut rows = data.chunks_exact(12).map(|row| {
            let mut values = row.chunks_exact(4).map(|part| {
                let bytes = part.try_into().ok()?;
                let value = f32::from_le_bytes(bytes);
                value.is_finite().then_some(value)
            });
            Some([values.next()??, values.next()??, values.next()??])
        });
        let min = rows.next()??;
        let max = rows.next()??;
        if !valid_domain(min, max) {
            return None;
        }
        let table = rows.collect::<Option<Vec<_>>>()?;
        let coordinates = std::array::from_fn(|channel| {
            let stride = [1, size, size * size][channel];
            let start = min[channel];
            let span = max[channel] - start;
            std::array::from_fn(|value| {
                let unit = ((value as f32 / 255.0 - start) / span).clamp(0.0, 1.0);
                let position = unit * (size - 1) as f32;
                let lower = (position.floor() as usize).min(size - 2);
                Coordinate {
                    low: lower * stride,
                    high: (lower + 1) * stride,
                    fraction: position - lower as f32,
                }
            })
        });
        Some(Self { table, coordinates })
    }

    pub(crate) fn apply(&self, rgba: &mut [u8]) {
        for pixel in rgba.chunks_exact_mut(4) {
            let [r, g, b, alpha] = pixel else { continue };
            if *alpha == 0 {
                continue;
            }
            let [rl, gl, bl] = &self.coordinates;
            let r_at = &rl[usize::from(*r)];
            let g_at = &gl[usize::from(*g)];
            let b_at = &bl[usize::from(*b)];
            let at = |r, g, b| self.table.get(r + g + b).copied().unwrap_or_default();
            let in_red = |g, b| lerp(at(r_at.low, g, b), at(r_at.high, g, b), r_at.fraction);
            let in_green = |b| lerp(in_red(g_at.low, b), in_red(g_at.high, b), g_at.fraction);
            let value = lerp(in_green(b_at.low), in_green(b_at.high), b_at.fraction);
            let byte = |value: f32| (value * 255.0).round() as u8;
            *r = byte(value[0]);
            *g = byte(value[1]);
            *b = byte(value[2]);
        }
    }
}

fn lerp(a: [f32; 3], b: [f32; 3], fraction: f32) -> [f32; 3] {
    std::array::from_fn(|channel| a[channel] * (1.0 - fraction) + b[channel] * fraction)
}

struct CacheEntry {
    encoded: String,
    lut: Option<Arc<Lut>>,
}

/// Reuse packed tables across frames and copies of the same document.
pub(crate) fn cached(encoded: &str) -> Option<Arc<Lut>> {
    const MAX_TABLES: usize = 4;
    static CACHE: Mutex<VecDeque<CacheEntry>> = Mutex::new(VecDeque::new());
    if encoded.len() > MAX_ENCODED {
        return None;
    }
    let mut cache = CACHE.lock().ok()?;
    let entry = match cache.iter().position(|entry| entry.encoded == encoded) {
        Some(index) => cache.remove(index)?,
        None => CacheEntry {
            encoded: encoded.to_owned(),
            lut: Lut::decode(encoded).map(Arc::new),
        },
    };
    let lut = entry.lut.clone();
    cache.push_front(entry);
    cache.truncate(MAX_TABLES);
    lut
}

#[cfg(test)]
mod tests {
    use super::*;

    // Red increments along each adjacent pair of entries, then green and blue.
    const SWAP: &str = "0 0 0\n0 0 1\n0 1 0\n0 1 1\n1 0 0\n1 0 1\n1 1 0\n1 1 1\n";

    #[test]
    fn color_lookup_uses_red_fastest_and_interpolates_all_channels() {
        let cube =
            format!("\u{feff}# Color cube\r\nTITLE \"Swap red and blue\"\nLUT_3D_SIZE 2\n{SWAP}");
        let encoded = encode_cube(cube.as_bytes()).unwrap();
        let lut = cached(&encoded).unwrap();
        let again = cached(&encoded.to_owned()).unwrap();
        assert!(Arc::ptr_eq(&lut, &again));
        let mut rgba = [255, 0, 0, 192, 11, 124, 203, 82, 22, 110, 201, 0];
        lut.apply(&mut rgba);
        assert_eq!(rgba, [0, 0, 255, 192, 203, 124, 11, 82, 22, 110, 201, 0]);
    }

    #[test]
    fn color_lookup_supports_declared_input_ranges() {
        for domain in [
            "DOMAIN_MIN 0.25 0.25 0.25\nDOMAIN_MAX 0.75 0.75 0.75",
            "LUT_3D_INPUT_RANGE 0.25 0.75",
        ] {
            let cube = format!("LUT_3D_SIZE 2\n{domain}\n{SWAP}");
            let lut = Lut::decode(&encode_cube(cube.as_bytes()).unwrap()).unwrap();
            let mut rgba = [32, 128, 200, 255];
            lut.apply(&mut rgba);
            assert_eq!(rgba[0], 255);
            assert!((128..=129).contains(&rgba[1]));
            assert_eq!(rgba[2..], [0, 255]);
        }
    }

    #[test]
    fn color_lookup_rejects_invalid_dimensions_domain_and_entries() {
        for request in [
            b"LUT_1D_SIZE 2".as_slice(),
            b"LUT_3D_SIZE 66",
            b"LUT_3D_SIZE 1",
        ] {
            assert_eq!(encode_cube(request), Err(CubeError::Unsupported));
        }
        for cube in [
            "LUT_3D_SIZE 2\n0 0 0\n".to_string(),
            format!("LUT_3D_SIZE 2\nDOMAIN_MAX 1 1 0\n{SWAP}"),
            format!("LUT_3D_SIZE 2\n{SWAP}0 0 0"),
            format!("LUT_3D_SIZE 2\n{}", SWAP.replacen("0 0 0", "0 NaN 0", 1)),
        ] {
            assert_eq!(encode_cube(cube.as_bytes()), Err(CubeError::Invalid));
        }
        assert!(cached("Not packed data").is_none());
    }
}
