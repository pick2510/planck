//! InfraTec IRB files (VarioSCAN and IRBIS of that generation).
//!
//! An IRB file starts with `FF 'I' 'R' 'B' 00`, the name of the program that wrote it, and an index of blocks.
//! The thermal image is a block of type 1: a 744-byte header (size, calibration table, measurement parameters,
//! camera text) followed by one little-endian 16-bit raw value per pixel, row by row from the top left.
//! Raw values become temperatures through the header's calibration table, interpolated in spectral radiance
//! (see [`crate::radiometry::Calibration::Table`]). Layout and verification: `docs/formats.md`.

use crate::bytes::{Order, Reader, us};
use crate::radiometry::{Calibration, Radiometry, TABLE_LEN, TablePoint};
use crate::{Error, Metadata, Result, SourceFormat, Thermogram, checked_pixels};

/// The bytes every IRB file starts with.
pub const MAGIC: &[u8; 5] = b"\xffIRB\0";

/// Most index entries looked at (files have 2 to 4; some list stale entries after the real ones).
const MAX_ENTRIES: usize = 64;
/// Image header before the pixels.
const IMAGE_HEADER_LEN: usize = 744;
/// Index entry kind of an image block.
const KIND_IMAGE: i32 = 1;

/// Offsets in the file header.
mod file {
    pub const CREATOR: (usize, usize) = (5, 16);
    pub const INDEX_OFFSET: usize = 0x19;
    pub const INDEX_COUNT: usize = 0x1d;
    pub const ENTRY_LEN: usize = 32;
}

/// Offsets in an image header.
mod image {
    pub const BYTES_PER_PIXEL: usize = 0;
    pub const COMPRESSED: usize = 2;
    pub const WIDTH: usize = 4;
    pub const HEIGHT: usize = 6;
    pub const EMISSIVITY: usize = 24;
    pub const DISTANCE: usize = 28;
    pub const REFLECTED_TEMP: usize = 32;
    pub const AIR_TEMP: usize = 40;
    pub const WAVELENGTH: usize = 48;
    /// Raw value and kelvin, as `f32` pairs.
    pub const TABLE: usize = 68;
    pub const MODEL: (usize, usize) = (252, 32);
    pub const RANGE: (usize, usize) = (500, 32);
}

/// Reads an IRB file.
pub fn read(data: &[u8]) -> Result<Thermogram> {
    let r = Reader::new(data, Order::Little, "IRB file");
    if !data.starts_with(MAGIC) {
        return Err(Error::NotThermal("not an IRB file".to_owned()));
    }
    let index = us(r.u32(file::INDEX_OFFSET)?);
    let count = us(r.u32(file::INDEX_COUNT)?).min(MAX_ENTRIES);
    let mut image_at = None;
    for i in 0..count {
        let Some(at) = i.checked_mul(file::ENTRY_LEN).and_then(|o| o.checked_add(index)) else { break };
        let Ok(kind) = r.i32(at) else { break };
        let offset = us(r.u32(at.saturating_add(12))?);
        if kind == KIND_IMAGE && offset < data.len() {
            image_at = Some(offset);
            break;
        }
    }
    let at = image_at.ok_or_else(|| Error::NotThermal("IRB file without a thermal image".to_owned()))?;
    let block = data.get(at..).ok_or_else(|| Error::Malformed("image block outside the file".to_owned()))?;
    let h = Reader::new(block, Order::Little, "IRB image header");
    h.bytes(0, IMAGE_HEADER_LEN)?;

    if h.u16(image::COMPRESSED)? != 0 {
        return Err(Error::Unsupported("compressed IRB image (as saved by IRBIS); only uncompressed camera files can be read".to_owned()));
    }
    let bpp = h.u16(image::BYTES_PER_PIXEL)?;
    if bpp != 2 {
        return Err(Error::Unsupported(format!("IRB image with {bpp} bytes per pixel")));
    }
    let (width, height) = (usize::from(h.u16(image::WIDTH)?), usize::from(h.u16(image::HEIGHT)?));
    let n = checked_pixels(width, height)?;
    let len = n.checked_mul(2).ok_or_else(|| Error::Malformed("image size overflows".to_owned()))?;
    let pixels = h.bytes(IMAGE_HEADER_LEN, len)?;
    let raw: Vec<u16> = pixels.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();

    let mut thermogram = Thermogram::new(width, height, vec![f32::NAN; n], SourceFormat::Irb)?;
    thermogram.raw = Some(raw);
    let mut notes = Vec::new();
    let m: &mut Metadata = &mut thermogram.metadata;
    m.camera_model = h.text(image::MODEL.0, image::MODEL.1);
    m.camera_software = r.text(file::CREATOR.0, file::CREATOR.1);
    m.camera_range_celsius = h.text(image::RANGE.0, image::RANGE.1).as_deref().and_then(parse_range);
    let radiometry = read_radiometry(&h)?;
    m.radiometry = Some(radiometry);
    // Pixels outside the table have no temperature under any parameters: named whenever the table itself is usable,
    // also when other stored values are not (the status leaves them out of its count once those are corrected).
    let problem = radiometry.problem();
    if let Some(p) = &problem {
        notes.push(format!("stored {p}: no temperatures"));
    }
    let outside = if radiometry.calibration.is_usable() { thermogram.outside_calibration() } else { 0 };
    match outside {
        0 => {}
        1 => notes.push("1 pixel lies outside the calibration table: no temperature there".to_owned()),
        n => notes.push(format!("{n} pixels lie outside the calibration table: no temperature there")),
    }
    if problem.is_none() {
        thermogram.set_radiometry(radiometry);
        if radiometry.calibration.raw_range().is_some() {
            match thermogram.without_temperature().saturating_sub(outside) {
                0 => {}
                1 => notes.push("1 more pixel has no temperature with the stored parameters".to_owned()),
                n => notes.push(format!("{n} more pixels have no temperature with the stored parameters")),
            }
        }
        if let Calibration::Table { wavelength_um, .. } = radiometry.calibration
            && !(8.0..=14.0).contains(&wavelength_um)
        {
            notes.push(format!("calibration at {wavelength_um} µm: only long-wave (12 µm) files have been checked against InfraTec's software"));
        }
    }
    if radiometry.distance_m > 0.0 {
        // InfraTec's own software matched these temperatures for a file at 100 m (docs/formats.md).
        notes.push(format!("stored distance {:.1} m: no atmospheric correction (the file has no atmosphere model)", radiometry.distance_m));
    }
    thermogram.metadata.notes.extend(notes);
    Ok(thermogram)
}

fn read_radiometry(h: &Reader<'_>) -> Result<Radiometry> {
    let f = |at| h.f32(at).map(f64::from);
    let celsius = |at| f(at).map(|k| k - 273.15);
    let mut points = [TablePoint::default(); TABLE_LEN];
    let mut len = 0;
    for (i, slot) in points.iter_mut().enumerate() {
        let at = image::TABLE.saturating_add(i.saturating_mul(8));
        let (raw, kelvin) = (f(at)?, f(at.saturating_add(4))?);
        // Unused slots are zero.
        if !(raw > 0.0 && kelvin > 0.0) {
            break;
        }
        *slot = TablePoint { raw, kelvin };
        len = i + 1;
    }
    let reflected_c = celsius(image::REFLECTED_TEMP)?;
    Ok(Radiometry {
        calibration: Calibration::Table { points, len, wavelength_um: f(image::WAVELENGTH)? },
        emissivity: f(image::EMISSIVITY)?,
        distance_m: f(image::DISTANCE)?,
        reflected_c,
        atmosphere_c: celsius(image::AIR_TEMP)?,
        humidity: 0.0,
        window_c: reflected_c,
        window_transmission: 1.0,
        // No atmosphere model: τ = 1 at every distance.
        atm_alpha1: 0.0,
        atm_alpha2: 0.0,
        atm_beta1: 0.0,
        atm_beta2: 0.0,
        atm_x: 1.0,
    })
}

/// The camera's measuring range from text such as `B1:-40..100` (°C).
fn parse_range(s: &str) -> Option<(f32, f32)> {
    let (_, range) = s.split_once(':')?;
    let (lo, hi) = range.split_once("..")?;
    let (lo, hi) = (lo.trim().parse::<f32>().ok()?, hi.trim().parse::<f32>().ok()?);
    (lo.is_finite() && hi.is_finite() && lo < hi).then_some((lo, hi))
}
