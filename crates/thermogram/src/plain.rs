//! Plain thermal data: single-band TIFF and 16-bit grayscale PNG.
//!
//! * **TIFF**: one sample per pixel. Floating-point samples are °C. 16-bit integer samples are centikelvin,
//!   as in the PNG below. planck writes 32-bit float °C, with `NaN` where there is no temperature.
//! * **PNG**: 16-bit grayscale, each sample in centikelvin (`value / 100 − 273.15` °C), so 0.01 K steps
//!   from 0 K to 655.35 K (382.2 °C). Pixels without a temperature, or outside that span, are written as 0
//!   and read back as no temperature.
//!
//! planck's maps of other quantities are 32-bit float TIFFs too, each marked in its ImageDescription tag
//! ([`Map`]): the uncertainty map in kelvin and the surface humidity map in per cent. [`read_tiff`] refuses them, so
//! they are never taken for temperatures.

use std::io::{Cursor, Read, Seek, SeekFrom};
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
/// The ImageDescription of planck's surface humidity map.
pub const HUMIDITY_DESCRIPTION: &str =
    "planck surface humidity map: the inside air's relative humidity at each surface in per cent, not temperatures";
/// The ImageDescription of planck's temperature factor map.
pub const FRSI_DESCRIPTION: &str =
    "planck fRsi map: each surface's temperature factor (0 at the outside air's temperature, 1 at the inside's), not temperatures";
/// The ImageDescription of planck's temperature difference map.
pub const DIFFERENCE_DESCRIPTION: &str =
    "planck temperature difference map: the second image's temperature less the first's at each pixel of the first, in kelvin, not temperatures";

/// One of planck's maps of a quantity other than temperature, as a TIFF of 32-bit floats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Map {
    /// Standard uncertainties (k = 1), kelvin.
    Uncertainty,
    /// The inside air's relative humidity at each pixel's surface, per cent.
    SurfaceHumidity,
    /// Each pixel's temperature factor fRsi, a ratio.
    Frsi,
    /// One image's temperature less another's, kelvin.
    Difference,
}

impl Map {
    pub const ALL: [Map; 4] = [Map::Uncertainty, Map::SurfaceHumidity, Map::Frsi, Map::Difference];

    /// The ImageDescription marking it.
    pub fn description(self) -> &'static str {
        match self {
            Map::Uncertainty => UNCERTAINTY_DESCRIPTION,
            Map::SurfaceHumidity => HUMIDITY_DESCRIPTION,
            Map::Frsi => FRSI_DESCRIPTION,
            Map::Difference => DIFFERENCE_DESCRIPTION,
        }
    }

    /// What it holds, for a refusal: "planck's uncertainty map (standard uncertainties in kelvin)".
    pub fn what(self) -> &'static str {
        match self {
            Map::Uncertainty => "planck's uncertainty map (standard uncertainties in kelvin)",
            Map::SurfaceHumidity => "planck's surface humidity map (relative humidities in per cent)",
            Map::Frsi => "planck's fRsi map (temperature factors)",
            Map::Difference => "planck's temperature difference map (kelvin)",
        }
    }
}

/// Whether a TIFF is planck's uncertainty map ([`map_of`]).
pub fn is_uncertainty_map<R: Read + Seek>(r: R) -> bool {
    map_of(r) == Some(Map::Uncertainty)
}

/// Which of planck's maps a TIFF is: its first directory's ImageDescription starts with the map's
/// [`Map::description`], followed by nothing or a NUL. Reads the header, that directory's entries and, for each map,
/// at most its marker's length and one byte of the description, whatever length the file claims for it.
pub fn map_of<R: Read + Seek>(mut r: R) -> Option<Map> {
    let mut read = |at: u64, buf: &mut [u8]| r.seek(SeekFrom::Start(at)).and_then(|_| r.read_exact(buf)).is_ok();
    let mut head = [0u8; 8];
    if !read(0, &mut head) {
        return None;
    }
    let little = match head.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return None,
    };
    let u16_at = |b: &[u8], i: usize| {
        b.get(i..i + 2).and_then(|s| <[u8; 2]>::try_from(s).ok()).map(|s| if little { u16::from_le_bytes(s) } else { u16::from_be_bytes(s) })
    };
    let u32_at = |b: &[u8], i: usize| {
        b.get(i..i + 4).and_then(|s| <[u8; 4]>::try_from(s).ok()).map(|s| if little { u32::from_le_bytes(s) } else { u32::from_be_bytes(s) })
    };
    let ifd = u32_at(&head, 4).map(u64::from)?;
    let mut n = [0u8; 2];
    if !read(ifd, &mut n) {
        return None;
    }
    // The directory's entries in one read (at most 65 535 × 12 bytes).
    let mut entries = vec![0u8; 12 * usize::from(u16_at(&n, 0).unwrap_or(0))];
    if !read(ifd + 2, &mut entries) {
        return None;
    }
    for e in entries.as_chunks::<12>().0 {
        // ImageDescription (270), ASCII (2).
        if u16_at(e, 0) != Some(270) || u16_at(e, 2) != Some(2) {
            continue;
        }
        let (count, at) = (u32_at(e, 4).map(u64::from)?, u32_at(e, 8).map(u64::from)?);
        // Each marker against as much of the description as it and the byte after it, or all of a shorter one
        // (which the file must hold).
        return Map::ALL.into_iter().find(|m| {
            let marker = m.description().as_bytes();
            let len = marker.len() as u64;
            if count < len {
                return false;
            }
            let mut found = vec![0u8; marker.len() + usize::from(count > len)];
            read(at, &mut found) && found.starts_with(marker) && found.get(marker.len()).is_none_or(|&b| b == 0)
        });
    }
    None
}

/// The most a panorama's record ([`crate::stitch::Panorama::record`]) may take, bytes: some 64 frames' lines and
/// names, with room to spare.
const MAX_RECORD: usize = 1 << 20;

/// planck's panorama record, if the TIFF's ImageDescription is one: read from the file's bytes as they are, so a
/// description that declares more bytes than [`MAX_RECORD`] (or than the file holds) is passed over unread.
fn panorama_record(data: &[u8]) -> Option<String> {
    let little = match data.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let u16_at = |i: usize| {
        data.get(i..i.checked_add(2)?)
            .and_then(|s| <[u8; 2]>::try_from(s).ok())
            .map(|s| if little { u16::from_le_bytes(s) } else { u16::from_be_bytes(s) })
    };
    let u32_at = |i: usize| {
        data.get(i..i.checked_add(4)?)
            .and_then(|s| <[u8; 4]>::try_from(s).ok())
            .map(|s| if little { u32::from_le_bytes(s) } else { u32::from_be_bytes(s) })
            .and_then(|v| usize::try_from(v).ok())
    };
    let ifd = u32_at(4)?;
    let entries = usize::from(u16_at(ifd)?);
    let entry = (0..entries)
        .filter_map(|i| ifd.checked_add(2)?.checked_add(i.checked_mul(12)?))
        .find(|&e| u16_at(e) == Some(270) && e.checked_add(2).and_then(u16_at) == Some(2))?;
    let count = u32_at(entry.checked_add(4)?)?;
    // A record is longer than four bytes, so it lies at the offset the entry gives.
    if count <= 4 || count > MAX_RECORD {
        return None;
    }
    let at = u32_at(entry.checked_add(8)?)?;
    let text = data.get(at..at.checked_add(count)?)?;
    let text = text.strip_suffix(&[0]).unwrap_or(text);
    let first = text.split(|b| *b == b'\n').next()?;
    // Lines may end in CR LF (a record rewritten on Windows).
    let first = first.strip_suffix(b"\r").unwrap_or(first);
    (first == crate::stitch::DESCRIPTION.as_bytes()).then(|| String::from_utf8_lossy(text).into_owned())
}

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
    match (map_of(Cursor::new(data)), uncertainty) {
        (Some(Map::Uncertainty), true) | (None, false) => {}
        (Some(m), false) => return Err(Error::NotThermal(format!("this TIFF is {}, not temperatures", m.what()))),
        (_, true) => return Err(Error::NotThermal("this TIFF is not planck's uncertainty map".to_owned())),
    }
    let (w, h) = decoder.dimensions().map_err(tiff_err)?;
    let (width, height) = (crate::bytes::us(w), crate::bytes::us(h));
    let panorama = if uncertainty { None } else { panorama_record(data) };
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
    let mut t = Thermogram::new(width, height, celsius, SourceFormat::Tiff)?;
    if let Some(record) = panorama
        && let Some(names) = read_panorama_record(&mut t, &record)
    {
        t.panorama_record = Some(record);
        t.panorama_frames = read_panorama_frames(&mut decoder, (w, h), names).map(std::sync::Arc::new);
    }
    Ok(t)
}

/// The ImageDescription of a panorama TIFF's second page: which frame measured each pixel
/// ([`crate::stitch::PanoramaFrames`]), one byte each.
const FRAMES_DESCRIPTION: &str = "planck panorama frames";

/// The second page of a panorama's TIFF, if it is planck's frames page for the image read (as large, one byte a pixel,
/// each naming one of the record's `names` or none): otherwise `None`, and the panorama shows no seams.
fn read_panorama_frames(decoder: &mut Decoder<Cursor<&[u8]>>, size: (u32, u32), names: Vec<String>) -> Option<crate::stitch::PanoramaFrames> {
    if !decoder.more_images() {
        return None;
    }
    decoder.next_image().ok()?;
    if decoder.dimensions().ok()? != size || decoder.colortype().ok()? != tiff::ColorType::Gray(8) {
        return None;
    }
    let said = decoder.get_tag_ascii_string(Tag::ImageDescription).ok()?;
    if said.trim_end_matches('\0') != FRAMES_DESCRIPTION {
        return None;
    }
    let DecodingResult::U8(at) = decoder.read_image().ok()? else { return None };
    let fits = at.len() == crate::bytes::us(size.0) * crate::bytes::us(size.1)
        && at.iter().all(|&k| k == crate::stitch::PanoramaFrames::NONE || usize::from(k) < names.len());
    fits.then_some(crate::stitch::PanoramaFrames { names, at, width: crate::bytes::us(size.0) })
}

/// What planck's panorama record ([`crate::stitch::Panorama::record`]) says, as a note (no field of view: its pixels
/// are angles of an equirectangular grid, not a lens's). Text that isn't a whole record (two frames or more, as many
/// as it says, and its span) is left alone: the TIFF is then an ordinary one. The frames' names if it was a record.
fn read_panorama_record(t: &mut Thermogram, record: &str) -> Option<Vec<String>> {
    let value = |key: &str| record.lines().find_map(|l| l.strip_prefix(key).map(str::trim));
    let frames: Vec<String> =
        record.lines().filter_map(|l| l.strip_prefix("frame: ")).map(|l| crate::stitch::decode_name(l.split('\t').next().unwrap_or(l))).collect();
    let left_out: Vec<String> = record.lines().filter_map(|l| l.strip_prefix("left out: ")).map(crate::stitch::decode_name).collect();
    // Its span across and up, as the record gives it ("span: 360 x 41.2 degrees").
    let span = value("span:")
        .and_then(|v| {
            let mut n = v.split_whitespace().filter_map(|w| w.parse::<f64>().ok()).filter(|d| d.is_finite() && *d > 0.0 && *d <= 360.5);
            Some((n.next()?, n.next()?))
        })
        .map(|(a, b)| format!(", spanning {a:.0}° × {b:.0}°"));
    let said = value("frames:").and_then(|v| v.parse::<usize>().ok());
    let span = span.filter(|_| frames.len() >= 2 && said == Some(frames.len()))?;
    let mut note = format!(
        "{} from {} frames ({}){span}: each pixel holds the temperature its nearest frame (by centre) measured, as that frame's camera computed it",
        crate::stitch::PANORAMA_NOTE,
        frames.len(),
        frames.join(", ")
    );
    if !left_out.is_empty() {
        note.push_str(&format!("; left out: {}", left_out.join(", ")));
    }
    t.metadata.notes.push(note);
    Some(frames)
}

/// The bytes of a panorama: its temperatures as a 32-bit float TIFF (°C), with planck's panorama record
/// ([`crate::stitch::Panorama::record`], which starts with [`crate::stitch::DESCRIPTION`]) as its ImageDescription,
/// and, where the thermogram knows it, which frame measured each pixel as a second page of one byte a pixel.
pub fn panorama_tiff_bytes(t: &Thermogram, record: &str) -> Result<Vec<u8>> {
    if !record.starts_with(crate::stitch::DESCRIPTION) {
        return Err(Error::Unsupported("not a panorama record".to_owned()));
    }
    let (w, h) = dims(t)?;
    let err = |e: tiff::TiffError| Error::Image(format!("cannot encode the panorama: {e}"));
    let mut out = std::io::Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new(&mut out).map_err(err)?;
    let mut image = enc.new_image::<colortype::Gray32Float>(w, h).map_err(err)?;
    image.encoder().write_tag(Tag::ImageDescription, record).map_err(err)?;
    image.write_data(t.celsius()).map_err(err)?;
    // Which frame measured each pixel, as a second page (readers of the temperatures take the first).
    if let Some(f) = t.panorama_frames().filter(|f| f.index().len() == t.celsius().len()) {
        let mut page = enc.new_image::<colortype::Gray8>(w, h).map_err(err)?;
        page.encoder().write_tag(Tag::ImageDescription, FRAMES_DESCRIPTION).map_err(err)?;
        page.write_data(f.index()).map_err(err)?;
    }
    Ok(out.into_inner())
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

/// The bytes [`write_tiff`] writes. A panorama read from planck's TIFF keeps its record
/// ([`Thermogram::panorama_record`]), so the TIFF is still known for one (not a camera's image, to be sized by).
pub fn tiff_bytes(t: &Thermogram) -> Result<Vec<u8>> {
    if let Some(record) = t.panorama_record() {
        return panorama_tiff_bytes(t, record);
    }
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
    let too_large = || Error::Unsupported(format!("the values as CSV would be larger than {} MiB", crate::MAX_FILE_LEN >> 20));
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

/// The bytes of an uncertainty map: `t`'s values (standard uncertainties in kelvin) as a 32-bit float TIFF, marked
/// with [`UNCERTAINTY_DESCRIPTION`].
pub fn uncertainty_tiff_bytes(t: &Thermogram) -> Result<Vec<u8>> {
    map_tiff_bytes(t, Map::Uncertainty)
}

/// The bytes of one of planck's maps: `t`'s values as a 32-bit float TIFF, marked with the map's
/// [`Map::description`].
pub fn map_tiff_bytes(t: &Thermogram, map: Map) -> Result<Vec<u8>> {
    let (w, h) = dims(t)?;
    let err = |e: tiff::TiffError| Error::Image(format!("cannot encode the map: {e}"));
    let mut out = std::io::Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new(&mut out).map_err(err)?;
    let mut image = enc.new_image::<colortype::Gray32Float>(w, h).map_err(err)?;
    image.encoder().write_tag(Tag::ImageDescription, map.description()).map_err(err)?;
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
