//! The emissivity image: one emissivity per pixel, imported from a file ([`planck_thermogram::emissivity`]), for a
//! scene of many surfaces. Like the mask's regions it gives no readings of its own: it makes the picture
//! ([`crate::Picture`]), under the mask's regions and the measurements' local parameters, which win where they cover
//! a pixel (`docs/measurements.md`, Emissivity image). An analysis saves it whole, compressed, as
//! `emissivityImage` (`docs/analysis.md`), so it reopens without the file it came from.

use std::path::Path;
use std::sync::Arc;

use planck_thermogram::emissivity::{self, EmissivityImage};
use serde_json::{Map, Value};

use crate::Session;
use crate::analysis::short;

/// The emissivity image of the open file and the name of the file it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Emissivities {
    /// The file's name, as imported (for people: nothing reads it again).
    pub name: String,
    pub image: EmissivityImage,
    /// Identifies the values, for the picture's cache ([`fingerprint`]).
    pub id: u64,
}

impl Emissivities {
    fn new(name: String, image: EmissivityImage) -> Self {
        let id = fingerprint(&image);
        Self { name, image, id }
    }
}

/// 64-bit FNV-1a over the width, height and each value's bits, little-endian.
fn fingerprint(e: &EmissivityImage) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for &b in bytes {
            h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    eat(&(e.width as u64).to_le_bytes());
    eat(&(e.height as u64).to_le_bytes());
    e.values.iter().for_each(|v| eat(&v.to_bits().to_le_bytes()));
    h
}

impl Session {
    /// Imports the emissivity image at `path` (a single-band TIFF, a grayscale PNG or a CSV file) for the open file,
    /// in place of one imported before. It must be the image's size, and the file radiometric.
    pub fn import_emissivity(&mut self, path: &Path) -> Result<String, String> {
        radiometric(self.doc.as_ref().ok_or("no file is open")?)?;
        let data = crate::read_regular_capped(path)?;
        self.import_emissivity_bytes(&crate::file_name(path), &data)
    }

    /// Imports an emissivity image from its bytes, as [`Session::import_emissivity`] does from a file: `name` (the
    /// file's) tells a CSV file by its extension. The browser's page hands a picked file over so.
    pub fn import_emissivity_bytes(&mut self, name: &str, data: &[u8]) -> Result<String, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        radiometric(doc)?;
        let image = emissivity::read(data, name, (doc.t.width(), doc.t.height())).map_err(|e| format!("{name}: {e}"))?;
        let e = fits(doc, Emissivities::new(name.to_owned(), image))?;
        let mut text = describe(&e);
        // Pixels with a temperature under the image's emissivity and none under their own: said, not left silent.
        // Through the picture's cache, so the picture made next takes it as it is.
        if let Some(by) = self.by_emissivity(doc, &e) {
            let lost = doc
                .t
                .celsius()
                .iter()
                .zip(by.celsius())
                .zip(&e.image.values)
                .filter(|((before, after), eps)| eps.is_finite() && before.is_finite() && !after.is_finite())
                .count();
            if lost > 0 {
                text.push_str(&format!(
                    "; {lost} of them have no temperature with their emissivity (too little of the object's radiation \
                     reaches the camera, or the calibration has no solution)"
                ));
            }
        }
        self.doc_mut()?.emissivity = Some(Arc::new(e));
        self.follow_picture();
        Ok(text)
    }

    /// Removes the emissivity image: every pixel it gave one for reads with the image's emissivity again.
    pub fn remove_emissivity(&mut self) -> Result<String, String> {
        let doc = self.doc_mut()?;
        let e = doc.emissivity.take().ok_or("there is no emissivity image")?;
        self.follow_picture();
        Ok(format!("Removed the emissivity image {}", e.name))
    }
}

/// What an emissivity image gives, for a status: "Emissivity image walls.tif: 1 200 of 4 800 pixels, 0.30 to 0.95".
pub fn describe(e: &Emissivities) -> String {
    let n = e.image.width.saturating_mul(e.image.height);
    let range = match e.image.range() {
        Some((lo, hi)) if lo == hi => format!(", {lo:.3}"),
        Some((lo, hi)) => format!(", {lo:.3} to {hi:.3}"),
        None => String::new(),
    };
    format!("Emissivity image {}: {} of {n} pixels{range}", e.name, e.image.given())
}

fn radiometric(doc: &crate::Doc) -> Result<(), String> {
    if doc.t.metadata.radiometry.is_some() && doc.t.is_radiometric() {
        Ok(())
    } else {
        Err("an emissivity image needs a radiometric file (this one holds temperatures already)".to_owned())
    }
}

/// `e` checked against the open file: its size, and at least one pixel with an emissivity.
fn fits(doc: &crate::Doc, e: Emissivities) -> Result<Emissivities, String> {
    let (w, h) = (doc.t.width(), doc.t.height());
    if (e.image.width, e.image.height) != (w, h) {
        return Err(format!("{} is {}×{} pixels; the image is {w}×{h}", e.name, e.image.width, e.image.height));
    }
    if e.image.given() == 0 {
        return Err(format!("{} gives no pixel an emissivity", e.name));
    }
    Ok(e)
}

/// The emissivity image as an analysis saves it: `name`, `width`, `height` and `values`, each pixel's emissivity
/// as a 32-bit float (little-endian; `NaN` for the image's), compressed with zlib and written in base64.
pub(crate) fn to_json(e: &Emissivities) -> Value {
    let bytes: Vec<u8> = e.image.values.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut o = Map::new();
    o.insert("name".to_owned(), Value::String(e.name.clone()));
    o.insert("width".to_owned(), Value::from(e.image.width));
    o.insert("height".to_owned(), Value::from(e.image.height));
    o.insert("values".to_owned(), Value::String(base64(&miniz_oxide::deflate::compress_to_vec_zlib(&bytes, 6))));
    Value::Object(o)
}

/// The emissivity image an analysis holds, checked against the open file as an import is (none when it has none).
pub(crate) fn from_json(s: &Session, v: Option<&Value>) -> Result<Option<Arc<Emissivities>>, String> {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Ok(None) };
    let doc = s.doc().ok_or("no file is open")?;
    let o = v.as_object().ok_or_else(|| format!("emissivityImage: an object, not {}", short(v)))?;
    if let Some(k) = o.keys().find(|k| !crate::analysis::keys::EMISSIVITY_IMAGE.contains(&k.as_str())) {
        return Err(format!("emissivityImage: unknown key {}", short(format!("{k:?}"))));
    }
    radiometric(doc).map_err(|e| format!("emissivityImage: {e}"))?;
    let name = o.get("name").and_then(Value::as_str).ok_or("emissivityImage: a name is required")?;
    let size = |key: &str| {
        o.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).ok_or_else(|| format!("emissivityImage: {key}: a whole number"))
    };
    let (width, height) = (size("width")?, size("height")?);
    if (width, height) != (doc.t.width(), doc.t.height()) {
        return Err(format!("emissivityImage: {width}×{height} pixels; the image is {}×{}", doc.t.width(), doc.t.height()));
    }
    let packed = o.get("values").and_then(Value::as_str).ok_or("emissivityImage: values are required")?;
    let compressed = unbase64(packed).ok_or("emissivityImage: values are not base64")?;
    let n = width.saturating_mul(height);
    let bytes = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&compressed, n.saturating_mul(4))
        .map_err(|_| "emissivityImage: values are not zlib data of the image's size")?;
    if bytes.len() != n.saturating_mul(4) {
        return Err(format!("emissivityImage: {} values for {width}×{height} pixels", bytes.len() / 4));
    }
    let values = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let image = EmissivityImage::new(width, height, values).map_err(|e| format!("emissivityImage: {e}"))?;
    let e = fits(doc, Emissivities::new(name.to_owned(), image)).map_err(|e| format!("emissivityImage: {e}"))?;
    Ok(Some(Arc::new(e)))
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64, padded.
fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk.first().copied().unwrap_or(0), chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET.get(((n >> (18 - 6 * i)) & 63) as usize).map_or('A', |&b| char::from(b)));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Standard base64, padded or not; `None` for anything else.
fn unbase64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = u32::try_from(ALPHABET.iter().position(|&a| a == c)?).ok()?;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).ok()?);
        }
    }
    // Left-over bits of a well-formed text are zero, and never a whole character's worth.
    (bits < 6 && acc & ((1 << bits) - 1) == 0).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::{base64, unbase64};

    #[test]
    fn base64_round_trips() {
        for data in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar", &[0, 255, 128, 7, 9]] {
            assert_eq!(unbase64(&base64(data)).as_deref(), Some(data));
        }
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(unbase64("Zm8*"), None);
    }
}
