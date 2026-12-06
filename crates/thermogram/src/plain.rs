//! Plain thermal data: single-band TIFF and 16-bit grayscale PNG.
//!
//! * **TIFF**: one sample per pixel. Floating-point samples are °C. 16-bit integer samples are centikelvin,
//!   as in the PNG below. planck writes 32-bit float °C, with `NaN` where there is no temperature.
//! * **PNG**: 16-bit grayscale, each sample in centikelvin (`value / 100 − 273.15` °C), so 0.01 K steps
//!   from 0 K to 655.35 K (382.2 °C). Pixels without a temperature, or outside that span, are written as 0
//!   and read back as no temperature.
//!
//! planck's uncertainty map is a 32-bit float TIFF too, in kelvin, marked as such in its ImageDescription tag
//! ([`UNCERTAINTY_DESCRIPTION`]); [`read_tiff`] refuses it, so it is never taken for temperatures.

use std::io::Cursor;
use std::path::Path;

use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::encoder::{TiffEncoder, colortype};
use tiff::tags::Tag;

use crate::{Error, MAX_FILE_LEN, Result, SourceFormat, Thermogram, checked_pixels};

const KELVIN: f32 = 273.15;

fn tiff_err(e: impl std::fmt::Display) -> Error {
    Error::Image(format!("TIFF: {e}"))
}

/// The ImageDescription of planck's uncertainty map.
pub const UNCERTAINTY_DESCRIPTION: &str = "planck uncertainty map: standard uncertainty (k = 1) in kelvin, not temperatures";

/// Reads a single-band TIFF of temperatures; planck's uncertainty map is refused.
pub fn read_tiff(data: &[u8]) -> Result<Thermogram> {
    decode_tiff(data, false)
}

/// Reads planck's uncertainty map: each pixel's standard uncertainty in kelvin, in the thermogram's place for
/// temperatures (for checking an export; nothing else should take these for temperatures).
pub fn read_uncertainty_tiff(data: &[u8]) -> Result<Thermogram> {
    decode_tiff(data, true)
}

fn decode_tiff(data: &[u8], uncertainty: bool) -> Result<Thermogram> {
    let mut limits = Limits::default();
    limits.decoding_buffer_size = usize::try_from(MAX_FILE_LEN).unwrap_or(usize::MAX);
    let mut decoder = Decoder::new(Cursor::new(data)).map_err(tiff_err)?.with_limits(limits);
    // The description's length first: a hostile one could claim hundreds of megabytes.
    let fits = decoder
        .image_ifd()
        .find_entry(Tag::ImageDescription)
        .is_some_and(|e| e.count() <= u64::try_from(UNCERTAINTY_DESCRIPTION.len() + 8).unwrap_or(u64::MAX));
    let is_uncertainty =
        fits && decoder.get_tag_ascii_string(Tag::ImageDescription).is_ok_and(|d| d.trim_end_matches('\0') == UNCERTAINTY_DESCRIPTION);
    if is_uncertainty != uncertainty {
        return Err(Error::NotThermal(if is_uncertainty {
            "this TIFF is planck's uncertainty map (standard uncertainties in kelvin), not temperatures".to_owned()
        } else {
            "this TIFF is not planck's uncertainty map".to_owned()
        }));
    }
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

/// The bytes of an uncertainty map: `t`'s values (standard uncertainties in kelvin) as a 32-bit float TIFF, marked
/// with [`UNCERTAINTY_DESCRIPTION`].
pub fn uncertainty_tiff_bytes(t: &Thermogram) -> Result<Vec<u8>> {
    let (w, h) = dims(t)?;
    let err = |e: tiff::TiffError| Error::Image(format!("cannot encode the uncertainty map: {e}"));
    let mut out = std::io::Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new(&mut out).map_err(err)?;
    let mut image = enc.new_image::<colortype::Gray32Float>(w, h).map_err(err)?;
    image.encoder().write_tag(Tag::ImageDescription, UNCERTAINTY_DESCRIPTION).map_err(err)?;
    image.write_data(t.celsius()).map_err(err)?;
    Ok(out.into_inner())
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
