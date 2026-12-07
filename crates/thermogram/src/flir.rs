//! Radiometric JPEG and the FFF container.
//!
//! A radiometric JPEG is an ordinary JPEG (the rendered thermal image) whose APP1 segments starting with
//! `FLIR\0` carry, in pieces, an FFF container. The container holds an index of records; planck reads three:
//! the raw sensor image, the embedded visible-light photo and the camera/calibration parameters.
//! Layout and provenance: `docs/formats.md`.

use crate::bytes::{Order, Reader, us};
use crate::radiometry::{Calibration, Radiometry};
use crate::{Error, MAX_FILE_LEN, Metadata, Result, SourceFormat, Thermogram, checked_pixels};

/// Record types in the FFF index.
pub mod record {
    pub const RAW_DATA: u16 = 0x01;
    pub const EMBEDDED_IMAGE: u16 = 0x0e;
    pub const CAMERA_INFO: u16 = 0x20;
    pub const MEASUREMENT_INFO: u16 = 0x21;
    pub const PALETTE_INFO: u16 = 0x22;
    pub const PIP: u16 = 0x2a;
    pub const GPS_INFO: u16 = 0x2b;
}

/// Most index entries read from one container (real files have a handful).
const MAX_ENTRIES: usize = 4096;
/// Size of the FFF header and of one index entry.
const HEADER_LEN: usize = 64;
const ENTRY_LEN: usize = 32;
/// Image data in raw-data and embedded-image records starts after this header.
const RECORD_HEADER_LEN: usize = 32;

/// Whether a JPEG holds FLIR thermal data: at least one `FLIR` APP1 segment, found by the same walk as
/// [`extract_fff`] (any number of segments before it) and without joining or copying the pieces.
pub fn has_fff(jpeg: &[u8]) -> bool {
    let mut found = false;
    flir_segments(jpeg, |_, _| {
        found = true;
        false
    })
    .is_ok()
        && found
}

/// Walks a JPEG's segments up to the start of scan, calling `piece` with each `FLIR` APP1 segment's index and
/// payload, in file order, until it returns false.
fn flir_segments<'a>(jpeg: &'a [u8], mut piece: impl FnMut(u8, &'a [u8]) -> bool) -> Result<()> {
    let mut i = 2usize;
    // Markers may be preceded by fill bytes 0xFF.
    while let Some(&first) = jpeg.get(i) {
        if first != 0xFF {
            return Err(Error::Malformed(format!("JPEG marker expected at byte {i}")));
        }
        while jpeg.get(i.saturating_add(1)) == Some(&0xFF) {
            i = i.saturating_add(1);
        }
        let Some(&marker) = jpeg.get(i.saturating_add(1)) else { break };
        // End of image or start of scan: no more metadata segments.
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        // Stand-alone markers carry no length.
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i = i.saturating_add(2);
            continue;
        }
        let len = usize::from(Reader::new(jpeg, Order::Big, "JPEG").u16(i.saturating_add(2)).map_err(|_| truncated_jpeg(i))?);
        if len < 2 {
            return Err(Error::Malformed(format!("JPEG segment at byte {i} has length {len}")));
        }
        let start = i.saturating_add(4);
        let end = i.saturating_add(2).saturating_add(len);
        let segment = jpeg.get(start..end).ok_or_else(|| truncated_jpeg(i))?;
        if marker == 0xE1 && segment.starts_with(b"FLIR\0") {
            let index = segment.get(6).copied().unwrap_or(0);
            if let Some(payload) = segment.get(8..)
                && !piece(index, payload)
            {
                return Ok(());
            }
        }
        i = end;
    }
    Ok(())
}

/// Reads a radiometric JPEG.
pub fn read_jpeg(data: &[u8]) -> Result<Thermogram> {
    let fff = extract_fff(data)?;
    read_fff(&fff, SourceFormat::RadiometricJpeg)
}

/// Joins the FFF pieces from a JPEG's `FLIR` APP1 segments, in segment-number order.
pub fn extract_fff(jpeg: &[u8]) -> Result<Vec<u8>> {
    let mut pieces: Vec<(u8, &[u8])> = Vec::new();
    flir_segments(jpeg, |index, payload| {
        pieces.push((index, payload));
        true
    })?;
    if pieces.is_empty() {
        return Err(Error::NotThermal("JPEG without thermal data (no FLIR APP1 segments)".to_owned()));
    }
    pieces.sort_by_key(|&(index, _)| index);
    let total: usize = pieces.iter().map(|(_, p)| p.len()).fold(0usize, usize::saturating_add);
    if u64::try_from(total).unwrap_or(u64::MAX) > MAX_FILE_LEN {
        return Err(Error::TooLarge);
    }
    let mut fff = Vec::with_capacity(total);
    for (_, p) in pieces {
        fff.extend_from_slice(p);
    }
    Ok(fff)
}

fn truncated_jpeg(at: usize) -> Error {
    Error::Malformed(format!("JPEG segment at byte {at} is truncated"))
}

/// One entry of the FFF index.
#[derive(Debug, Clone, Copy)]
struct Entry {
    kind: u16,
    offset: usize,
    length: usize,
}

/// Reads an FFF container (bare, or extracted from a JPEG).
pub fn read_fff(data: &[u8], format: SourceFormat) -> Result<Thermogram> {
    if !data.starts_with(b"FFF\0") {
        return Err(Error::NotThermal("thermal data does not start with an FFF header".to_owned()));
    }
    if data.len() < HEADER_LEN {
        return Err(Error::Malformed("FFF header is truncated".to_owned()));
    }
    // The header is big-endian in the files we know; a version number that only makes sense little-endian
    // tells us otherwise.
    let be = Reader::new(data, Order::Big, "FFF header");
    let order = if (100..1000).contains(&be.u32(20)?) { Order::Big } else { Order::Little };
    let header = Reader::new(data, order, "FFF header");
    let index_offset = us(header.u32(24)?);
    let count = us(header.u32(28)?).min(MAX_ENTRIES);

    let mut entries = Vec::new();
    for n in 0..count {
        let at = n.checked_mul(ENTRY_LEN).and_then(|o| o.checked_add(index_offset));
        let Some(at) = at else { break };
        let Ok(kind) = header.u16(at) else { break };
        if kind == 0 {
            continue;
        }
        let offset = us(header.u32(at.saturating_add(12))?);
        let length = us(header.u32(at.saturating_add(16))?);
        entries.push(Entry { kind, offset, length });
    }
    let record = |kind: u16| -> Option<&[u8]> {
        let e = entries.iter().find(|e| e.kind == kind)?;
        data.get(e.offset..e.offset.checked_add(e.length)?)
    };

    let mut metadata = Metadata::default();
    let mut notes = Vec::new();
    if let Some(info) = record(record::CAMERA_INFO) {
        read_camera_info(info, &mut metadata)?;
    } else {
        notes.push("no camera information record: temperatures cannot be computed".to_owned());
    }

    let raw_record = record(record::RAW_DATA).ok_or_else(|| Error::NotThermal("no raw thermal data record".to_owned()))?;
    let raw = read_raw(raw_record)?;

    let mut thermogram = Thermogram::new(raw.width, raw.height, vec![f32::NAN; raw.values.len()], format)?;
    thermogram.raw = Some(raw.values);
    thermogram.metadata = metadata;

    if let Some(image) = record(record::EMBEDDED_IMAGE) {
        match read_embedded_image(image) {
            Ok(photo) => thermogram.visible = Some(std::sync::Arc::new(photo)),
            Err(e) => notes.push(format!("visible photo not shown: {e}")),
        }
    }
    if let Some(r) = record(record::MEASUREMENT_INFO) {
        match crate::measure::read_record(r) {
            Ok(m) => thermogram.measurements = m,
            Err(e) => notes.push(format!("measurements not shown: {e}")),
        }
    }
    if let Some(r) = record(record::PALETTE_INFO) {
        match read_palette(r) {
            Ok(p) => thermogram.metadata.camera_palette = Some(p),
            Err(e) => notes.push(format!("camera palette not available: {e}")),
        }
    }
    if let Some(r) = record(record::GPS_INFO) {
        thermogram.metadata.gps = read_gps(r);
    }
    if let Some(r) = record(record::PIP) {
        match read_pip(r) {
            Ok(p) => thermogram.metadata.pip = Some(p),
            Err(e) => notes.push(format!("photo alignment not available: {e}")),
        }
    }
    match thermogram.metadata.radiometry {
        Some(r) if r.is_usable() => {
            thermogram.set_radiometry(r);
            match thermogram.without_temperature() {
                0 => {}
                1 => notes.push("1 pixel has no temperature with the stored parameters".to_owned()),
                n => notes.push(format!("{n} pixels have no temperature with the stored parameters")),
            }
        }
        Some(r) => notes.push(format!("stored {}: no temperatures", r.problem().unwrap_or_default())),
        None => {}
    }
    thermogram.metadata.notes.extend(notes);
    Ok(thermogram)
}

/// Records start with a small version-like number (1, 2 or 3 in known files) written in their own byte
/// order; its low byte is first when the record is little-endian.
fn record_order(record: &[u8], what: &'static str) -> Result<Order> {
    let le = Reader::new(record, Order::Little, what).u16(0)?;
    if (1..=0xff).contains(&le) {
        return Ok(Order::Little);
    }
    let be = Reader::new(record, Order::Big, what).u16(0)?;
    if (1..=0xff).contains(&be) {
        return Ok(Order::Big);
    }
    Err(Error::Malformed(format!("{what}: unknown byte order")))
}

struct Raw {
    width: usize,
    height: usize,
    values: Vec<u16>,
}

fn read_raw(record: &[u8]) -> Result<Raw> {
    let order = record_order(record, "raw data record")?;
    let r = Reader::new(record, order, "raw data record");
    let width = usize::from(r.u16(2)?);
    let height = usize::from(r.u16(4)?);
    let body = record.get(RECORD_HEADER_LEN..).ok_or_else(|| Error::Malformed("raw data record is truncated".to_owned()))?;
    if body.starts_with(b"\x89PNG\r\n\x1a\n") {
        // The PNG holds 16-bit samples stored in the wrong byte order for PNG: swap them back.
        let img = decode_image(body)?;
        let (w, h) = (img.width(), img.height());
        let gray = match img {
            image::DynamicImage::ImageLuma16(g) => g,
            other => other.to_luma16(),
        };
        let values: Vec<u16> = gray.into_raw().into_iter().map(u16::swap_bytes).collect();
        let (width, height) = (us(w), us(h));
        checked_pixels(width, height)?;
        return Ok(Raw { width, height, values });
    }
    let n = checked_pixels(width, height)?;
    let len = n.checked_mul(2).ok_or_else(|| Error::Malformed("raw image size overflows".to_owned()))?;
    let data = Reader::new(body, order, "raw image");
    if data.len() < len {
        return Err(Error::Malformed(format!("raw image needs {len} bytes, record has {}", data.len())));
    }
    let mut values = Vec::with_capacity(n);
    for p in 0..n {
        values.push(data.u16(p.saturating_mul(2))?);
    }
    Ok(Raw { width, height, values })
}

fn read_embedded_image(record: &[u8]) -> Result<image::RgbImage> {
    // Validate the record header even though the decoder finds the size itself.
    record_order(record, "embedded image record")?;
    let body = record.get(RECORD_HEADER_LEN..).ok_or_else(|| Error::Malformed("embedded image record is truncated".to_owned()))?;
    if !(body.starts_with(&[0xFF, 0xD8]) || body.starts_with(b"\x89PNG")) {
        return Err(Error::Unsupported("embedded photo is not a JPEG or PNG".to_owned()));
    }
    Ok(decode_image_max(body, MAX_PHOTO_PIXELS)?.to_rgb8())
}

/// Largest embedded photo, in pixels (32 megapixels, far above camera photos; bounds the planes derived from it).
pub const MAX_PHOTO_PIXELS: u64 = 32 * 1024 * 1024;

/// Decodes an embedded JPEG/PNG, refusing images over `max_pixels` before any pixel is decoded.
pub(crate) fn decode_image_max(bytes: &[u8], max_pixels: u64) -> Result<image::DynamicImage> {
    let reader = || image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| Error::Image(e.to_string()));
    let (w, h) = reader()?.into_dimensions().map_err(|e| Error::Image(e.to_string()))?;
    if u64::from(w).saturating_mul(u64::from(h)) > max_pixels {
        return Err(Error::Unsupported(format!("image of {w}×{h} pixels is too large")));
    }
    let mut reader = reader()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_FILE_LEN);
    reader.limits(limits);
    reader.decode().map_err(|e| Error::Image(e.to_string()))
}

/// Decodes a thermal image (raw PNG, 16-bit PNG) with the thermal size cap.
pub(crate) fn decode_image(bytes: &[u8]) -> Result<image::DynamicImage> {
    decode_image_max(bytes, u64::try_from(crate::MAX_PIXELS).unwrap_or(u64::MAX))
}

/// Offsets in the camera-information record.
mod camera_info {
    pub const EMISSIVITY: usize = 0x20;
    pub const OBJECT_DISTANCE: usize = 0x24;
    pub const REFLECTED_TEMP: usize = 0x28;
    pub const ATMOSPHERIC_TEMP: usize = 0x2c;
    pub const WINDOW_TEMP: usize = 0x30;
    pub const WINDOW_TRANSMISSION: usize = 0x34;
    pub const RELATIVE_HUMIDITY: usize = 0x3c;
    pub const PLANCK_R1: usize = 0x58;
    pub const PLANCK_B: usize = 0x5c;
    pub const PLANCK_F: usize = 0x60;
    pub const ATM_ALPHA1: usize = 0x70;
    pub const ATM_ALPHA2: usize = 0x74;
    pub const ATM_BETA1: usize = 0x78;
    pub const ATM_BETA2: usize = 0x7c;
    pub const ATM_X: usize = 0x80;
    pub const RANGE_MAX: usize = 0x90;
    pub const RANGE_MIN: usize = 0x94;
    pub const MODEL: (usize, usize) = (0xd4, 32);
    pub const PART_NUMBER: (usize, usize) = (0xf4, 16);
    pub const SERIAL: (usize, usize) = (0x104, 16);
    pub const SOFTWARE: (usize, usize) = (0x114, 16);
    pub const LENS: (usize, usize) = (0x170, 32);
    pub const FIELD_OF_VIEW: usize = 0x1b4;
    pub const PLANCK_O: usize = 0x308;
    pub const PLANCK_R2: usize = 0x30c;
    pub const CAPTURED_SECONDS: usize = 0x384;
    pub const CAPTURED_MILLIS: usize = 0x388;
    pub const CAPTURED_ZONE_MINUTES: usize = 0x38c;
}

fn read_camera_info(record: &[u8], m: &mut Metadata) -> Result<()> {
    use camera_info as ci;
    let order = record_order(record, "camera information record")?;
    let r = Reader::new(record, order, "camera information record");
    let f = |at| r.f32(at).map(f64::from);
    let kelvin = |at| f(at).map(|k| k - 273.15);

    let humidity = f(ci::RELATIVE_HUMIDITY)?;
    m.radiometry = Some(Radiometry {
        calibration: Calibration::Planck {
            r1: f(ci::PLANCK_R1)?,
            r2: f(ci::PLANCK_R2)?,
            b: f(ci::PLANCK_B)?,
            f: f(ci::PLANCK_F)?,
            o: f64::from(r.i32(ci::PLANCK_O)?),
        },
        emissivity: f(ci::EMISSIVITY)?,
        distance_m: f(ci::OBJECT_DISTANCE)?,
        reflected_c: kelvin(ci::REFLECTED_TEMP)?,
        atmosphere_c: kelvin(ci::ATMOSPHERIC_TEMP)?,
        // Some cameras store a fraction, others percent.
        humidity: if humidity > 1.0 { humidity / 100.0 } else { humidity },
        window_c: kelvin(ci::WINDOW_TEMP)?,
        window_transmission: f(ci::WINDOW_TRANSMISSION)?,
        atm_alpha1: f(ci::ATM_ALPHA1)?,
        atm_alpha2: f(ci::ATM_ALPHA2)?,
        atm_beta1: f(ci::ATM_BETA1)?,
        atm_beta2: f(ci::ATM_BETA2)?,
        atm_x: f(ci::ATM_X)?,
    });

    let text = |(at, len): (usize, usize)| r.text(at, len);
    m.camera_model = text(ci::MODEL);
    m.camera_part_number = text(ci::PART_NUMBER);
    m.camera_serial = text(ci::SERIAL);
    m.camera_software = text(ci::SOFTWARE);
    m.lens_model = text(ci::LENS);
    m.field_of_view_deg = r.f32(ci::FIELD_OF_VIEW).ok().filter(|v| v.is_finite() && *v > 0.0);
    if let (Ok(max), Ok(min)) = (r.f32(ci::RANGE_MAX), r.f32(ci::RANGE_MIN))
        && max.is_finite()
        && min.is_finite()
        && max > min
    {
        m.camera_range_celsius = Some((min - 273.15, max - 273.15));
    }
    m.captured = captured(&r);
    Ok(())
}

/// Capture time: Unix seconds, milliseconds and the zone as minutes *behind* UTC.
fn captured(r: &Reader<'_>) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let secs = r.u32(camera_info::CAPTURED_SECONDS).ok()?;
    if secs == 0 {
        return None;
    }
    let millis = r.u32(camera_info::CAPTURED_MILLIS).ok()?.min(999);
    let behind = i32::from(r.i16(camera_info::CAPTURED_ZONE_MINUTES).ok()?);
    let zone = chrono::FixedOffset::east_opt(behind.checked_mul(-60)?)?;
    let utc = chrono::DateTime::from_timestamp(i64::from(secs), millis.checked_mul(1_000_000)?)?;
    Some(utc.with_timezone(&zone))
}

/// Offsets in the palette record (byte offsets).
mod palette_info {
    pub const COUNT: usize = 0;
    pub const NAME: (usize, usize) = (80, 32);
    pub const COLORS: usize = 112;
}

/// The camera's palette: colours stored as Y, Cr, Cb bytes, converted to RGB.
fn read_palette(record: &[u8]) -> Result<crate::palette::CameraPalette> {
    use palette_info as pi;
    let r = Reader::new(record, Order::Little, "palette record");
    let count = usize::from(*r.bytes(pi::COUNT, 1)?.first().unwrap_or(&0));
    if count < 2 {
        return Err(Error::Malformed(format!("palette has {count} colours")));
    }
    let bytes = r.bytes(pi::COLORS, count.saturating_mul(3))?;
    let colors = bytes.as_chunks::<3>().0.iter().map(|&[y, cr, cb]| ycrcb_to_rgb(y, cr, cb)).collect();
    Ok(crate::palette::CameraPalette { name: r.text(pi::NAME.0, pi::NAME.1), colors })
}

/// Full-range Y Cr Cb (JFIF / ITU-R BT.601 coefficients) to RGB.
pub(crate) fn ycrcb_to_rgb(y: u8, cr: u8, cb: u8) -> [u8; 3] {
    let (y, cr, cb) = (f32::from(y), f32::from(cr) - 128.0, f32::from(cb) - 128.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to 0..=255
    let c = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    [c(y + 1.402 * cr), c(y - 0.344_136 * cb - 0.714_136 * cr), c(y + 1.772 * cb)]
}

/// Offsets in the GPS record (byte offsets).
mod gps_info {
    pub const VALID: usize = 0;
    pub const LATITUDE_REF: usize = 8;
    pub const LONGITUDE_REF: usize = 10;
    pub const LATITUDE: usize = 16;
    pub const LONGITUDE: usize = 24;
    pub const ALTITUDE: usize = 32;
}

/// GPS position, if the record says it is valid and the numbers are on Earth.
fn read_gps(record: &[u8]) -> Option<crate::Gps> {
    use gps_info as g;
    let order = record_order(record, "GPS record").ok()?;
    let r = Reader::new(record, order, "GPS record");
    if r.u32(g::VALID).ok()? != 1 {
        return None;
    }
    let f64_at = |at: usize| -> Option<f64> {
        let lo = u64::from(r.u32(at).ok()?);
        let hi = u64::from(r.u32(at.checked_add(4)?).ok()?);
        Some(f64::from_bits(match order {
            Order::Little => hi << 32 | lo,
            Order::Big => lo << 32 | hi,
        }))
    };
    let mut lat = f64_at(g::LATITUDE)?;
    let mut lon = f64_at(g::LONGITUDE)?;
    if r.text(g::LATITUDE_REF, 1).as_deref() == Some("S") {
        lat = -lat.abs();
    }
    if r.text(g::LONGITUDE_REF, 1).as_deref() == Some("W") {
        lon = -lon.abs();
    }
    if !(lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0) || (lat == 0.0 && lon == 0.0) {
        return None;
    }
    let altitude_m = r.f32(g::ALTITUDE).ok().filter(|a| a.is_finite() && a.abs() < 100_000.0);
    Some(crate::Gps { latitude: lat, longitude: lon, altitude_m })
}

/// Picture-in-picture record: 16-bit words, `Real2IR` a float in words 0–1.
fn read_pip(record: &[u8]) -> Result<crate::align::Pip> {
    let order = match Reader::new(record, Order::Little, "PiP record").f32(0) {
        Ok(v) if v.is_finite() && v > 0.05 && v < 50.0 => Order::Little,
        _ => Order::Big,
    };
    let r = Reader::new(record, order, "PiP record");
    let real_to_ir = r.f32(0)?;
    if !(real_to_ir.is_finite() && real_to_ir > 0.05 && real_to_ir < 50.0) {
        return Err(Error::Malformed(format!("photo-to-thermal ratio {real_to_ir}")));
    }
    Ok(crate::align::Pip {
        real_to_ir,
        offset_x: r.i16(4)?,
        offset_y: r.i16(6)?,
        crop_x1: r.i16(8)?,
        crop_x2: r.i16(10)?,
        crop_y1: r.i16(12)?,
        crop_y2: r.i16(14)?,
    })
}
