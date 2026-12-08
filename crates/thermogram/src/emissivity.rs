//! An emissivity image: one emissivity per pixel of a thermogram, for a scene of many surfaces
//! (`docs/measurements.md`, Emissivity image).
//!
//! Read from:
//! * **TIFF**: one sample per pixel. Floating-point samples are the emissivity; 8- and 16-bit integer samples are a
//!   fraction of their largest value (255 or 65 535 is 1).
//! * **PNG**: 8- or 16-bit grayscale, a fraction of the largest value as for TIFF.
//! * **CSV**: one row of the image per line, as [`crate::compare::read_csv`] reads temperatures (separators, header
//!   lines, a decimal comma).
//!
//! A pixel without an emissivity (an empty field or `NaN`, or 0) is read with the image's. Any other value must be
//! from [`LOWEST`] to 1, as a local emissivity; an image with a value outside that is refused, saying how many and
//! where the first is. An image of a size other than the one asked for is refused before its pixels are decoded.

use std::collections::HashMap;
use std::io::Cursor;

use tiff::decoder::{Decoder, DecodingResult, Limits};

use crate::radiometry::Converter;
use crate::{Error, MAX_FILE_LEN, Result, Thermogram, Unit, checked_pixels};

/// The lowest emissivity a pixel may have, as for a measurement's local one.
pub const LOWEST: f32 = 0.01;

/// One emissivity per pixel, row by row; `NaN` where the image's is taken.
#[derive(Debug, Clone, PartialEq)]
pub struct EmissivityImage {
    pub width: usize,
    pub height: usize,
    pub values: Vec<f32>,
}

impl EmissivityImage {
    /// An emissivity image of `values`, row by row: each `NaN` (the image's emissivity) or from [`LOWEST`] to 1. A 0 is
    /// taken as `NaN`.
    pub fn new(width: usize, height: usize, mut values: Vec<f32>) -> Result<Self> {
        let n = checked_pixels(width, height)?;
        if values.len() != n {
            return Err(Error::Malformed(format!("{} emissivities for {width}×{height} pixels", values.len())));
        }
        let mut bad = 0usize;
        let mut first = None;
        for (i, v) in values.iter_mut().enumerate() {
            if *v == 0.0 {
                *v = f32::NAN;
            } else if !v.is_nan() && !(LOWEST..=1.0).contains(v) {
                bad += 1;
                first.get_or_insert((i, *v));
            }
        }
        if let Some((i, v)) = first {
            let w = width.max(1);
            return Err(Error::Malformed(format!(
                "{bad} pixel{} with an emissivity outside {LOWEST}–1 (the first at x {}, y {}: {v})",
                if bad == 1 { "" } else { "s" },
                i % w,
                i / w
            )));
        }
        Ok(Self { width, height, values })
    }

    /// How many pixels have an emissivity of their own.
    pub fn given(&self) -> usize {
        self.values.iter().filter(|v| v.is_finite()).count()
    }

    /// The smallest and largest emissivity given, if any.
    pub fn range(&self) -> Option<(f32, f32)> {
        self.values.iter().filter(|v| v.is_finite()).fold(None, |r, &v| Some(r.map_or((v, v), |(a, b): (f32, f32)| (a.min(v), b.max(v)))))
    }

    /// The emissivity of pixel (`x`, `y`), where it gives one.
    pub fn at(&self, x: usize, y: usize) -> Option<f32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.values.get(y.checked_mul(self.width)?.checked_add(x)?).copied().filter(|v| v.is_finite())
    }
}

/// Reads an emissivity image of `size` (width, height: the thermogram's); `name` (the file's name) tells CSV from an
/// image by its extension (`.csv`, `.txt`), else the content tells TIFF from PNG.
pub fn read(data: &[u8], name: &str, size: (usize, usize)) -> Result<EmissivityImage> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".csv") || lower.ends_with(".txt") {
        let r = crate::compare::read_csv(data, Unit::Celsius)?;
        sized((r.width, r.height), size)?;
        return EmissivityImage::new(r.width, r.height, r.celsius);
    }
    match data.get(..4) {
        Some(b"II*\0" | b"MM\0*") => read_tiff(data, size),
        Some([0x89, b'P', b'N', b'G']) => read_png(data, size),
        _ => Err(Error::NotThermal("not an emissivity image: use a single-band TIFF, a grayscale PNG or a CSV file".to_owned())),
    }
}

/// An image of `found` pixels is the `wanted` size.
fn sized(found: (usize, usize), wanted: (usize, usize)) -> Result<()> {
    if found == wanted { Ok(()) } else { Err(Error::Malformed(format!("{}×{} pixels; the image is {}×{}", found.0, found.1, wanted.0, wanted.1))) }
}

fn read_tiff(data: &[u8], size: (usize, usize)) -> Result<EmissivityImage> {
    let err = |e: tiff::TiffError| Error::Image(format!("TIFF: {e}"));
    if crate::plain::is_uncertainty_map(Cursor::new(data)) {
        return Err(Error::NotThermal("this TIFF is planck's uncertainty map, not emissivities".to_owned()));
    }
    let mut limits = Limits::default();
    limits.decoding_buffer_size = usize::try_from(MAX_FILE_LEN).unwrap_or(usize::MAX);
    let mut decoder = Decoder::new(Cursor::new(data)).map_err(err)?.with_limits(limits);
    let (w, h) = decoder.dimensions().map_err(err)?;
    let (width, height) = (crate::bytes::us(w), crate::bytes::us(h));
    // Before its pixels are decoded: a small file may declare a huge image.
    sized((width, height), size)?;
    checked_pixels(width, height)?;
    match decoder.colortype().map_err(err)? {
        tiff::ColorType::Gray(_) => {}
        other => return Err(Error::NotThermal(format!("TIFF is not single-band ({other:?})"))),
    }
    #[allow(clippy::cast_possible_truncation)] // emissivities fit f32
    let values: Vec<f32> = match decoder.read_image().map_err(err)? {
        DecodingResult::F32(v) => v,
        DecodingResult::F64(v) => v.into_iter().map(|e| e as f32).collect(),
        DecodingResult::U8(v) => v.into_iter().map(|e| f32::from(e) / f32::from(u8::MAX)).collect(),
        DecodingResult::U16(v) => v.into_iter().map(|e| f32::from(e) / f32::from(u16::MAX)).collect(),
        _ => return Err(Error::Unsupported("TIFF sample type (use floating point, or 8- or 16-bit integers)".to_owned())),
    };
    EmissivityImage::new(width, height, values)
}

fn read_png(data: &[u8], size: (usize, usize)) -> Result<EmissivityImage> {
    // The size its header declares (IHDR, first), before its pixels are decoded.
    let be = |at: usize| data.get(at..at + 4).and_then(|b| <[u8; 4]>::try_from(b).ok()).map(u32::from_be_bytes);
    if data.get(12..16) == Some(b"IHDR")
        && let (Some(w), Some(h)) = (be(16), be(20))
    {
        sized((crate::bytes::us(w), crate::bytes::us(h)), size)?;
    }
    let (width, height, values): (u32, u32, Vec<f32>) = match crate::flir::decode_image(data)? {
        image::DynamicImage::ImageLuma8(g) => (g.width(), g.height(), g.into_raw().into_iter().map(|e| f32::from(e) / f32::from(u8::MAX)).collect()),
        image::DynamicImage::ImageLuma16(g) => {
            (g.width(), g.height(), g.into_raw().into_iter().map(|e| f32::from(e) / f32::from(u16::MAX)).collect())
        }
        _ => return Err(Error::NotThermal("PNG is not grayscale (8 or 16 bits, without alpha)".to_owned())),
    };
    let (width, height) = (crate::bytes::us(width), crate::bytes::us(height));
    sized((width, height), size)?;
    EmissivityImage::new(width, height, values)
}

impl Thermogram {
    /// The thermogram with each pixel the emissivity image gives one for recomputed with that emissivity (the
    /// image's other parameters); the other pixels as they are. `None` where temperatures can't be recomputed (no raw
    /// values or no parameters) or the sizes differ.
    pub fn with_emissivity_image(&self, e: &EmissivityImage) -> Option<Thermogram> {
        let r = self.metadata.radiometry.filter(|_| self.is_radiometric())?;
        let raw = self.raw.as_deref()?;
        if (e.width, e.height) != (self.width, self.height) {
            return None;
        }
        let mut t = self.clone();
        // One converter per distinct emissivity, kept for the next pixel with it: an image of a few surfaces has a
        // few. At most CONVERTERS are kept (an image of many distinct values would keep one per pixel); past that, a
        // new one is made for its pixel and let go of.
        const CONVERTERS: usize = 4096;
        let make = |eps: f32| {
            let mut p = r;
            p.emissivity = f64::from(eps);
            p.is_usable().then(|| p.converter())
        };
        let mut converters: HashMap<u32, Option<Converter>> = HashMap::new();
        for ((c, &s), &eps) in t.celsius.iter_mut().zip(raw).zip(&e.values) {
            if !eps.is_finite() {
                continue;
            }
            let conv = match converters.get(&eps.to_bits()) {
                Some(k) => *k,
                None => {
                    let k = make(eps);
                    if converters.len() < CONVERTERS {
                        converters.insert(eps.to_bits(), k);
                    }
                    k
                }
            };
            #[allow(clippy::cast_possible_truncation)] // temperatures fit f32
            let v = conv.map_or(f32::NAN, |k| k.celsius(f64::from(s)) as f32);
            // A temperature too large for f32 is none, not infinite.
            *c = if v.is_finite() { v } else { f32::NAN };
        }
        Some(t)
    }
}
