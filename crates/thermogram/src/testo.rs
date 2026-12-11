//! Testo `.bmt` files (testo 865/868/871/872/883 and others of that generation).
//!
//! A BMT file is a JPEG preview followed by a `<ToFo …>` header naming the sizes of an XML schema and a data
//! block. The schema lists every field (name, type, size) in groups; the data block holds the fields one after
//! another in schema order. The thermal image is the field `Images/Ir`: a matrix header and one 16-bit value
//! per pixel that maps linearly to −101..1001 °C, already corrected by the camera for emissivity and
//! surroundings. Layout and sources: `docs/formats.md`.

use std::collections::HashMap;

use crate::bytes::{Order, Reader, us};
use crate::flir::{MAX_PHOTO_PIXELS, decode_image_max};
use crate::measure::{Measurement, Shape};
use crate::palette::CameraPalette;
use crate::{Error, Result, SourceFormat, Thermogram, checked_pixels};

/// Where the container header starts.
const TOFO: &[u8] = b"<ToFo";
/// Largest schema read, in bytes (real schemas are about 8 KB).
const MAX_SCHEMA: usize = 4 * 1024 * 1024;
/// Most schema fields (a testo 883 has about 100), the deepest group nesting and the longest name accepted.
const MAX_FIELDS: usize = 10_000;
const MAX_DEPTH: usize = 32;
const MAX_NAME: usize = 256;
/// Longest text kept (camera model, palette name) and most palette colours kept (real files: 9 to 120).
const MAX_TEXT: usize = 64;
const MAX_COLORS: usize = 1024;
/// The fields planck uses (paths below the root group); the others are only skipped over.
const WANTED: &[&str] = &[
    "Images/Ir",
    "Images/Vis",
    "DeviceInfo/DeviceName",
    "DeviceInfo/FirmwareVersion",
    "Serial",
    "ActiveLens/FovHorizontal",
    "ActiveMeasRange/Bottom",
    "ActiveMeasRange/Top",
    "Palette/ActivePalette",
    "Palette/Colors",
    "Environment/EmissivityValue",
    "Environment/EmissivityValueOriginal",
    "Environment/ReflectedTemperature",
    "Environment/ReflectedTemperatureOriginal",
    "WAS_SAVED_BY_IRSOFT",
    "ProtectiveGlass/Attached",
    "ProtectiveGlass/Transmission",
    "MeasAreas/CenterArea/Visible",
    "MeasAreas/CenterArea/Rect",
];
/// Spots planck shows, with their labels.
const SPOTS: &[(&str, &str)] = &[
    ("CenterSpot", "Centre"),
    ("HotSpot", "Hot spot"),
    ("ColdSpot", "Cold spot"),
    ("MeasPoint1", "Sp1"),
    ("MeasPoint2", "Sp2"),
    ("MeasPoint3", "Sp3"),
    ("MeasPoint4", "Sp4"),
    ("MeasPoint5", "Sp5"),
];

fn wanted(path: &str) -> bool {
    WANTED.contains(&path)
        || path
            .strip_prefix("MeasPoints/")
            .and_then(|p| p.split_once('/'))
            .is_some_and(|(spot, field)| SPOTS.iter().any(|(s, _)| *s == spot) && (field == "Visible" || field == "Position"))
}
/// The testo 883's photo alignment, which its files don't store; fitted by planck's edge search on the maintainer's
/// files (docs/formats.md). The camera model it holds for, as the file names it.
const T883: &str = "testo 883";
/// Tangent of half the photo's horizontal field of view (about 55°: 1.94 times as wide as the 30° lens).
const T883_PHOTO_TAN: f32 = 0.5198;
/// The photo size the offset was fitted on, and the offset of the thermal image's centre from the photo's centre
/// there, photo pixels (right and down).
const T883_PHOTO: (u32, u32) = (2592, 1944);
const T883_OFFSET: (f32, f32) = (31.0, 42.0);

/// The alignment planck assumes for a BMT file, which stores none: the testo 883's, for its lens's field of view
/// (`fov_deg`, horizontal) and a photo of the 883's shape (`photo`); offsets scale with the photo. None for other
/// cameras, an unknown lens or another photo shape.
fn derived_pip(model: Option<&str>, fov_deg: Option<f32>, photo: (u32, u32)) -> Option<crate::align::Pip> {
    if model != Some(T883) || photo.0 == 0 || u64::from(photo.0) * u64::from(T883_PHOTO.1) != u64::from(photo.1) * u64::from(T883_PHOTO.0) {
        return None;
    }
    let fov = fov_deg.filter(|f| (1.0..=120.0).contains(f))?;
    let real_to_ir = T883_PHOTO_TAN / (fov.to_radians() / 2.0).tan();
    #[allow(clippy::cast_precision_loss)] // photo sizes are far below 2^24
    let k = photo.0 as f32 / T883_PHOTO.0 as f32;
    #[allow(clippy::cast_possible_truncation)] // a few dozen pixels on real photos; clamped
    let offset = |o: f32| (o * k).round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
    Some(crate::align::Pip {
        real_to_ir,
        offset_x: offset(T883_OFFSET.0),
        offset_y: offset(T883_OFFSET.1),
        // An empty crop: the whole thermal image is shown, whatever its size (`Geometry::from_pip`).
        crop_x1: 0,
        crop_x2: -1,
        crop_y1: 0,
        crop_y2: -1,
    })
}

/// The image's 16-bit values span this range, °C.
const RANGE_C: (f64, f64) = (-101.0, 1001.0);

/// Offset of the container header, if the bytes hold one (searched after a JPEG preview).
pub fn find_container(data: &[u8]) -> Option<usize> {
    data.windows(TOFO.len()).position(|w| w == TOFO)
}

/// One field of the schema: its type and where its bytes lie in the data block.
struct Field {
    kind: String,
    offset: usize,
    size: usize,
}

/// The container header: where the schema starts (relative to the header), the schema and data sizes, and the
/// byte order.
struct Header {
    end: usize,
    schema_len: usize,
    data_len: usize,
    order: Order,
}

fn header(rest: &[u8]) -> Result<Header> {
    // Without a closed header and its sizes this is not a BMT container (an ordinary JPEG can contain `<ToFo`).
    let end = find(rest, b"ToFo>").ok_or_else(|| Error::NotThermal("no BMT container".to_owned()))?.saturating_add(5);
    let text = std::str::from_utf8(rest.get(..end).unwrap_or_default()).map_err(|_| Error::NotThermal("BMT header is not text".to_owned()))?;
    let tag = |name: &str| -> Option<&str> {
        let i = text.find(&format!("<{name} "))?;
        text.get(i..).and_then(|s| s.get(..s.find('>')?))
    };
    let number = |name: &str| -> Result<usize> {
        tag(name)
            .and_then(|t| attr(t, "size"))
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| Error::NotThermal(format!("BMT header without a {name} size")))
    };
    let (schema_len, data_len) = (number("xml")?, number("data")?);
    if schema_len > MAX_SCHEMA {
        return Err(Error::Unsupported(format!("BMT schema of {schema_len} bytes")));
    }
    let order = match tag("data").and_then(|t| attr(t, "endianness")).as_deref() {
        Some("little") | None => Order::Little,
        Some("big") => Order::Big,
        Some(other) => return Err(Error::Unsupported(format!("BMT data in {other:?} byte order"))),
    };
    Ok(Header { end, schema_len, data_len, order })
}

/// Whether `start` (the first bytes of a file of `file_len` bytes) holds a complete BMT container header whose
/// schema and data fit in the file. For folder browsing: files that only mention `<ToFo` are not opened.
pub fn container_fits(start: &[u8], file_len: u64) -> bool {
    let Some(at) = find_container(start) else { return false };
    let Ok(h) = header(start.get(at..).unwrap_or_default()) else { return false };
    let needed =
        at.checked_add(h.end).and_then(|n| n.checked_add(h.schema_len)).and_then(|n| n.checked_add(1)).and_then(|n| n.checked_add(h.data_len));
    needed.and_then(|n| u64::try_from(n).ok()).is_some_and(|n| n <= file_len)
}

/// Reads a BMT file whose container header starts at `at`.
pub fn read(data: &[u8], at: usize) -> Result<Thermogram> {
    let rest = data.get(at..).ok_or_else(|| Error::Malformed("BMT header outside the file".to_owned()))?;
    let Header { end, schema_len, data_len, order } = header(rest)?;
    // The schema starts right after the header; one separator byte follows it.
    let schema_at = at.checked_add(end).ok_or_else(|| Error::Malformed("BMT offsets overflow".to_owned()))?;
    let r = Reader::new(data, order, "BMT file");
    let schema = String::from_utf8_lossy(r.bytes(schema_at, schema_len)?);
    let data_at = schema_at.saturating_add(schema_len).saturating_add(1);
    let block = r.bytes(data_at, data_len)?;
    let fields = read_schema(&schema)?;

    let mut values: HashMap<String, (String, &[u8])> = HashMap::new();
    for (path, f) in fields {
        let bytes = f
            .offset
            .checked_add(f.size)
            .and_then(|end| block.get(f.offset..end))
            .ok_or_else(|| Error::Malformed(format!("BMT field {path} lies past the data block")))?;
        values.insert(path, (f.kind, bytes));
    }
    Fields { values, order }.thermogram()
}

/// Field values by path (groups below the root joined with `/`).
struct Fields<'a> {
    values: HashMap<String, (String, &'a [u8])>,
    order: Order,
}

impl<'a> Fields<'a> {
    fn raw(&self, path: &str) -> Option<Reader<'a>> {
        self.values.get(path).map(|(_, b)| Reader::new(b, self.order, "BMT field"))
    }

    fn f32(&self, path: &str) -> Option<f64> {
        self.raw(path)?.f32(0).ok().map(f64::from).filter(|v| v.is_finite())
    }

    /// A `Temperature<…>` field (kelvin) in °C.
    fn celsius(&self, path: &str) -> Option<f64> {
        self.f32(path).map(|k| k - 273.15)
    }

    fn bool(&self, path: &str) -> Option<bool> {
        Some(self.raw(path)?.bytes(0, 1).ok()?.first()? != &0)
    }

    fn u64(&self, path: &str) -> Option<u64> {
        let r = self.raw(path)?;
        let (lo, hi) = (u64::from(r.u32(0).ok()?), u64::from(r.u32(4).ok()?));
        Some(match self.order {
            Order::Little => hi << 32 | lo,
            Order::Big => lo << 32 | hi,
        })
    }

    /// Length-prefixed bytes (`string`, `vecuint8`).
    fn vec(&self, path: &str) -> Option<&'a [u8]> {
        let r = self.raw(path)?;
        r.bytes(4, us(r.u32(0).ok()?)).ok()
    }

    fn text(&self, path: &str) -> Option<String> {
        let s: String = self
            .vec(path)?
            .iter()
            .take_while(|&&c| c != 0)
            .take(MAX_TEXT)
            .map(|&c| if c.is_ascii_graphic() || c == b' ' { char::from(c) } else { '?' })
            .collect();
        let s = s.trim().to_owned();
        (!s.is_empty()).then_some(s)
    }

    fn point(&self, path: &str) -> Option<(i32, i32)> {
        let r = self.raw(path)?;
        Some((r.i32(0).ok()?, r.i32(4).ok()?))
    }

    fn thermogram(&self) -> Result<Thermogram> {
        let ir = self.raw("Images/Ir").ok_or_else(|| Error::NotThermal("BMT file without a thermal image".to_owned()))?;
        if self.values.get("Images/Ir").is_some_and(|(kind, _)| kind != "cvmat") {
            return Err(Error::Unsupported("BMT thermal image is not a matrix".to_owned()));
        }
        let head: Vec<i32> = (0..6).map(|i| ir.i32(i * 4)).collect::<Result<_>>()?;
        let [_dims, rows, cols, depth, channels, elem] = head.as_slice() else { return Err(Error::Malformed("BMT image header".to_owned())) };
        // Depth 2 is 16-bit unsigned; one channel of two bytes.
        if (*depth, *channels, *elem) != (2, 1, 2) {
            return Err(Error::Unsupported(format!("BMT image with depth {depth}, {channels} channels of {elem} bytes")));
        }
        let (width, height) = (usize::try_from(*cols).unwrap_or(0), usize::try_from(*rows).unwrap_or(0));
        let n = checked_pixels(width, height)?;
        let (lo, hi) = RANGE_C;
        let celsius: Vec<f32> = (0..n)
            .map(|i| {
                #[allow(clippy::cast_possible_truncation)] // temperatures fit f32
                ir.u16(24usize.saturating_add(i.saturating_mul(2))).map(|v| (lo + f64::from(v) * (hi - lo) / 65535.0) as f32)
            })
            .collect::<Result<_>>()?;
        let mut t = Thermogram::new(width, height, celsius, SourceFormat::Bmt)?;

        let m = &mut t.metadata;
        let mut notes = Vec::new();
        m.camera_model = self.text("DeviceInfo/DeviceName");
        m.camera_serial = self.u64("Serial").filter(|&s| s != 0).map(|s| s.to_string());
        if let Some(v) = self.raw("DeviceInfo/FirmwareVersion")
            && let (Ok(a), Ok(b), Ok(c)) = (v.u32(0), v.u32(4), v.u32(8))
        {
            m.camera_software = Some(format!("firmware {a}.{b}.{c}"));
        }
        m.field_of_view_deg = self.raw("ActiveLens/FovHorizontal").and_then(|r| r.u16(0).ok()).filter(|&v| v > 0).map(f32::from);
        #[allow(clippy::cast_possible_truncation)] // temperatures fit f32
        if let (Some(lo), Some(hi)) = (self.celsius("ActiveMeasRange/Bottom"), self.celsius("ActiveMeasRange/Top"))
            && lo < hi
        {
            m.camera_range_celsius = Some((lo as f32, hi as f32));
        }
        if let Some(c) = self.vec("Palette/Colors") {
            let colors: Vec<[u8; 3]> = c.as_chunks::<3>().0.iter().take(MAX_COLORS.saturating_add(1)).copied().collect();
            if colors.len() > MAX_COLORS {
                notes.push(format!("camera palette with more than {MAX_COLORS} colours not used"));
            } else if colors.len() >= 2 {
                m.camera_palette = Some(CameraPalette { name: self.text("Palette/ActivePalette"), colors });
            }
        }
        // The image holds the camera's temperatures. The camera writes its settings twice (plain and `…Original`);
        // PC software that changes them later overwrites only the plain ones and recomputes for display
        // (docs/formats.md).
        let emissivity = self.f32("Environment/EmissivityValueOriginal").or_else(|| self.f32("Environment/EmissivityValue"));
        let reflected = self.celsius("Environment/ReflectedTemperatureOriginal").or_else(|| self.celsius("Environment/ReflectedTemperature"));
        #[allow(clippy::cast_possible_truncation)] // temperatures fit f32
        let shown_c = |c: f64| crate::Unit::Celsius.format(Some(c as f32));
        let mut conditions = Vec::new();
        if let Some(e) = emissivity {
            conditions.push(format!("emissivity {e:.2}"));
        }
        if let Some(c) = reflected {
            conditions.push(format!("reflected temperature {}", shown_c(c)));
        }
        if self.bool("ProtectiveGlass/Attached") == Some(true)
            && let Some(w) = self.f32("ProtectiveGlass/Transmission")
        {
            conditions.push(format!("protective glass with {:.0} % transmission", w * 100.0));
        }
        notes.push(format!(
            "temperatures as the camera computed them{}; planck cannot recompute them with other parameters",
            if conditions.is_empty() { String::new() } else { format!(" ({})", conditions.join(", ")) }
        ));
        // Compared as shown, so a change too small to see is not reported as one.
        let mut changed = Vec::new();
        if let (Some(now), Some(cam)) = (self.f32("Environment/EmissivityValue"), emissivity)
            && format!("{now:.2}") != format!("{cam:.2}")
        {
            changed.push(format!("emissivity {now:.2}"));
        }
        if let (Some(now), Some(cam)) = (self.celsius("Environment/ReflectedTemperature"), reflected)
            && shown_c(now) != shown_c(cam)
        {
            changed.push(format!("reflected temperature {}", shown_c(now)));
        }
        if self.values.contains_key("WAS_SAVED_BY_IRSOFT") || !changed.is_empty() {
            // The PC software also rewrites settings it keeps no originals for (air temperature, humidity).
            let what = if changed.is_empty() { String::new() } else { format!(" with {}", changed.join(", ")) };
            notes.push(format!(
                "the file was saved again by the PC software{what}; other settings may differ from the camera's too. The \
                 PC software shows temperatures for its settings, planck still shows the camera's"
            ));
        }

        if self.values.contains_key("Images/Vis") {
            match self.vec("Images/Vis") {
                Some(jpeg) => match decode_image_max(jpeg, MAX_PHOTO_PIXELS) {
                    Ok(photo) => t.visible = Some(std::sync::Arc::new(photo.to_rgb8())),
                    Err(e) => notes.push(format!("visible photo not shown: {e}")),
                },
                None => notes.push("visible photo not shown: its length does not fit its field".to_owned()),
            }
        }
        if let Some(photo) = &t.visible
            && let Some(pip) = derived_pip(t.metadata.camera_model.as_deref(), t.metadata.field_of_view_deg, photo.dimensions())
        {
            t.metadata.pip = Some(pip);
            notes.push(format!(
                "the file stores no photo alignment; planck places the thermal image on the photo as fitted on testo 883 \
                 files (the photo sees {:.2} times as wide), and checks it for parallax as for FLIR files",
                pip.real_to_ir
            ));
        }
        t.measurements = self.measurements();
        t.metadata.notes.extend(notes);
        Ok(t)
    }

    /// The camera's spots and centre box that were shown.
    fn measurements(&self) -> Vec<Measurement> {
        let mut out = Vec::new();
        let mut spot = |key: &str, label: String| {
            if self.bool(&format!("MeasPoints/{key}/Visible")) == Some(true)
                && let Some((x, y)) = self.point(&format!("MeasPoints/{key}/Position"))
            {
                #[allow(clippy::cast_precision_loss)] // pixel positions
                out.push(Measurement { label, shape: Shape::Spot { x: x as f32 + 0.5, y: y as f32 + 0.5 }, parameters: None });
            }
        };
        for (key, label) in SPOTS {
            spot(key, (*label).to_owned());
        }
        if self.bool("MeasAreas/CenterArea/Visible") == Some(true)
            && let Some(r) = self.raw("MeasAreas/CenterArea/Rect")
            && let (Ok(x), Ok(y), Ok(w), Ok(h)) = (r.i32(0), r.i32(4), r.i32(8), r.i32(12))
            && w > 0
            && h > 0
        {
            #[allow(clippy::cast_precision_loss)] // pixel positions
            out.push(Measurement {
                label: "Centre box".to_owned(),
                shape: Shape::Area { x: x as f32, y: y as f32, w: w as f32, h: h as f32 },
                parameters: None,
            });
        }
        out
    }
}

/// The fields planck uses, with their paths below the root group and their place in the data block (fields lie
/// one after another in schema order). Paths are built in one buffer, so long names cannot multiply memory.
fn read_schema(xml: &str) -> Result<Vec<(String, Field)>> {
    let mut groups: Vec<String> = Vec::new();
    let mut fields = Vec::new();
    let (mut count, mut offset) = (0usize, 0usize);
    let mut path = String::new();
    let mut rest = xml;
    let named = |tag: &str| -> Result<String> {
        let name = attr(tag, "name").unwrap_or_default();
        if name.len() > MAX_NAME {
            return Err(Error::Unsupported(format!("BMT schema name of {} bytes", name.len())));
        }
        Ok(name)
    };
    while let Some(open) = rest.find('<') {
        let after = rest.get(open.saturating_add(1)..).unwrap_or_default();
        let Some(close) = after.find('>') else { break };
        let tag = after.get(..close).unwrap_or_default();
        rest = after.get(close.saturating_add(1)..).unwrap_or_default();
        if tag.starts_with("/group") {
            groups.pop();
        } else if tag.starts_with("group ") {
            if groups.len() >= MAX_DEPTH {
                return Err(Error::Unsupported("BMT schema nests too deeply".to_owned()));
            }
            let name = named(tag)?;
            if !tag.ends_with('/') {
                groups.push(name);
            }
        } else if tag.starts_with("item ") {
            count = count.saturating_add(1);
            if count > MAX_FIELDS {
                return Err(Error::Unsupported("BMT schema has too many fields".to_owned()));
            }
            let size: usize =
                attr(tag, "size").and_then(|s| s.parse().ok()).ok_or_else(|| Error::Malformed("BMT field without a size".to_owned()))?;
            let name = named(tag)?;
            path.clear();
            for g in groups.iter().skip(1) {
                path.push_str(g);
                path.push('/');
            }
            path.push_str(&name);
            if wanted(&path) {
                fields.push((path.clone(), Field { kind: attr(tag, "type").unwrap_or_default(), offset, size }));
            }
            offset = offset.checked_add(size).ok_or_else(|| Error::Malformed("BMT field sizes overflow".to_owned()))?;
        }
    }
    Ok(fields)
}

/// The value of `key="…"` in a tag, with XML entities resolved.
fn attr(tag: &str, key: &str) -> Option<String> {
    let start = tag.find(&format!(" {key}=\""))?.saturating_add(key.len()).saturating_add(3);
    let value = tag.get(start..)?;
    let value = value.get(..value.find('"')?)?;
    Some(value.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}
