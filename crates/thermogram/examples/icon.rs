//! Draws planck's app icon (original work, code-drawn): a warm spot seen through the hot-metal palette in a
//! rounded square, with a measurement crosshair. `cargo run -p planck-thermogram --example icon -- OUT_DIR`
//! writes `planck.png` (512 px) and `planck-256.png`.

use planck_thermogram::Palette;

fn icon(size: u32) -> image::RgbaImage {
    let s = size as f32;
    let radius = s * 0.2;
    let inside = |x: f32, y: f32| {
        // Rounded square with a small margin.
        let m = s * 0.04;
        let (cx, cy) = (x.clamp(m + radius, s - m - radius), y.clamp(m + radius, s - m - radius));
        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
        (radius - d + 0.5).clamp(0.0, 1.0) * if x >= m && y >= m && x <= s - m && y <= s - m { 1.0 } else { 0.0 }
    };
    let lut = Palette::HotMetal.lut();
    image::RgbaImage::from_fn(size, size, |px, py| {
        let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
        let a = inside(x, y);
        // Two warm blobs over a cool background.
        let blob = |cx: f32, cy: f32, r: f32| (-(((x - cx) / r).powi(2) + ((y - cy) / r).powi(2))).exp();
        let heat = (0.12 + 0.85 * blob(s * 0.56, s * 0.44, s * 0.26) + 0.35 * blob(s * 0.3, s * 0.74, s * 0.16)).clamp(0.0, 1.0);
        let [mut r, mut g, mut b] = lut[(heat * 255.0) as usize];
        // Crosshair on the hottest spot.
        let (cx, cy) = (s * 0.56, s * 0.44);
        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
        let w = s * 0.018;
        let ring = (d - s * 0.075).abs() < w;
        let arm = ((x - cx).abs() < w && (y - cy).abs() > s * 0.11 && (y - cy).abs() < s * 0.2)
            || ((y - cy).abs() < w && (x - cx).abs() > s * 0.11 && (x - cx).abs() < s * 0.2);
        if ring || arm {
            (r, g, b) = (255, 255, 255);
        }
        image::Rgba([r, g, b, (a * 255.0) as u8])
    })
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "assets/icon".to_owned()));
    for (size, name) in [(512, "planck.png"), (256, "planck-256.png")] {
        if let Err(e) = icon(size).save(dir.join(name)) {
            eprintln!("error: {name}: {e}");
            std::process::exit(1);
        }
    }
}
