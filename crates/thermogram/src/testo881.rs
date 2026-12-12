//! Testo `.bmt` files of the older layout, as a testo 881-3 writes them.
//!
//! The file is a 16-bit BMP preview (the colour picture the camera shows) followed by records, each a `u32` tag,
//! a `u32` length and that many bytes, little-endian. The thermal image is record 1: one `f32` per pixel, already
//! in °C as the camera computed them, row by row from the top left; its size is in record 0. Record 2 is the
//! visible-light photo, another 16-bit BMP; record 7 names the camera. No record places the thermal image on the
//! photo, so planck assumes the placement it fitted on testo 881 files. Layout and sources: `docs/formats.md`.

use crate::bytes::{Order, Reader, us};
use crate::flir::MAX_PHOTO_PIXELS;
use crate::{Error, Result, SourceFormat, Thermogram, checked_pixels};

/// Record tags.
const PARAMETERS: u32 = 0;
const IR: u32 = 1;
const PHOTO: u32 = 2;
const CAMERA: u32 = 7;
/// Offsets in the parameter record: the measuring range (°C, `f32`) and the thermal image's size (`u16`).
const RANGE_BOTTOM: usize = 17;
const RANGE_TOP: usize = 21;
const WIDTH: usize = 38;
const HEIGHT: usize = 40;
/// The testo 881's photo alignment, which its files don't store; fitted by planck's edge search on the files of
/// `docs/formats.md`: the photo is 1.03 times as wide as the thermal image, and on the 640 × 480 photo the thermal
/// image's centre lies this far from the photo's (photo pixels, right and down).
const T881: &str = "testo 881";
const T881_RATIO: f32 = 1.03;
const T881_PHOTO: (u32, u32) = (640, 480);
const T881_OFFSET: (f32, f32) = (-23.0, 8.0);
/// The bits of a pixel outside the measuring range.
const OUTSIDE: u32 = 0x0000_0082;
/// Most records read (real files have 8).
const MAX_RECORDS: usize = 256;
/// Longest camera name kept, in characters.
const MAX_TEXT: usize = 64;
/// The name every file of this layout starts its camera record's text with.
const MAKER: &str = "testo";

/// The records after the preview, in file order.
struct Records<'a>(Vec<(u32, &'a [u8])>);

impl<'a> Records<'a> {
    fn get(&self, tag: u32) -> Option<&'a [u8]> {
        self.0.iter().find(|(t, _)| *t == tag).map(|(_, d)| *d)
    }
}

/// Where a BMP's pixels end, if uncompressed: its pixel offset plus its rows (each padded to 4 bytes). `what` names
/// the BMP in errors.
fn pixels_end(r: &Reader<'_>, what: &str) -> Result<usize> {
    if r.bytes(0, 2)? != b"BM" {
        return Err(Error::NotThermal("not a BMP".to_owned()));
    }
    let offset = us(r.u32(10)?);
    let width = usize::try_from(r.i32(18)?).map_err(|_| Error::Malformed(format!("{what} with a negative width")))?;
    let height = r.i32(22)?.unsigned_abs();
    let bits = usize::from(r.u16(28)?);
    let stride = width.checked_mul(bits).and_then(|b| b.checked_add(31)).map(|b| b / 32 * 4);
    stride
        .and_then(|s| s.checked_mul(us(height)))
        .and_then(|n| n.checked_add(offset))
        .ok_or_else(|| Error::Malformed(format!("{what} size overflows")))
}

/// The records of a file of this layout: an error if `data` is not one. A BMP whose bytes after its pixels don't
/// start with a camera record naming a Testo camera is an ordinary picture (`NotThermal`); one that does is
/// damaged when its records run past the end or hold no thermal image (`Malformed`).
fn records(data: &[u8]) -> Result<Records<'_>> {
    let r = Reader::new(data, Order::Little, "BMT file");
    let mut at = pixels_end(&r, "BMT preview").map_err(|e| Error::NotThermal(format!("BMP: {e}")))?;
    let mut out = Vec::new();
    let mut walk = || -> Result<()> {
        while at < data.len() {
            if out.len() >= MAX_RECORDS {
                return Err(Error::Malformed(format!("BMT file with more than {MAX_RECORDS} records")));
            }
            let (tag, len) = (r.u32(at)?, us(r.u32(at.saturating_add(4))?));
            let body = at.checked_add(8).ok_or_else(|| Error::Malformed("BMT offsets overflow".to_owned()))?;
            out.push((tag, r.bytes(body, len)?));
            at = body.saturating_add(len);
        }
        Ok(())
    };
    let walked = walk();
    let records = Records(out);
    if !camera_name(&records).is_some_and(|n| n.starts_with(MAKER)) {
        return Err(Error::NotThermal("BMP without a Testo thermal image".to_owned()));
    }
    walked?;
    if records.get(IR).is_none() {
        return Err(Error::Malformed("BMT file without a thermal image".to_owned()));
    }
    Ok(records)
}

/// Whether `data` is a file of this layout (its records read and name a Testo camera; the pixels are not read).
pub fn is_file(data: &[u8]) -> bool {
    records(data).is_ok()
}

/// The camera record's name: UTF-16 text after four bytes, up to its first NUL.
fn camera_name(records: &Records<'_>) -> Option<String> {
    let units = records.get(CAMERA)?.get(4..)?.as_chunks::<2>().0.iter().map(|&b| u16::from_le_bytes(b)).take_while(|&u| u != 0);
    let s: String = char::decode_utf16(units).take(MAX_TEXT).map(|c| c.ok().filter(|c| !c.is_control()).unwrap_or('?')).collect();
    let s = s.trim().to_owned();
    (!s.is_empty()).then_some(s)
}

pub fn read(data: &[u8]) -> Result<Thermogram> {
    let records = records(data)?;
    let params = Reader::new(records.get(PARAMETERS).unwrap_or_default(), Order::Little, "BMT parameters");
    let (width, height) = match (params.u16(WIDTH), params.u16(HEIGHT)) {
        (Ok(w), Ok(h)) => (usize::from(w), usize::from(h)),
        _ => return Err(Error::Malformed("BMT file without the thermal image's size".to_owned())),
    };
    let n = checked_pixels(width, height)?;
    let ir = records.get(IR).unwrap_or_default();
    if ir.len() != n.saturating_mul(4) {
        return Err(Error::Malformed(format!("BMT thermal image of {} bytes for {width}×{height} pixels", ir.len())));
    }
    // Pixels outside the measuring range hold a tiny denormal value, not a temperature; other denormal or
    // non-finite values are no temperatures either.
    let (mut outside, mut invalid) = (0usize, 0usize);
    let celsius: Vec<f32> = ir
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&b| {
            let v = f32::from_le_bytes(b);
            if v.is_finite() && !v.is_subnormal() {
                return v;
            }
            if v.to_bits() == OUTSIDE {
                outside = outside.saturating_add(1);
            } else {
                invalid = invalid.saturating_add(1);
            }
            f32::NAN
        })
        .collect();
    let mut t = Thermogram::new(width, height, celsius, SourceFormat::Bmt)?;

    let m = &mut t.metadata;
    let mut notes = Vec::new();
    m.camera_model = camera_name(&records);
    if let (Ok(lo), Ok(hi)) = (params.f32(RANGE_BOTTOM), params.f32(RANGE_TOP))
        && lo.is_finite()
        && hi.is_finite()
        && lo < hi
    {
        m.camera_range_celsius = Some((lo, hi));
    }
    notes.push(
        "temperatures as the camera computed them; planck cannot recompute them with other parameters, and does not \
         read the camera's emissivity and reflected temperature from this older Testo layout"
            .to_owned(),
    );
    if outside > 0 {
        notes.push(format!("{outside} pixels lie outside the camera's measuring range and have no temperature"));
    }
    if invalid > 0 {
        notes.push(format!("{invalid} pixels hold no valid temperature"));
    }
    if let Some(photo) = records.get(PHOTO) {
        match bmp16(photo) {
            Ok(p) => t.visible = Some(std::sync::Arc::new(p)),
            Err(e) => notes.push(format!("visible photo not shown: {e}")),
        }
    }
    if let Some(photo) = &t.visible
        && let Some(pip) = derived_pip(t.metadata.camera_model.as_deref(), photo.dimensions())
    {
        t.metadata.pip = Some(pip);
        notes.push(
            "the file stores no photo alignment; planck places the thermal image on the photo as fitted on testo 881 \
             files with one lens (the photo sees 1.03 times as wide; the files don't name their lens), and checks it \
             for parallax as for FLIR files"
                .to_owned(),
        );
    }
    t.metadata.notes.extend(notes);
    Ok(t)
}

/// The alignment planck assumes for a testo 881 file (any model name starting `testo 881`) whose photo has the
/// 881's 4:3 shape; offsets scale with the photo. None otherwise.
fn derived_pip(model: Option<&str>, photo: (u32, u32)) -> Option<crate::align::Pip> {
    if !model.is_some_and(|m| m.starts_with(T881))
        || photo.0 == 0
        || u64::from(photo.0) * u64::from(T881_PHOTO.1) != u64::from(photo.1) * u64::from(T881_PHOTO.0)
    {
        return None;
    }
    #[allow(clippy::cast_precision_loss)] // photo sizes are far below 2^24
    let k = photo.0 as f32 / T881_PHOTO.0 as f32;
    #[allow(clippy::cast_possible_truncation)] // a few dozen pixels on real photos; clamped
    let offset = |o: f32| (o * k).round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
    Some(crate::align::Pip {
        real_to_ir: T881_RATIO,
        offset_x: offset(T881_OFFSET.0),
        offset_y: offset(T881_OFFSET.1),
        // An empty crop: the whole thermal image is shown, whatever its size (`Geometry::from_pip`).
        crop_x1: 0,
        crop_x2: -1,
        crop_y1: 0,
        crop_y2: -1,
    })
}

/// A 16-bit uncompressed BMP (5 bits each of red, green and blue, as BMP's 16-bit default) as RGB.
fn bmp16(data: &[u8]) -> Result<image::RgbImage> {
    let r = Reader::new(data, Order::Little, "BMT photo");
    if r.bytes(0, 2)? != b"BM" {
        return Err(Error::Unsupported("the photo is not a BMP".to_owned()));
    }
    let (bits, compression) = (r.u16(28)?, r.u32(30)?);
    if (bits, compression) != (16, 0) {
        return Err(Error::Unsupported(format!("BMP photo with {bits} bits per pixel, compression {compression}")));
    }
    let (w, h) = (r.i32(18)?, r.i32(22)?);
    let (width, height) = (w.unsigned_abs(), h.unsigned_abs());
    if w <= 0 || h == 0 {
        return Err(Error::Malformed(format!("BMP photo of {w}×{h} pixels")));
    }
    let end = pixels_end(&r, "BMP photo")?;
    if u64::from(width).saturating_mul(u64::from(height)) > MAX_PHOTO_PIXELS {
        return Err(Error::Unsupported(format!("photo of {width}×{height} pixels is too large")));
    }
    if end > data.len() {
        return Err(Error::Malformed("BMP photo shorter than its pixels".to_owned()));
    }
    let offset = us(r.u32(10)?);
    let stride = us(width).saturating_mul(2).saturating_add(3) / 4 * 4;
    let scale = |v: u16| u8::try_from(u32::from(v & 31) * 255 / 31).unwrap_or(u8::MAX);
    let mut img = image::RgbImage::new(width, height);
    for (y, row) in img.rows_mut().enumerate() {
        // Rows run bottom to top unless the height is negative.
        let src = if h > 0 { us(height).saturating_sub(1).saturating_sub(y) } else { y };
        let line = offset.saturating_add(src.saturating_mul(stride));
        for (x, px) in row.enumerate() {
            let v = r.u16(line.saturating_add(x.saturating_mul(2)))?;
            *px = image::Rgb([scale(v >> 10), scale(v >> 5), scale(v)]);
        }
    }
    Ok(img)
}
