//! Builds synthetic radiometric files (FFF containers and JPEGs carrying them) with the layout planck reads.

use planck_thermogram::Radiometry;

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
            planck_r1: 16716.381,
            planck_r2: 0.018422224,
            planck_b: 1430.9,
            planck_f: 1.0,
            planck_o: -1351.0,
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
        f(&mut v, 0x20, r.emissivity);
        f(&mut v, 0x24, r.distance_m);
        f(&mut v, 0x28, r.reflected_c + 273.15);
        f(&mut v, 0x2c, r.atmosphere_c + 273.15);
        f(&mut v, 0x30, r.window_c + 273.15);
        f(&mut v, 0x34, r.window_transmission);
        f(&mut v, 0x3c, r.humidity);
        f(&mut v, 0x58, r.planck_r1);
        f(&mut v, 0x5c, r.planck_b);
        f(&mut v, 0x60, r.planck_f);
        f(&mut v, 0x70, r.atm_alpha1);
        f(&mut v, 0x74, r.atm_alpha2);
        f(&mut v, 0x78, r.atm_beta1);
        f(&mut v, 0x7c, r.atm_beta2);
        f(&mut v, 0x80, r.atm_x);
        f(&mut v, 0x90, 120.0 + 273.15);
        f(&mut v, 0x94, -20.0 + 273.15);
        v[0xd4..0xd4 + 10].copy_from_slice(b"Test Cam 1");
        v[0x308..0x30c].copy_from_slice(&(r.planck_o as i32).to_le_bytes());
        f(&mut v, 0x30c, r.planck_r2);
        v[0x384..0x388].copy_from_slice(&1_700_000_000u32.to_le_bytes());
        v[0x38c..0x38e].copy_from_slice(&(-60i16).to_le_bytes());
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
