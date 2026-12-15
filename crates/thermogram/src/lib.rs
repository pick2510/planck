//! Thermograms: reading, converting raw sensor values to temperatures, rendering and exporting.
//!
//! Supported inputs (see `docs/formats.md` for where each fact comes from):
//!
//! | Format                         | Temperatures | Visible photo | Metadata |
//! |--------------------------------|--------------|---------------|----------|
//! | Radiometric JPEG (FLIR APP1)   | yes          | yes           | yes      |
//! | FFF container                  | yes          | yes           | yes      |
//! | Single-band TIFF (°C)          | yes          |               |          |
//! | 16-bit grayscale PNG (cK)      | yes          |               |          |
//! | InfraTec IRB (uncompressed)    | yes          |               | yes      |
//! | Testo BMT                      | yes          | yes           | yes      |
//!
//! Every input is treated as hostile: malformed files return an [`Error`], never a panic.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#![deny(clippy::indexing_slicing)]

pub mod align;
pub mod building;
mod bytes;
pub mod compare;
pub mod compose;
pub mod difference;
pub mod emissivity;
pub mod flir;
pub mod formula;
pub mod histogram;
pub mod humidity;
pub mod infratec;
pub mod measure;
pub mod palette;
pub mod plain;
pub mod radiometry;
pub mod region;
pub mod register;
pub mod sensors;
pub mod size;
pub mod stitch;
pub mod testo;
pub mod testo881;
pub mod threshold;
pub mod uncertainty;
pub mod units;

use std::path::Path;

use serde::Serialize;

pub use compose::Mode;
pub use measure::{Measurement, RegionParameters, Shape};
pub use palette::Palette;
pub use radiometry::{Calibration, Radiometry};
pub use units::Unit;

/// Largest thermal image accepted, in pixels (far above any camera; caps allocations from hostile sizes).
pub const MAX_PIXELS: usize = 64 * 1024 * 1024;
/// Largest file read, in bytes.
pub const MAX_FILE_LEN: u64 = 512 * 1024 * 1024;

/// What went wrong reading or writing a thermogram.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read {path}: {source}")]
    Io { path: String, source: std::io::Error },
    #[error("file is larger than {MAX_FILE_LEN} bytes")]
    TooLarge,
    #[error("not a thermogram: {0}")]
    NotThermal(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("malformed file: {0}")]
    Malformed(String),
    #[error("image: {0}")]
    Image(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The file format a thermogram was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SourceFormat {
    /// JPEG with the FFF container in APP1 segments.
    RadiometricJpeg,
    /// A bare FFF container.
    Fff,
    /// Single-band TIFF holding temperatures.
    Tiff,
    /// 16-bit grayscale PNG holding centikelvin.
    Png16,
    /// InfraTec IRB file.
    Irb,
    /// Testo BMT file.
    Bmt,
}

impl SourceFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::RadiometricJpeg => "Radiometric JPEG",
            Self::Fff => "FFF container",
            Self::Tiff => "Single-band TIFF",
            Self::Png16 => "16-bit PNG",
            Self::Irb => "InfraTec IRB",
            Self::Bmt => "Testo BMT",
        }
    }
}

/// Everything known about a thermogram besides its pixels.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Metadata {
    pub camera_model: Option<String>,
    pub camera_serial: Option<String>,
    pub camera_part_number: Option<String>,
    pub camera_software: Option<String>,
    pub lens_model: Option<String>,
    pub field_of_view_deg: Option<f32>,
    pub captured: Option<chrono::DateTime<chrono::FixedOffset>>,
    /// Calibration and object parameters used to compute temperatures (radiometric files only).
    pub radiometry: Option<Radiometry>,
    /// The camera's own temperature range for this measurement, °C.
    pub camera_range_celsius: Option<(f32, f32)>,
    /// The palette the camera used, if stored.
    pub camera_palette: Option<palette::CameraPalette>,
    /// Where the photo was taken, if the camera knew.
    pub gps: Option<Gps>,
    /// The camera's alignment of the thermal image on the photo (for testo 883 and 881 BMT files, which store none,
    /// the one planck fitted for that camera).
    pub pip: Option<align::Pip>,
    /// Things the reader could not do (shown to the user, never silently dropped).
    pub notes: Vec<String>,
}

/// A position on Earth (WGS 84 degrees, north and east positive).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Gps {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude_m: Option<f32>,
}

impl Gps {
    /// Link to the position on OpenStreetMap.
    pub fn map_url(&self) -> String {
        format!("https://www.openstreetmap.org/?mlat={0:.6}&mlon={1:.6}#map=17/{0:.6}/{1:.6}", self.latitude, self.longitude)
    }
}

/// A thermal image: one temperature per pixel, in °C (`NaN` where no temperature could be computed).
#[derive(Debug, Clone)]
pub struct Thermogram {
    width: usize,
    height: usize,
    celsius: Vec<f32>,
    /// Raw sensor values (radiometric files only), kept so temperatures can be recomputed.
    raw: Option<Vec<u16>>,
    /// The visible-light photo, if the file has one (shared: cloning a thermogram does not copy it).
    pub visible: Option<std::sync::Arc<image::RgbImage>>,
    pub metadata: Metadata,
    /// Measurement tools stored by the camera.
    pub measurements: Vec<Measurement>,
    pub format: SourceFormat,
    /// The SHA-256 of the file's bytes as read ([`Thermogram::from_bytes`]); `None` when built otherwise.
    source_sha256: Option<[u8; 32]>,
    /// planck's panorama record, for a panorama read from its TIFF ([`crate::stitch::is_panorama`]): kept so a TIFF
    /// written of its temperatures keeps it too (its pixels are angles, not a camera's).
    pub(crate) panorama_record: Option<String>,
    /// For a panorama, which frame measured each pixel (from [`crate::stitch::stitch`], or its TIFF's second page).
    pub(crate) panorama_frames: Option<std::sync::Arc<crate::stitch::PanoramaFrames>>,
}

/// Minimum, maximum and mean of the valid temperatures.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Stats {
    pub min: f32,
    pub max: f32,
    pub mean: f32,
    /// Pixels with a temperature (not `NaN`).
    pub valid: usize,
}

impl Thermogram {
    /// Builds a thermogram from row-major temperatures in °C.
    pub fn new(width: usize, height: usize, celsius: Vec<f32>, format: SourceFormat) -> Result<Self> {
        let n = checked_pixels(width, height)?;
        if celsius.len() != n {
            return Err(Error::Malformed(format!("{} temperatures for a {width}×{height} image", celsius.len())));
        }
        Ok(Self {
            width,
            height,
            celsius,
            raw: None,
            visible: None,
            metadata: Metadata::default(),
            measurements: Vec::new(),
            format,
            source_sha256: None,
            panorama_record: None,
            panorama_frames: None,
        })
    }

    /// Whether temperatures come from raw sensor values and can be recomputed with other parameters.
    pub fn is_radiometric(&self) -> bool {
        self.raw.is_some()
    }

    /// Recomputes every temperature from the raw sensor values with new parameters (emissivity, distance…).
    /// Does nothing for files without raw values.
    pub fn set_radiometry(&mut self, radiometry: Radiometry) {
        let Some(raw) = self.raw.as_ref() else { return };
        let usable = radiometry.is_usable();
        let conv = radiometry.converter();
        #[allow(clippy::cast_possible_truncation)] // temperatures fit f32
        for (t, &s) in self.celsius.iter_mut().zip(raw) {
            let c = if usable { conv.celsius(f64::from(s)) as f32 } else { f32::NAN };
            // A temperature too large for f32 is none, not infinite.
            *t = if c.is_finite() { c } else { f32::NAN };
        }
        self.metadata.radiometry = Some(radiometry);
    }

    /// The thermogram with `p` in place of its parameters (the image's for those `p` doesn't give): what a
    /// measurement with its own parameters reads. `None` where temperatures can't be recomputed (no raw values or
    /// no parameters).
    pub fn with_parameters(&self, p: &RegionParameters) -> Option<Thermogram> {
        let r = self.metadata.radiometry.filter(|_| self.is_radiometric())?;
        let mut t = self.clone();
        t.set_radiometry(p.applied_to(r));
        Some(t)
    }

    /// Takes the temperature of pixel (`x`, `y`) from `from`, a thermogram of the same size (this image recomputed
    /// with other parameters, [`Thermogram::with_parameters`]): a picture made of several. Nothing happens outside
    /// either image.
    pub fn take_pixel(&mut self, from: &Thermogram, x: usize, y: usize) {
        if (from.width, from.height) != (self.width, self.height) || x >= self.width || y >= self.height {
            return;
        }
        let i = y * self.width + x;
        if let (Some(to), Some(&c)) = (self.celsius.get_mut(i), from.celsius.get(i)) {
            *to = c;
        }
    }

    /// Identifies the image's sensor data: 64-bit FNV-1a over the width, height and the raw values (radiometric
    /// files) or the temperatures as read (others), all little-endian. Parameters set later don't change it, as
    /// they leave the raw values alone; metadata and the visible photo don't count. Not a security hash: it tells a
    /// changed or different image from the one an analysis was saved for.
    pub fn fingerprint(&self) -> u64 {
        const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut h = OFFSET;
        let mut eat = |bytes: &[u8]| {
            for &b in bytes {
                h = (h ^ u64::from(b)).wrapping_mul(PRIME);
            }
        };
        eat(&(self.width as u64).to_le_bytes());
        eat(&(self.height as u64).to_le_bytes());
        match &self.raw {
            Some(raw) => raw.iter().for_each(|v| eat(&v.to_le_bytes())),
            None => self.celsius.iter().for_each(|v| eat(&v.to_bits().to_le_bytes())),
        }
        h
    }

    /// How many pixels have no temperature.
    pub fn without_temperature(&self) -> usize {
        self.celsius.iter().filter(|t| !t.is_finite()).count()
    }

    /// How many pixels have raw values outside the calibration table's points (none under any parameters).
    pub fn outside_calibration(&self) -> usize {
        let (Some(r), Some(raw)) = (self.metadata.radiometry, self.raw.as_deref()) else { return 0 };
        raw.iter().filter(|&&v| !r.calibration.covers(f64::from(v))).count()
    }

    /// Raw sensor value at a pixel (radiometric files only).
    pub fn raw_at(&self, x: usize, y: usize) -> Option<u16> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.raw.as_ref()?.get(y.checked_mul(self.width)?.checked_add(x)?).copied()
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Row-major temperatures in °C.
    pub fn celsius(&self) -> &[f32] {
        &self.celsius
    }

    /// Temperature at a pixel in °C; `None` outside the image or where there is no temperature.
    pub fn at(&self, x: usize, y: usize) -> Option<f32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = y.checked_mul(self.width)?.checked_add(x)?;
        self.celsius.get(i).copied().filter(|t| t.is_finite())
    }

    /// Statistics over the valid pixels; `None` if no pixel has a temperature.
    pub fn stats(&self) -> Option<Stats> {
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        let mut sum = 0.0f64;
        let mut valid = 0usize;
        for &t in self.celsius.iter().filter(|t| t.is_finite()) {
            min = min.min(t);
            max = max.max(t);
            sum += f64::from(t);
            valid += 1;
        }
        if valid == 0 {
            return None;
        }
        #[allow(clippy::cast_precision_loss)] // a mean does not need every bit of the count
        let mean = (sum / valid as f64) as f32;
        Some(Stats { min, max, mean, valid })
    }

    /// Opens a file, choosing the reader from its contents (not its extension).
    pub fn open(path: &Path) -> Result<Self> {
        let io = |source| Error::Io { path: path.display().to_string(), source };
        let meta = std::fs::metadata(path).map_err(io)?;
        // Reading a FIFO or device would block or never end.
        if !meta.is_file() {
            return Err(Error::Unsupported(format!("{} is not a regular file", path.display())));
        }
        let len = meta.len();
        if len > MAX_FILE_LEN {
            return Err(Error::TooLarge);
        }
        let data = std::fs::read(path).map_err(io)?;
        Self::from_bytes(&data)
    }

    /// Whether a file starting with `start` is of a kind planck reads thermograms from (by its first bytes, as
    /// [`Thermogram::from_bytes`] chooses its reader): FLIR FFF, JPEG, TIFF, PNG, InfraTec IRB or BMP (an older
    /// Testo BMT).
    pub fn looks_like_one(start: &[u8]) -> bool {
        [&b"FFF\0"[..], &[0xFF, 0xD8], b"II*\0", b"MM\0*", b"\x89PNG\r\n\x1a\n", infratec::MAGIC, b"BM"].iter().any(|m| start.starts_with(m))
    }

    /// The SHA-256 of the file this was read from, as lower-case hex: the bytes [`Thermogram::from_bytes`] read, so it
    /// names exactly the file the temperatures come from even if the file changes later.
    pub fn source_sha256(&self) -> Option<String> {
        self.source_sha256.map(|d| d.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// planck's panorama record, for a panorama read from its TIFF: what a TIFF of its temperatures keeps
    /// ([`plain::tiff_bytes`]).
    pub fn panorama_record(&self) -> Option<&str> {
        self.panorama_record.as_deref()
    }

    /// For a panorama, which frame measured each pixel (`None` for any other image, or a panorama whose TIFF doesn't
    /// keep it).
    pub fn panorama_frames(&self) -> Option<&crate::stitch::PanoramaFrames> {
        self.panorama_frames.as_deref()
    }

    /// The name of the frame that measured pixel (`x`, `y`) of a panorama; `None` where none did, or for another image.
    pub fn panorama_frame_at(&self, x: usize, y: usize) -> Option<&str> {
        let f = self.panorama_frames()?;
        if x >= self.width || y >= self.height {
            return None;
        }
        let k = *f.at.get(y * self.width + x)?;
        if k == crate::stitch::PanoramaFrames::NONE {
            return None;
        }
        f.names.get(usize::from(k)).map(String::as_str)
    }

    /// Reads a thermogram from the bytes of a file.
    pub fn from_bytes(data: &[u8]) -> Result<Self> {
        use sha2::Digest;
        let mut t = Self::read(data)?;
        t.source_sha256 = Some(sha2::Sha256::digest(data).into());
        Ok(t)
    }

    fn read(data: &[u8]) -> Result<Self> {
        if data.starts_with(b"FFF\0") {
            flir::read_fff(data, SourceFormat::Fff)
        } else if data.starts_with(&[0xFF, 0xD8]) {
            // A Testo BMT starts with an ordinary JPEG preview; look for its container only when the JPEG has
            // no FLIR data.
            match flir::read_jpeg(data) {
                Err(Error::NotThermal(e)) => match testo::find_container(data) {
                    Some(at) => testo::read(data, at),
                    None => Err(Error::NotThermal(e)),
                },
                other => other,
            }
        } else if data.starts_with(b"II*\0") || data.starts_with(b"MM\0*") {
            plain::read_tiff(data)
        } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            plain::read_png16(data)
        } else if data.starts_with(infratec::MAGIC) {
            infratec::read(data)
        } else if data.starts_with(b"BM") {
            // An older Testo BMT starts with a BMP preview.
            testo881::read(data)
        } else {
            Err(Error::NotThermal("unknown file type".to_owned()))
        }
    }
}

/// `width * height`, rejecting empty and oversized images.
pub(crate) fn checked_pixels(width: usize, height: usize) -> Result<usize> {
    let n = width.checked_mul(height).ok_or_else(|| Error::Malformed("image size overflows".to_owned()))?;
    if n == 0 {
        return Err(Error::Malformed(format!("empty image ({width}×{height})")));
    }
    if n > MAX_PIXELS {
        return Err(Error::Unsupported(format!("image of {width}×{height} pixels is too large")));
    }
    Ok(n)
}

/// What identifies a file whatever its path: its device and inode on Unix (so a file renamed keeps it), its
/// canonical path elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileId {
    #[cfg(unix)]
    id: (u64, u64),
    #[cfg(not(unix))]
    id: std::path::PathBuf,
}

/// The identity of the file at `path`, if there is one.
pub fn file_id(path: &Path) -> Option<FileId> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path).ok()?;
        Some(FileId { id: (m.dev(), m.ino()) })
    }
    #[cfg(not(unix))]
    {
        std::fs::canonicalize(path).ok().map(|id| FileId { id })
    }
}

/// Whether two paths name the same existing file, also through symbolic and (on Unix) hard links.
pub fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ma.dev() == mb.dev() && ma.ino() == mb.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = (ma, mb);
        matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
    }
}

/// Cheap check, from a few header bytes, whether a file is likely a thermogram planck can open (for folder
/// browsing: ordinary photos are skipped without reading them). JPEG segment bodies are skipped by seeking.
pub fn probe(path: &Path) -> bool {
    // Regular files only: opening a FIFO would block.
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if !meta.is_file() {
        return false;
    }
    let Ok(f) = std::fs::File::open(path) else { return false };
    probe_reader(f, meta.len(), is_bmt_name(path))
}

/// Whether an open file of `len` bytes, by its content alone (whatever its name), is a camera's thermogram that
/// planck reads: an FFF container, an InfraTec IRB, a JPEG holding FLIR thermal data or a Testo container
/// anywhere in it, or a BMP followed by an older Testo BMT's records, recognised as [`Thermogram::from_bytes`]
/// recognises them. These are formats planck reads but never writes, so no export of planck's is one (a plain TIFF
/// or 16-bit PNG may be). A JPEG or BMP is read whole (as its reader does, up to [`MAX_FILE_LEN`]; a larger one
/// planck doesn't open); other files only their first bytes. An error if the file can't be read to tell.
pub fn is_camera_file<R: std::io::Read + std::io::Seek>(mut f: R, len: u64) -> std::io::Result<bool> {
    use std::io::{Read, SeekFrom};
    let mut head = Vec::with_capacity(8);
    (&mut f).take(8).read_to_end(&mut head)?;
    if head.starts_with(b"FFF\0") || head.starts_with(infratec::MAGIC) {
        return Ok(true);
    }
    let bmp = head.starts_with(b"BM");
    if !(head.starts_with(&[0xFF, 0xD8]) || bmp) || len > MAX_FILE_LEN {
        return Ok(false);
    }
    f.seek(SeekFrom::Start(0))?;
    let mut data = Vec::new();
    f.take(MAX_FILE_LEN).read_to_end(&mut data)?;
    if bmp {
        return Ok(testo881::is_file(&data));
    }
    // FLIR segments found as its reader walks them (not joined), or a Testo container whose header reads and whose
    // parts fit in the file, as its reader needs: not merely the marker text somewhere.
    Ok(flir::has_fff(&data) || testo::container_fits(&data, data.len() as u64))
}

/// [`probe`] for a file already in memory (the browser's picked or dropped files); `name` is its file name.
pub fn probe_bytes(name: &str, data: &[u8]) -> bool {
    probe_reader(std::io::Cursor::new(data), data.len() as u64, is_bmt_name(Path::new(name)))
}

fn is_bmt_name(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("bmt"))
}

fn probe_reader<R: std::io::Read + std::io::Seek>(mut f: R, len: u64, bmt: bool) -> bool {
    use std::io::{Read, SeekFrom};
    let mut head = [0u8; 26];
    let Ok(n) = f.read(&mut head) else { return false };
    let head = head.get(..n).unwrap_or_default();
    if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") {
        // planck's maps of other quantities are passed over like an ordinary image: they hold no temperatures.
        return plain::map_of(f).is_none();
    }
    if head.starts_with(b"FFF\0") || head.starts_with(infratec::MAGIC) {
        return true;
    }
    // An older Testo BMT: a BMP preview and its records (about 1 MB), read whole as its reader does. Only files
    // named .bmt are read, so folders of ordinary BMPs are not.
    if head.starts_with(b"BM") {
        let mut data = Vec::new();
        return bmt
            && len <= MAX_FILE_LEN
            && f.seek(SeekFrom::Start(0)).and_then(|_| (&mut f).take(MAX_FILE_LEN).read_to_end(&mut data)).is_ok()
            && testo881::is_file(&data);
    }
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        // IHDR: bit depth 16, colour type 0 (grayscale).
        return head.get(24) == Some(&16) && head.get(25) == Some(&0);
    }
    if !head.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    // A Testo BMT is an ordinary JPEG preview followed by its container; the preview is small, so the
    // container header lies within the first megabyte. Only files named .bmt are searched.
    if bmt {
        let mut start = Vec::new();
        if f.seek(SeekFrom::Start(0)).and_then(|_| (&mut f).take(1024 * 1024).read_to_end(&mut start)).is_err() {
            return false;
        }
        return testo::container_fits(&start, len);
    }
    // Walk the segments like the reader does: 0xFF fill bytes and stand-alone markers carry no length.
    let mut at = 2u64;
    for _ in 0..256 {
        let mut hdr = [0u8; 9];
        if f.seek(SeekFrom::Start(at)).is_err() {
            return false;
        }
        let Ok(n) = f.read(&mut hdr) else { return false };
        let hdr = hdr.get(..n).unwrap_or_default();
        match hdr {
            [0xFF, 0xFF, ..] => at = at.saturating_add(1),
            [0xFF, 0x01 | 0xD0..=0xD7, ..] => at = at.saturating_add(2),
            [0xFF, 0xDA | 0xD9, ..] => return false,
            [0xFF, 0xE1, _, _, rest @ ..] if rest.starts_with(b"FLIR\0") => return true,
            [0xFF, _, hi, lo, ..] => at = at.saturating_add(2).saturating_add(u64::from(u16::from_be_bytes([*hi, *lo]))),
            _ => return false,
        }
    }
    false
}

/// File extensions planck opens (for folder browsing and file dialogs).
pub const EXTENSIONS: &[&str] = &["jpg", "jpeg", "fff", "tif", "tiff", "png", "irb", "bmt"];
