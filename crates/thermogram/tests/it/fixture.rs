//! Builds synthetic radiometric files (FFF containers and JPEGs carrying them) with the layout planck reads.

use planck_thermogram::Radiometry;
use planck_thermogram::radiometry::Calibration;

/// Planck constants `R1, R2, B, F, O` of the synthetic FLIR camera.
const PLANCK: (f64, f64, f64, f64, f64) = (16716.381, 0.018422224, 1430.9, 1.0, -1351.0);

/// A measurement tool to store.
#[derive(Clone)]
pub struct Tool {
    pub shown: bool,
    pub kind: u16,
    pub params: Vec<i16>,
    pub label: String,
}

#[derive(Clone)]
pub struct Builder {
    pub width: usize,
    pub height: usize,
    /// Temperature at each pixel, row-major.
    pub celsius: Vec<f32>,
    pub raw_as_png: bool,
    pub segment_len: usize,
    pub reverse_segments: bool,
    pub realistic_atmosphere: bool,
    pub tools: Vec<Tool>,
    pub gps: Option<(f64, f64, char, char)>,
    pub photo: Option<image::RgbImage>,
    /// Raw bytes for the embedded photo, instead of encoding `photo`.
    pub photo_bytes: Option<Vec<u8>>,
    /// Photo-to-thermal field-of-view ratio for the PiP record.
    pub real_to_ir: f32,
    /// Emissivity written to the file instead of the one the raw values were made with.
    pub stored_emissivity: Option<f64>,
    /// No number (`NaN`) for the window's temperature, which a window letting everything through doesn't use.
    pub window_c_none: bool,
    /// Window transmission written to the file instead of the one the raw values were made with (1).
    pub stored_window_transmission: Option<f64>,
    /// The capture time: seconds since 1970 (UTC; 0 for none) and the camera's zone as minutes east of UTC.
    pub captured: (u32, i16),
}

impl Builder {
    /// Temperatures rising from `lo` at the top-left to `hi` at the bottom-right.
    pub fn gradient(width: usize, height: usize, lo: f32, hi: f32) -> Builder {
        let span = (width + height - 2).max(1) as f32;
        let celsius = (0..height).flat_map(|y| (0..width).map(move |x| lo + (hi - lo) * (x + y) as f32 / span)).collect();
        Builder {
            width,
            height,
            celsius,
            raw_as_png: false,
            segment_len: 60_000,
            reverse_segments: false,
            realistic_atmosphere: false,
            tools: Vec::new(),
            gps: Some((47.5, 8.7, 'N', 'E')),
            photo: None,
            photo_bytes: None,
            real_to_ir: 1.25,
            stored_emissivity: None,
            window_c_none: false,
            stored_window_transmission: None,
            captured: (1_700_000_000, 60),
        }
    }

    /// Random 6-pixel blocks in the thermal image and the same blocks, inverted, on a photo `scale` times
    /// larger, displaced by `parallax` photo pixels from where the stored alignment puts them.
    pub fn pattern_with_photo(width: usize, height: usize, scale: f32, parallax: (f32, f32)) -> Builder {
        let block = |x: f32, y: f32| -> f32 {
            let (bx, by) = ((x / 6.0).floor() as i64, (y / 6.0).floor() as i64);
            let mut h = (bx.wrapping_mul(73_856_093) ^ by.wrapping_mul(19_349_663)) as u64;
            h ^= h >> 13;
            h = h.wrapping_mul(0x5bd1_e995);
            h ^= h >> 15;
            (h & 1) as f32
        };
        let mut b = Builder::gradient(width, height, 0.0, 1.0);
        b.celsius = (0..height).flat_map(|y| (0..width).map(move |x| 10.0 + 20.0 * block(x as f32 + 0.5, y as f32 + 0.5))).collect();
        let (pw, ph) = ((width as f32 * scale * b.real_to_ir).round() as u32, (height as f32 * scale * b.real_to_ir).round() as u32);
        let (ox, oy) = (pw as f32 / 2.0 - scale * width as f32 / 2.0 + parallax.0, ph as f32 / 2.0 - scale * height as f32 / 2.0 + parallax.1);
        b.photo = Some(image::RgbImage::from_fn(pw, ph, |px, py| {
            let (tx, ty) = ((px as f32 + 0.5 - ox) / scale, (py as f32 + 0.5 - oy) / scale);
            let v = if tx >= 0.0 && ty >= 0.0 && tx < width as f32 && ty < height as f32 { 1.0 - block(tx, ty) } else { 0.5 };
            let g = (40.0 + 170.0 * v) as u8;
            image::Rgb([g, g, g])
        }));
        b
    }

    pub fn celsius_at(&self, x: usize, y: usize) -> f32 {
        self.celsius[y * self.width + x]
    }

    pub fn radiometry(&self) -> Radiometry {
        let (a1, a2, b1, b2, x) = if self.realistic_atmosphere { (0.006569, 0.01262, -0.002276, -0.00667, 1.9) } else { (0.0, 0.0, 0.0, 0.0, 1.0) };
        Radiometry {
            calibration: Calibration::Planck { r1: PLANCK.0, r2: PLANCK.1, b: PLANCK.2, f: PLANCK.3, o: PLANCK.4 },
            emissivity: 0.95,
            distance_m: 1.0,
            reflected_c: 20.0,
            atmosphere_c: 20.0,
            humidity: 0.5,
            window_c: 20.0,
            window_transmission: 1.0,
            atm_alpha1: a1,
            atm_alpha2: a2,
            atm_beta1: b1,
            atm_beta2: b2,
            atm_x: x,
        }
    }

    fn raw_values(&self) -> Vec<u16> {
        let conv = self.radiometry().converter();
        self.celsius.iter().map(|&c| conv.raw(f64::from(c)).round().clamp(0.0, 65535.0) as u16).collect()
    }

    fn camera_info(&self) -> Vec<u8> {
        let r = self.radiometry();
        let mut v = vec![0u8; 0x400];
        put_u16(&mut v, 0, 2);
        let f = |v: &mut Vec<u8>, at: usize, x: f64| v[at..at + 4].copy_from_slice(&(x as f32).to_le_bytes());
        f(&mut v, 0x20, self.stored_emissivity.unwrap_or(r.emissivity));
        f(&mut v, 0x24, r.distance_m);
        f(&mut v, 0x28, r.reflected_c + 273.15);
        f(&mut v, 0x2c, r.atmosphere_c + 273.15);
        f(&mut v, 0x30, if self.window_c_none { f64::NAN } else { r.window_c + 273.15 });
        f(&mut v, 0x34, self.stored_window_transmission.unwrap_or(r.window_transmission));
        f(&mut v, 0x3c, r.humidity);
        let (r1, r2, b, pf, o) = PLANCK;
        f(&mut v, 0x58, r1);
        f(&mut v, 0x5c, b);
        f(&mut v, 0x60, pf);
        f(&mut v, 0x70, r.atm_alpha1);
        f(&mut v, 0x74, r.atm_alpha2);
        f(&mut v, 0x78, r.atm_beta1);
        f(&mut v, 0x7c, r.atm_beta2);
        f(&mut v, 0x80, r.atm_x);
        f(&mut v, 0x90, 120.0 + 273.15);
        f(&mut v, 0x94, -20.0 + 273.15);
        v[0xd4..0xd4 + 10].copy_from_slice(b"Test Cam 1");
        v[0x308..0x30c].copy_from_slice(&(o as i32).to_le_bytes());
        f(&mut v, 0x30c, r2);
        v[0x384..0x388].copy_from_slice(&self.captured.0.to_le_bytes());
        // Stored as minutes behind UTC.
        v[0x38c..0x38e].copy_from_slice(&(-self.captured.1).to_le_bytes());
        v
    }

    fn raw_record(&self) -> Vec<u8> {
        let mut v = vec![0u8; 32];
        put_u16(&mut v, 0, 2);
        put_u16(&mut v, 2, self.width as u16);
        put_u16(&mut v, 4, self.height as u16);
        let raw = self.raw_values();
        if self.raw_as_png {
            // Stored byte-swapped, as the cameras do.
            let swapped: Vec<u16> = raw.iter().map(|r| r.swap_bytes()).collect();
            let img = image::ImageBuffer::<image::Luma<u16>, _>::from_raw(self.width as u32, self.height as u32, swapped).unwrap();
            let mut png = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
            v.extend_from_slice(&png);
        } else {
            for r in raw {
                v.extend_from_slice(&r.to_le_bytes());
            }
        }
        v
    }

    fn photo_record(&self) -> Option<Vec<u8>> {
        if let Some(bytes) = &self.photo_bytes {
            let mut v = vec![0u8; 32];
            put_u16(&mut v, 0, 3);
            v.extend_from_slice(bytes);
            return Some(v);
        }
        let photo = self.photo.as_ref()?;
        let mut v = vec![0u8; 32];
        put_u16(&mut v, 0, 3);
        put_u16(&mut v, 2, photo.width() as u16);
        put_u16(&mut v, 4, photo.height() as u16);
        // Lossless PNG keeps the test pattern exact; the reader takes JPEG and PNG photos alike.
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(photo.clone()).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        v.extend_from_slice(&png);
        Some(v)
    }

    fn pip_record(&self) -> Option<Vec<u8>> {
        self.photo.as_ref()?;
        let mut v = vec![0u8; 96];
        v[0..4].copy_from_slice(&self.real_to_ir.to_le_bytes());
        for (i, w) in [0i16, 0, 0, self.width as i16 - 1, 0, self.height as i16 - 1].iter().enumerate() {
            v[4 + 2 * i..6 + 2 * i].copy_from_slice(&w.to_le_bytes());
        }
        Some(v)
    }

    fn measurement_record(&self) -> Vec<u8> {
        let mut v = vec![0u8; 12];
        put_u16(&mut v, 0, 1);
        put_u16(&mut v, 2, 12);
        for t in &self.tools {
            let mut label = t.label.as_bytes().to_vec();
            label.push(0);
            while label.len() % 2 != 0 {
                label.push(0);
            }
            let mut tool = vec![0u8; 36];
            put_u16(&mut tool, 0, if t.shown { 0x2c } else { 0 });
            put_u16(&mut tool, 4, (t.params.len() * 2) as u16);
            put_u16(&mut tool, 6, label.len() as u16);
            put_u16(&mut tool, 12, t.kind);
            for p in &t.params {
                tool.extend_from_slice(&p.to_le_bytes());
            }
            tool.extend_from_slice(&label);
            v.extend_from_slice(&tool);
        }
        v
    }

    fn palette_record(&self) -> Vec<u8> {
        let mut v = vec![0u8; 112];
        let n = 16u8;
        v[0] = n;
        v[80..89].copy_from_slice(b"test ramp");
        for i in 0..n {
            // Gray ramp: Y rising, no colour.
            v.extend_from_slice(&[i * 16, 128, 128]);
        }
        v
    }

    fn gps_record(&self) -> Option<Vec<u8>> {
        let (lat, lon, ns, ew) = self.gps?;
        let mut v = vec![0u8; 184];
        v[0..4].copy_from_slice(&1u32.to_le_bytes());
        v[8] = ns as u8;
        v[10] = ew as u8;
        v[16..24].copy_from_slice(&lat.abs().to_le_bytes());
        v[24..32].copy_from_slice(&lon.abs().to_le_bytes());
        v[32..36].copy_from_slice(&441.5f32.to_le_bytes());
        Some(v)
    }

    /// The FFF container.
    pub fn fff(&self) -> Vec<u8> {
        let mut records: Vec<(u16, Vec<u8>)> =
            vec![(0x20, self.camera_info()), (0x01, self.raw_record()), (0x21, self.measurement_record()), (0x22, self.palette_record())];
        if let Some(p) = self.photo_record() {
            records.push((0x0e, p));
        }
        if let Some(p) = self.pip_record() {
            records.push((0x2a, p));
        }
        if let Some(g) = self.gps_record() {
            records.push((0x2b, g));
        }
        let index_at = 64usize;
        let mut data_at = index_at + 32 * records.len();
        let mut out = vec![0u8; data_at];
        out[0..4].copy_from_slice(b"FFF\0");
        out[4..12].copy_from_slice(b"planckit");
        out[20..24].copy_from_slice(&100u32.to_be_bytes());
        out[24..28].copy_from_slice(&(index_at as u32).to_be_bytes());
        out[28..32].copy_from_slice(&(records.len() as u32).to_be_bytes());
        for (i, (kind, data)) in records.iter().enumerate() {
            let e = index_at + 32 * i;
            out[e..e + 2].copy_from_slice(&kind.to_be_bytes());
            out[e + 12..e + 16].copy_from_slice(&(data_at as u32).to_be_bytes());
            out[e + 16..e + 20].copy_from_slice(&(data.len() as u32).to_be_bytes());
            data_at += data.len();
        }
        for (_, data) in records {
            out.extend_from_slice(&data);
        }
        out
    }

    /// A JPEG carrying the FFF container in numbered APP1 segments.
    pub fn jpeg(&self) -> Vec<u8> {
        let fff = self.fff();
        let chunks: Vec<&[u8]> = fff.chunks(self.segment_len).collect();
        let last = (chunks.len() - 1) as u8;
        let mut segments: Vec<Vec<u8>> = chunks
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut payload = b"FLIR\0\x01".to_vec();
                payload.push(i as u8);
                payload.push(last);
                payload.extend_from_slice(c);
                let mut seg = vec![0xFF, 0xE1];
                seg.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
                seg.extend_from_slice(&payload);
                seg
            })
            .collect();
        if self.reverse_segments {
            segments.reverse();
        }
        let mut out = vec![0xFF, 0xD8];
        for s in segments {
            out.extend_from_slice(&s);
        }
        out.extend_from_slice(&[0xFF, 0xD9]);
        out
    }
}

fn put_u16(v: &mut [u8], at: usize, x: u16) {
    v[at..at + 2].copy_from_slice(&x.to_le_bytes());
}

/// A synthetic InfraTec IRB file with the layout planck reads.
#[derive(Clone)]
pub struct Irb {
    pub width: u16,
    pub height: u16,
    pub raw: Vec<u16>,
    /// Calibration points (raw value, kelvin); at most five.
    pub table: Vec<(f32, f32)>,
    pub wavelength_um: f32,
    pub emissivity: f32,
    pub distance_m: f32,
    pub reflected_k: f32,
    pub compressed: bool,
}

impl Irb {
    /// A `width × height` image whose raw values rise left to right across the table's range.
    pub fn ramp(width: u16, height: u16) -> Irb {
        let table = vec![(16000.0, 232.0), (21000.0, 262.0), (25000.0, 282.0), (32000.0, 313.0), (47000.0, 373.0)];
        let raw = (0..height).flat_map(|_| (0..width).map(move |x| 16000 + (31000 * u32::from(x) / u32::from(width.max(2) - 1)) as u16)).collect();
        Irb { width, height, raw, table, wavelength_um: 12.0, emissivity: 1.0, distance_m: 2.0, reflected_k: 293.15, compressed: false }
    }

    /// Black-body temperature, °C, the camera's table gives a raw value (interpolated in radiance at the
    /// table's wavelength): a second implementation of the calibration to check the library against.
    pub fn black_body_celsius(&self, raw: f64) -> f64 {
        let l = |k: f64| 1.0 / ((14_387.77 / (f64::from(self.wavelength_um) * k)).exp() - 1.0);
        let pts: Vec<(f64, f64)> = self.table.iter().map(|&(r, k)| (f64::from(r), l(f64::from(k)))).collect();
        let i = pts.windows(2).position(|w| raw <= w[1].0).unwrap_or(pts.len() - 2);
        let ((r0, l0), (r1, l1)) = (pts[i], pts[i + 1]);
        let lv = l0 + (l1 - l0) * (raw - r0) / (r1 - r0);
        14_387.77 / (f64::from(self.wavelength_um) * (1.0 / lv + 1.0).ln()) - 273.15
    }

    pub fn bytes(&self) -> Vec<u8> {
        const INDEX: usize = 64;
        let image_at = INDEX + 2 * 32;
        let mut v = vec![0u8; image_at];
        v[..5].copy_from_slice(b"\xffIRB\0");
        v[5..17].copy_from_slice(b"TEST CAMERA\0");
        v[0x15..0x19].copy_from_slice(&100u32.to_le_bytes());
        v[0x19..0x1d].copy_from_slice(&(INDEX as u32).to_le_bytes());
        v[0x1d..0x21].copy_from_slice(&2u32.to_le_bytes());
        // Entry 0: the image; entry 1: a stale entry like real files carry.
        let pixels = usize::from(self.width) * usize::from(self.height) * 2;
        let entry = |v: &mut Vec<u8>, at: usize, kind: i32, offset: usize, size: usize| {
            v[at..at + 4].copy_from_slice(&kind.to_le_bytes());
            v[at + 4..at + 8].copy_from_slice(&100i32.to_le_bytes());
            v[at + 8..at + 12].copy_from_slice(&1i32.to_le_bytes());
            v[at + 12..at + 16].copy_from_slice(&(offset as u32).to_le_bytes());
            v[at + 16..at + 20].copy_from_slice(&(size as u32).to_le_bytes());
        };
        entry(&mut v, INDEX, 1, image_at, 744 + pixels);
        entry(&mut v, INDEX + 32, 61_472_768, 0, 0);
        let mut h = vec![0u8; 744];
        let u = |h: &mut Vec<u8>, at: usize, x: u16| h[at..at + 2].copy_from_slice(&x.to_le_bytes());
        let f = |h: &mut Vec<u8>, at: usize, x: f32| h[at..at + 4].copy_from_slice(&x.to_le_bytes());
        u(&mut h, 0, 2);
        u(&mut h, 2, u16::from(self.compressed));
        u(&mut h, 4, self.width);
        u(&mut h, 6, self.height);
        f(&mut h, 24, self.emissivity);
        f(&mut h, 28, self.distance_m);
        f(&mut h, 32, self.reflected_k);
        f(&mut h, 40, 293.15);
        f(&mut h, 48, self.wavelength_um);
        f(&mut h, 52, 4.0);
        f(&mut h, 64, 0.15);
        for (i, &(raw, k)) in self.table.iter().enumerate() {
            f(&mut h, 68 + 8 * i, raw);
            f(&mut h, 72 + 8 * i, k);
        }
        h[252..263].copy_from_slice(b"TEST CAMERA");
        h[500..511].copy_from_slice(b"B1:-40..100");
        v.extend_from_slice(&h);
        for r in &self.raw {
            v.extend_from_slice(&r.to_le_bytes());
        }
        v
    }
}

/// A synthetic Testo BMT file with the layout planck reads.
#[derive(Clone)]
pub struct Bmt {
    pub width: i32,
    pub height: i32,
    pub raw: Vec<u16>,
    pub big_endian: bool,
    pub photo: Option<image::RgbImage>,
    /// Matrix depth code (2 = 16-bit unsigned).
    pub depth: i32,
    pub hot_spot: (i32, i32),
    pub broken_photo: bool,
    pub device_name: String,
    /// Number of palette colours (blue to red).
    pub colors: usize,
    /// Emissivity and reflected temperature (K) set later in PC software; the camera's (0.9, 293.15 K) are then
    /// kept as the originals.
    pub changed_later: Option<(f32, f32)>,
    /// The lens's horizontal field of view, degrees (`ActiveLens/FovHorizontal`), if written.
    pub fov: Option<u16>,
}

impl Bmt {
    /// Values rising left to right over `lo..hi`.
    pub fn ramp(width: i32, height: i32, lo: u16, hi: u16) -> Bmt {
        let raw =
            (0..height).flat_map(|_| (0..width).map(move |x| lo + ((u32::from(hi - lo) * x as u32) / (width.max(2) - 1) as u32) as u16)).collect();
        Bmt {
            width,
            height,
            raw,
            big_endian: false,
            photo: None,
            depth: 2,
            hot_spot: (width - 1, 0),
            broken_photo: false,
            device_name: "Test camera".to_owned(),
            colors: 3,
            changed_later: None,
            fov: None,
        }
    }

    /// The fields in schema order: path, type, bytes.
    fn fields(&self) -> Vec<(&'static str, &'static str, Vec<u8>)> {
        let be = self.big_endian;
        let u32b = |v: u32| if be { v.to_be_bytes().to_vec() } else { v.to_le_bytes().to_vec() };
        let i32b = |v: i32| if be { v.to_be_bytes().to_vec() } else { v.to_le_bytes().to_vec() };
        let f32b = |v: f32| if be { v.to_be_bytes().to_vec() } else { v.to_le_bytes().to_vec() };
        let text = |s: &str| [u32b(s.len() as u32), s.as_bytes().to_vec()].concat();
        let mut ir: Vec<u8> = [2, self.height, self.width, self.depth, 1, 2].iter().flat_map(|&v| i32b(v)).collect();
        for &r in &self.raw {
            ir.extend(if be { r.to_be_bytes() } else { r.to_le_bytes() });
        }
        let serial: Vec<u8> = if be { 4242u64.to_be_bytes().to_vec() } else { 4242u64.to_le_bytes().to_vec() };
        let n = self.colors.max(1);
        let colors: Vec<u8> = (0..n)
            .flat_map(|i| {
                let r = (i * 255 / n.max(2).saturating_sub(1).max(1)).min(255) as u8;
                [r, 0, 255 - r]
            })
            .collect();
        let mut v = vec![
            ("Unknown/Thing", "SomethingNew", vec![7u8; 5]),
            ("DeviceInfo/DeviceName", "string", text(&self.device_name)),
            ("Serial", "uint64", serial),
            ("ActiveMeasRange/Bottom", "Temperature&lt;MarkedFloat&gt;", f32b(243.15)),
            ("ActiveMeasRange/Top", "Temperature&lt;MarkedFloat&gt;", f32b(373.15)),
            ("Environment/EmissivityValue", "float", f32b(self.changed_later.map_or(0.9, |c| c.0))),
            ("Environment/ReflectedTemperature", "Temperature&lt;MarkedFloat&gt;", f32b(self.changed_later.map_or(293.15, |c| c.1))),
            ("Images/Ir", "cvmat", ir),
            ("MeasAreas/CenterArea/Rect", "cvrect", [i32b(1), i32b(1), i32b(2), i32b(2)].concat()),
            ("MeasAreas/CenterArea/Visible", "bool", vec![1]),
            ("MeasPoints/HotSpot/Position", "cvpoint", [i32b(self.hot_spot.0), i32b(self.hot_spot.1)].concat()),
            ("MeasPoints/HotSpot/Visible", "bool", vec![1]),
            ("MeasPoints/LaserSpot/Position", "cvpoint", [i32b(0), i32b(0)].concat()),
            ("MeasPoints/LaserSpot/Visible", "bool", vec![0]),
            ("Palette/ActivePalette", "string", text("Test colours")),
            ("Palette/Colors", "vecuint8", [u32b(colors.len() as u32), colors].concat()),
        ];
        // Like the camera, write the settings twice; PC software overwrites the plain ones and marks the file.
        v.push(("Environment/EmissivityValueOriginal", "float", f32b(0.9)));
        v.push(("Environment/ReflectedTemperatureOriginal", "Temperature&lt;MarkedFloat&gt;", f32b(293.15)));
        if let Some(fov) = self.fov {
            v.push(("ActiveLens/FovHorizontal", "uint16", if be { fov.to_be_bytes().to_vec() } else { fov.to_le_bytes().to_vec() }));
        }
        if self.changed_later.is_some() {
            v.push(("WAS_SAVED_BY_IRSOFT", "vecuint8", [u32b(1), vec![1]].concat()));
        }
        if let Some(p) = &self.photo {
            let mut jpeg = Vec::new();
            p.write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
            // A broken photo field claims more bytes than it holds.
            let claimed = if self.broken_photo { jpeg.len() as u32 + 100 } else { jpeg.len() as u32 };
            v.push(("Images/Vis", "vecuint8", [u32b(claimed), jpeg].concat()));
        }
        v
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbImage::from_pixel(8, 6, image::Rgb([40, 90, 200])).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).unwrap();
        let fields = self.fields();
        let mut schema = String::from("\n<group name=\"BmtMetaData\">\n");
        let mut data = Vec::new();
        for (path, kind, bytes) in &fields {
            let parts: Vec<&str> = path.split('/').collect();
            let (groups, name) = parts.split_at(parts.len() - 1);
            for g in groups {
                schema += &format!("<group name=\"{g}\">");
            }
            schema += &format!("<item name=\"{}\" type=\"{kind}\" size=\"{}\"/>", name[0], bytes.len());
            schema += &"</group>".repeat(groups.len());
            schema += "\n";
            data.extend_from_slice(bytes);
        }
        schema += "</group>\n";
        let order = if self.big_endian { "big" } else { "little" };
        out.extend_from_slice(
            format!("<ToFo version=\"1.0.1\"><xml size=\"{}\"/><data size=\"{}\" endianness=\"{order}\"/></ToFo>", schema.len(), data.len())
                .as_bytes(),
        );
        out.extend_from_slice(schema.as_bytes());
        out.push(b'\n');
        out.extend_from_slice(&data);
        out.extend_from_slice(&[0u8; 13]);
        out
    }
}

/// A 16-bit uncompressed BMP (5 bits per colour) of `pixels`, rows bottom to top, or top to bottom with
/// `top_down` (a negative height).
pub fn bmp16(width: u32, height: u32, top_down: bool, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let stride = (width * 2).div_ceil(4) * 4;
    let size = 54 + stride * height;
    let mut v = Vec::new();
    v.extend_from_slice(b"BM");
    v.extend_from_slice(&size.to_le_bytes());
    v.extend_from_slice(&[0; 4]);
    v.extend_from_slice(&54u32.to_le_bytes());
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&(width as i32).to_le_bytes());
    v.extend_from_slice(&(if top_down { -(height as i32) } else { height as i32 }).to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(&[0; 24]);
    for row in 0..height {
        let y = if top_down { row } else { height - 1 - row };
        for x in 0..width {
            let [r, g, b] = pixel(x, y).map(|c| u16::from(c >> 3));
            v.extend_from_slice(&(r << 10 | g << 5 | b).to_le_bytes());
        }
        v.resize(v.len() + (stride - width * 2) as usize, 0);
    }
    v
}

/// A synthetic older Testo BMT (testo 881-3 layout): a BMP preview, then tagged records.
#[derive(Clone)]
pub struct Bmt881 {
    pub width: u16,
    pub height: u16,
    /// °C, row by row from the top left; written as is (a denormal marks a pixel outside the range).
    pub celsius: Vec<f32>,
    pub camera: String,
    /// The photo (colours: [`Bmt881::photo_pixel`]): width, height, and whether its rows run top to bottom.
    pub photo: Option<(u32, u32, bool)>,
}

impl Bmt881 {
    /// Temperatures rising left to right from `lo` by `step` °C.
    pub fn ramp(width: u16, height: u16, lo: f32, step: f32) -> Bmt881 {
        let celsius = (0..height).flat_map(|_| (0..width).map(move |x| lo + step * f32::from(x))).collect();
        Bmt881 { width, height, celsius, camera: "testo 881-3".to_owned(), photo: None }
    }

    /// The photo's colour: red left of the middle, green right; blue in the top row.
    pub fn photo_pixel(w: u32, x: u32, y: u32) -> [u8; 3] {
        [if x < w / 2 { 255 } else { 0 }, if x < w / 2 { 0 } else { 255 }, if y == 0 { 255 } else { 0 }]
    }

    pub fn record(tag: u32, body: &[u8]) -> Vec<u8> {
        [tag.to_le_bytes().as_slice(), &(body.len() as u32).to_le_bytes(), body].concat()
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut out = bmp16(8, 6, false, |_, _| [0, 0, 255]);
        let mut name: Vec<u8> = 1234u32.to_le_bytes().to_vec();
        name.extend(self.camera.encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes));
        out.extend(Self::record(7, &name));
        out.extend(Self::record(6, &[0; 8]));
        if let Some((w, h, top_down)) = self.photo {
            out.extend(Self::record(2, &bmp16(w, h, top_down, |x, y| Self::photo_pixel(w, x, y))));
        }
        out.extend(Self::record(99, &[7; 5]));
        let mut params = vec![6u8];
        for v in [20.0f32, 10.0] {
            params.extend(v.to_le_bytes());
        }
        params.extend([132u32, 132].iter().flat_map(|v| v.to_le_bytes()));
        params.extend([-20.0f32, 100.0].iter().flat_map(|v| v.to_le_bytes()));
        params.push(0);
        params.extend([20.6f32, 28.3, 0.92].iter().flat_map(|v| v.to_le_bytes()));
        params.extend(self.width.to_le_bytes());
        params.extend(self.height.to_le_bytes());
        params.resize(58, 0);
        out.extend(Self::record(0, &params));
        out.extend(Self::record(1, &self.celsius.iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>()));
        out
    }
}

// ---- Panoramas: a scene round the camera, and frames of it at known rotations ----

/// A 3×3 matrix by rows.
pub type M = [[f64; 3]; 3];

pub fn mul(a: &M, b: &M) -> M {
    let mut m = [[0.0; 3]; 3];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    m
}

pub fn transpose(a: &M) -> M {
    let mut m = [[0.0; 3]; 3];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = a[j][i];
        }
    }
    m
}

pub fn apply(a: &M, v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| a[i][0] * v[0] + a[i][1] * v[1] + a[i][2] * v[2])
}

/// A rotation as the stitcher reports one: `Ry(yaw) · Rx(pitch) · Rz(roll)` in camera coordinates (x right, y down,
/// z forward), degrees: yaw to the right, pitch up.
pub fn ypr(yaw: f64, pitch: f64, roll: f64) -> M {
    let (a, b, r) = (yaw.to_radians(), pitch.to_radians(), roll.to_radians());
    let ry = [[a.cos(), 0.0, a.sin()], [0.0, 1.0, 0.0], [-a.sin(), 0.0, a.cos()]];
    let rx = [[1.0, 0.0, 0.0], [0.0, b.cos(), -b.sin()], [0.0, b.sin(), b.cos()]];
    let rz = [[r.cos(), -r.sin(), 0.0], [r.sin(), r.cos(), 0.0], [0.0, 0.0, 1.0]];
    mul(&mul(&ry, &rx), &rz)
}

/// A scene round the camera: °C for a direction's longitude and latitude (radians). Blobs of many shapes and
/// orientations, hot and cold, with sharp edges, over a smooth background: edges of every direction, as a real scene
/// has.
pub struct Scene {
    /// Centre longitude and latitude, half axes, orientation (radians), temperature.
    blobs: Vec<(f64, f64, f64, f64, f64, f32)>,
    pub offset: f32,
}

impl Scene {
    pub fn new(seed: u64) -> Scene {
        let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % 10_000) as f64 / 10_000.0
        };
        let blobs = (0..900)
            .map(|_| {
                let lon = next() * std::f64::consts::TAU;
                let lat = (next() - 0.5) * 0.8;
                let (a, b) = ((0.4 + next() * 2.5).to_radians(), (0.4 + next() * 2.0).to_radians());
                (lon, lat, a, b, next() * std::f64::consts::PI, 5.0 + 40.0 * next() as f32)
            })
            .collect();
        Scene { blobs, offset: 0.0 }
    }

    pub fn at(&self, lon: f64, lat: f64) -> f32 {
        let wrap = |a: f64| (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        for &(blon, blat, a, b, turn, t) in &self.blobs {
            let (dx, dy) = (wrap(lon - blon) * blat.cos(), lat - blat);
            let (u, v) = (dx * turn.cos() + dy * turn.sin(), -dx * turn.sin() + dy * turn.cos());
            if (u / a).powi(2) + (v / b).powi(2) < 1.0 {
                return t + self.offset;
            }
        }
        (15.0 + 4.0 * (3.0 * lon).sin() * (5.0 * lat).cos() + 8.0 * lat) as f32 + self.offset
    }

    /// A frame of `w` × `h` pixels and `fov` degrees across, turned by `r` (camera to world).
    pub fn frame(&self, w: usize, h: usize, fov: f64, r: &M) -> planck_thermogram::Thermogram {
        self.frame_through(w, h, fov, r, 0.0)
    }

    /// As [`Scene::frame`], through a lens whose corners lie `corner` (a share) farther from the centre than a pinhole
    /// camera's would: a point `r` from the centre (in units of the focal length) shows the direction a pinhole shows
    /// at `r / (1 + k · r²)`, `k` such that this is `corner` at the corners.
    pub fn frame_through(&self, w: usize, h: usize, fov: f64, r: &M, corner: f64) -> planck_thermogram::Thermogram {
        let f = w as f64 / 2.0 / (fov.to_radians() / 2.0).tan();
        let rc2 = ((w * w + h * h) as f64 / 4.0) / (f * f);
        let k = corner / rc2;
        let mut c = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let (u, v) = ((x as f64 + 0.5 - w as f64 / 2.0) / f, (y as f64 + 0.5 - h as f64 / 2.0) / f);
                let s = 1.0 / (1.0 + k * (u * u + v * v));
                let d = [u * s * f, v * s * f, f];
                let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                let world = apply(r, [d[0] / n, d[1] / n, d[2] / n]);
                c.push(self.at(world[0].atan2(world[2]), (-world[1]).atan2(world[0].hypot(world[2]))));
            }
        }
        let mut t = planck_thermogram::Thermogram::new(w, h, c, planck_thermogram::SourceFormat::Tiff).unwrap();
        t.metadata.field_of_view_deg = Some(fov as f32);
        t
    }
}
