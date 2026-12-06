//! Plain thermal data: single-band TIFF and 16-bit grayscale PNG.
//!
//! * **TIFF**: one sample per pixel. Floating-point samples are °C. 16-bit integer samples are centikelvin,
//!   as in the PNG below. planck writes 32-bit float °C, with `NaN` where there is no temperature.
//! * **PNG**: 16-bit grayscale, each sample in centikelvin (`value / 100 − 273.15` °C), so 0.01 K steps
//!   from 0 K to 655.35 K (382.2 °C). Pixels without a temperature, or outside that span, are written as 0
//!   and read back as no temperature.

use std::io::Cursor;
use std::path::Path;

use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::encoder::{TiffEncoder, colortype};

use crate::{Error, MAX_FILE_LEN, Result, SourceFormat, Thermogram, checked_pixels};

const KELVIN: f32 = 273.15;

fn tiff_err(e: impl std::fmt::Display) -> Error {
    Error::Image(format!("TIFF: {e}"))
}

/// Reads a single-band TIFF.
pub fn read_tiff(data: &[u8]) -> Result<Thermogram> {
    let mut limits = Limits::default();
    limits.decoding_buffer_size = usize::try_from(MAX_FILE_LEN).unwrap_or(usize::MAX);
    let mut decoder = Decoder::new(Cursor::new(data)).map_err(tiff_err)?.with_limits(limits);
    let (w, h) = decoder.dimensions().map_err(tiff_err)?;
    let (width, height) = (crate::bytes::us(w), crate::bytes::us(h));
    let n = checked_pixels(width, height)?;
    match decoder.colortype().map_err(tiff_err)? {
        tiff::ColorType::Gray(_) => {}
        other => return Err(Error::NotThermal(format!("TIFF is not single-band ({other:?})"))),
    }
    #[allow(clippy::cast_possible_truncation)] // temperatures fit f32
    let celsius: Vec<f32> = match decoder.read_image().map_err(tiff_err)? {
        DecodingResult::F32(v) => v,
        DecodingResult::F64(v) => v.into_iter().map(|t| t as f32).collect(),
        DecodingResult::U16(v) => v.into_iter().map(centikelvin_to_celsius).collect(),
        _ => return Err(Error::Unsupported("TIFF sample type (use 32-bit float °C or 16-bit centikelvin)".to_owned())),
    };
    if celsius.len() != n {
        return Err(Error::Malformed(format!("TIFF has {} samples for {width}×{height} pixels", celsius.len())));
    }
    Thermogram::new(width, height, celsius, SourceFormat::Tiff)
}

/// Reads a 16-bit grayscale PNG in centikelvin.
pub fn read_png16(data: &[u8]) -> Result<Thermogram> {
    let img = crate::flir::decode_image(data)?;
    let image::DynamicImage::ImageLuma16(gray) = img else {
        return Err(Error::NotThermal("PNG is not 16-bit grayscale".to_owned()));
    };
    let (width, height) = (crate::bytes::us(gray.width()), crate::bytes::us(gray.height()));
    let celsius = gray.into_raw().into_iter().map(centikelvin_to_celsius).collect();
    Thermogram::new(width, height, celsius, SourceFormat::Png16)
}

fn centikelvin_to_celsius(v: u16) -> f32 {
    if v == 0 { f32::NAN } else { f32::from(v) / 100.0 - KELVIN }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // range checked first
fn celsius_to_centikelvin(c: f32) -> u16 {
    let v = ((c + KELVIN) * 100.0).round();
    if v.is_finite() && v >= 1.0 && v <= f32::from(u16::MAX) { v as u16 } else { 0 }
}

fn write_err(path: &Path, e: impl std::fmt::Display) -> Error {
    Error::Image(format!("cannot write {}: {e}", path.display()))
}

fn dims(t: &Thermogram) -> Result<(u32, u32)> {
    let w = u32::try_from(t.width()).map_err(|_| Error::Unsupported("image too wide".to_owned()))?;
    let h = u32::try_from(t.height()).map_err(|_| Error::Unsupported("image too tall".to_owned()))?;
    Ok((w, h))
}

/// Writes the temperatures as a 32-bit float single-band TIFF (°C).
pub fn write_tiff(t: &Thermogram, path: &Path) -> Result<()> {
    std::fs::write(path, tiff_bytes(t)?).map_err(|e| write_err(path, e))
}

/// The bytes [`write_tiff`] writes.
pub fn tiff_bytes(t: &Thermogram) -> Result<Vec<u8>> {
    let (w, h) = dims(t)?;
    let err = |e: tiff::TiffError| Error::Image(format!("cannot encode the temperatures: {e}"));
    let mut out = std::io::Cursor::new(Vec::new());
    TiffEncoder::new(&mut out).map_err(err)?.write_image::<colortype::Gray32Float>(w, h, t.celsius()).map_err(err)?;
    Ok(out.into_inner())
}

/// How the values of a CSV export are separated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CsvSeparator {
    /// `,` with a decimal point: the international form (Python, R, LibreOffice, English Excel).
    #[default]
    Comma,
    /// `;` with a decimal comma: what Excel opens directly in German, French or Swiss settings.
    Semicolon,
    /// A tab with a decimal point.
    Tab,
}

impl CsvSeparator {
    /// The separator's id in commands and on the command line.
    pub fn id(self) -> &'static str {
        match self {
            CsvSeparator::Comma => "comma",
            CsvSeparator::Semicolon => "semicolon",
            CsvSeparator::Tab => "tab",
        }
    }

    /// The separator for an id ([`CsvSeparator::id`]).
    pub fn parse(id: &str) -> Option<Self> {
        [CsvSeparator::Comma, CsvSeparator::Semicolon, CsvSeparator::Tab].into_iter().find(|s| s.id() == id)
    }
}

/// Writes the temperatures as CSV text ([`csv_bytes`]).
pub fn write_csv(t: &Thermogram, path: &Path, separator: CsvSeparator) -> Result<()> {
    std::fs::write(path, csv_bytes(t, separator)?).map_err(|e| write_err(path, e))
}

/// The temperatures as CSV text, in °C: one image row per line (top first), values separated as `separator` says
/// (a comma with a decimal point, a semicolon with a decimal comma, or a tab with a decimal point), no header.
/// Each value is the shortest decimal that reads back as the same 32-bit float, so the text holds the temperatures
/// exactly; a pixel without a temperature is `NaN`. Lines end with `\n`. An image one pixel wide, with a decimal
/// comma, has its values in quotes (`"12,5"`): otherwise the comma would read as a separator.
/// [`crate::compare::read_csv`] reads it back.
///
/// Refused when the text would be larger than [`crate::MAX_FILE_LEN`] (a hostile file's huge image), rather than
/// running out of memory.
pub fn csv_bytes(t: &Thermogram, separator: CsvSeparator) -> Result<Vec<u8>> {
    use std::fmt::Write;
    let w = t.width();
    let cap = usize::try_from(crate::MAX_FILE_LEN).unwrap_or(usize::MAX);
    let too_large = || Error::Unsupported(format!("the temperatures as CSV would be larger than {} MiB", crate::MAX_FILE_LEN >> 20));
    // About 11 bytes a value with its separator; more for unusual values (up to 49), found as it goes. Grown only
    // by fallible reservations, and checked at every value, so a hostile image (one row of millions of pixels, say)
    // ends in an error, not in memory running out.
    let mut out = String::new();
    out.try_reserve(t.celsius().len().saturating_mul(12).min(cap)).map_err(|_| too_large())?;
    for row in t.celsius().chunks(w.max(1)) {
        for (i, c) in row.iter().enumerate() {
            if out.len() > cap {
                return Err(too_large());
            }
            if out.capacity() - out.len() < 64 {
                out.try_reserve(out.len().max(4096)).map_err(|_| too_large())?;
            }
            if i > 0 {
                out.push(match separator {
                    CsvSeparator::Comma => ',',
                    CsvSeparator::Semicolon => ';',
                    CsvSeparator::Tab => '\t',
                });
            }
            if c.is_finite() {
                // Display gives the shortest text that parses back to the same f32 (never an exponent).
                let at = out.len();
                let _ = write!(out, "{c}");
                if separator == CsvSeparator::Semicolon
                    && let Some(dot) = out.get(at..).and_then(|v| v.find('.'))
                {
                    out.replace_range(at + dot..at + dot + 1, ",");
                    if w == 1 {
                        out.insert(at, '"');
                        out.push('"');
                    }
                }
            } else {
                out.push_str("NaN");
            }
        }
        out.push('\n');
    }
    if out.len() > cap {
        return Err(too_large());
    }
    Ok(out.into_bytes())
}

/// Writes the temperatures as a 16-bit grayscale PNG (centikelvin).
pub fn write_png16(t: &Thermogram, path: &Path) -> Result<()> {
    std::fs::write(path, png16_bytes(t)?).map_err(|e| write_err(path, e))
}

/// The bytes [`write_png16`] writes.
pub fn png16_bytes(t: &Thermogram) -> Result<Vec<u8>> {
    let (w, h) = dims(t)?;
    let data: Vec<u16> = t.celsius().iter().map(|&c| celsius_to_centikelvin(c)).collect();
    let img = image::ImageBuffer::<image::Luma<u16>, _>::from_raw(w, h, data)
        .ok_or_else(|| Error::Malformed("pixel count does not match size".to_owned()))?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| Error::Image(format!("cannot encode the temperatures: {e}")))?;
    Ok(out.into_inner())
}
