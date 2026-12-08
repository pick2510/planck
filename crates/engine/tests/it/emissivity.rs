//! The emissivity image: one emissivity per pixel, imported from a TIFF, PNG or CSV file, making the picture under
//! the mask's regions and the measurements' local parameters; saved whole in the analysis.

use std::path::{Path, PathBuf};

use planck_engine::provenance::text;
use planck_thermogram::{SourceFormat, Thermogram, Unit, plain};
use serde_json::json;

use super::{fixture, opened, temp_dir};

const W: usize = 40;
const H: usize = 30;

/// A radiometric file made here: 40 × 30, warming from 20 °C to 60 °C across, without an atmosphere model.
fn file(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, fixture::Builder::gradient(W, H, 20.0, 60.0).jpeg()).unwrap();
    path
}

/// A CSV emissivity image: `at(x, y)` for each pixel, written with `;`.
fn csv(dir: &Path, name: &str, at: impl Fn(usize, usize) -> f32) -> PathBuf {
    let rows: Vec<String> = (0..H).map(|y| (0..W).map(|x| at(x, y).to_string()).collect::<Vec<_>>().join(";")).collect();
    let path = dir.join(name);
    std::fs::write(&path, rows.join("\n")).unwrap();
    path
}

/// The temperature a measurement with local emissivity `e` reads at pixel (`x`, `y`).
fn with_local(path: &Path, x: usize, y: usize, e: f32) -> f32 {
    let mut s = opened(path);
    s.run("measure.add", &json!({ "items": [{ "shape": [x, y], "parameters": { "emissivity": e } }] })).unwrap();
    s.readings()[0].0.unwrap().mean
}

#[test]
fn each_pixel_is_read_with_the_emissivity_the_image_gives_it() {
    let dir = temp_dir("emissivity-reads");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    let outside = s.temperature_at(2, 2).unwrap();
    // Down the right half, an emissivity falling across; the left half the image's (0).
    let eps = |x: usize, _| if x >= 20 { 0.95 - 0.02 * (x - 20) as f32 } else { 0.0 };
    let msg = s.run("mask.importEmissivity", &json!({ "path": csv(&dir, "eps.csv", eps) })).unwrap();
    assert!(msg.starts_with("Emissivity image eps.csv: 600 of 1200 pixels"), "{msg}");
    for x in [20, 27, 39] {
        let e = eps(x, 0);
        let got = s.temperature_at(x, 10).unwrap();
        let want = with_local(&path, x, 10, e);
        assert!((got - want).abs() < 1e-4, "pixel {x}: {got} vs {want} (ε {e})");
        assert_eq!(s.emissivity_image_at(x, 10), Some(e));
    }
    assert_eq!(s.temperature_at(2, 2), Some(outside), "a pixel without one: the image's");
    assert_eq!(s.emissivity_image_at(2, 2), None);
    // The scale follows the picture.
    assert!(s.picture_stats().unwrap().max > outside);
}

#[test]
fn the_mask_and_local_parameters_win_over_the_image() {
    let dir = temp_dir("emissivity-layers");
    let mut s = opened(&file(&dir, "wall.jpg"));
    s.run("mask.importEmissivity", &json!({ "path": csv(&dir, "eps.csv", |_, _| 0.6) })).unwrap();
    s.run("mask.add", &json!({ "items": [{ "shape": [10, 10, 5, 5], "name": "Glass", "parameters": { "emissivity": 0.9 } }] })).unwrap();
    s.run(
        "measure.add",
        &json!({ "items": [
            { "shape": [30, 20, 4, 4], "name": "Pipe", "parameters": { "emissivity": 0.3 } },
            { "shape": [0, 0, 40, 30], "name": "All" },
        ] }),
    )
    .unwrap();
    assert_eq!(s.mask_at(12, 12).as_deref(), Some("Glass"));
    assert_eq!(s.emissivity_image_at(12, 12), None, "the mask's region there");
    assert_eq!(s.local_parameters_at(31, 21).as_deref(), Some("Pipe"));
    assert_eq!(s.emissivity_image_at(31, 21), None, "the measurement's there");
    assert_eq!(s.emissivity_image_at(2, 2), Some(0.6));
    let p = s.provenance(1).unwrap();
    assert!(p.partly_emissivity_image);
    assert_eq!(
        text(&p, Unit::Celsius),
        "Read with the file's parameters, except where the local parameters of Pipe cover it, and where the mask's \
         region Glass covers it, and where the emissivity image gives a pixel's emissivity"
    );
    // A measurement with its own parameters reads none of it.
    assert!(!s.provenance(0).unwrap().partly_emissivity_image);
}

#[test]
fn tiff_and_png_images_are_read_as_fractions() {
    let dir = temp_dir("emissivity-formats");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    // A float TIFF: the emissivity itself.
    let values: Vec<f32> = (0..W * H).map(|i| if i % W < 10 { 0.5 } else { f32::NAN }).collect();
    let t = Thermogram::new(W, H, values, SourceFormat::Tiff).unwrap();
    std::fs::write(dir.join("eps.tif"), plain::tiff_bytes(&t).unwrap()).unwrap();
    let msg = s.run("mask.importEmissivity", &json!({ "path": dir.join("eps.tif") })).unwrap();
    assert!(msg.contains("300 of 1200 pixels, 0.500"), "{msg}");
    assert_eq!(s.emissivity_image_at(3, 3), Some(0.5));
    // An 8-bit PNG: 255 is 1, 0 the image's.
    let png = image::GrayImage::from_fn(W as u32, H as u32, |x, _| image::Luma([if x < 5 { 204 } else { 0 }]));
    png.save(dir.join("eps.png")).unwrap();
    s.run("mask.importEmissivity", &json!({ "path": dir.join("eps.png") })).unwrap();
    assert_eq!(s.emissivity_image_at(3, 3), Some(0.8), "in place of the one before");
    assert_eq!(s.emissivity_image_at(7, 3), None);
}

#[test]
fn an_image_that_does_not_fit_is_refused() {
    let dir = temp_dir("emissivity-refused");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    let import = |s: &mut planck_engine::Session, p: PathBuf| s.run("mask.importEmissivity", &json!({ "path": p }));
    // Another size.
    let small = dir.join("small.csv");
    std::fs::write(&small, "0.5;0.5\n0.5;0.5").unwrap();
    assert!(import(&mut s, small).unwrap_err().contains("2×2 pixels; the image is 40×30"));
    // A value out of range, with where.
    let bad = csv(&dir, "bad.csv", |x, y| if (x, y) == (7, 3) || (x, y) == (9, 4) { 1.5 } else { 0.9 });
    let e = import(&mut s, bad).unwrap_err();
    assert!(e.contains("2 pixels with an emissivity outside 0.01–1 (the first at x 7, y 3: 1.5)"), "{e}");
    // Nothing given.
    assert!(import(&mut s, csv(&dir, "none.csv", |_, _| 0.0)).unwrap_err().contains("gives no pixel an emissivity"));
    assert!(s.doc().unwrap().emissivity.is_none());
    assert!(s.run("mask.removeEmissivity", &json!(null)).unwrap_err().contains("no emissivity image"));
    // A file of temperatures has no emissivity to change.
    let plain_path = dir.join("plain.tif");
    let t = Thermogram::new(W, H, vec![25.0; W * H], SourceFormat::Tiff).unwrap();
    std::fs::write(&plain_path, plain::tiff_bytes(&t).unwrap()).unwrap();
    let mut p = opened(&plain_path);
    assert!(import(&mut p, csv(&dir, "ok.csv", |_, _| 0.9)).unwrap_err().contains("temperatures"));
}

#[test]
fn removing_the_image_reads_the_image_s_emissivity_again() {
    let dir = temp_dir("emissivity-removed");
    let mut s = opened(&file(&dir, "wall.jpg"));
    let before = s.temperature_at(5, 5).unwrap();
    s.run("mask.importEmissivity", &json!({ "path": csv(&dir, "eps.csv", |_, _| 0.5) })).unwrap();
    assert_ne!(s.temperature_at(5, 5), Some(before));
    assert_eq!(s.run("mask.removeEmissivity", &json!(null)).unwrap(), "Removed the emissivity image eps.csv");
    assert_eq!(s.temperature_at(5, 5), Some(before));
}

#[test]
fn the_image_is_saved_whole_and_applied_with_the_analysis() {
    let dir = temp_dir("emissivity-saved");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    let eps = |x: usize, y: usize| if (x + y).is_multiple_of(3) { 0.0 } else { 0.3 + 0.01 * x as f32 + 0.001 * y as f32 };
    s.run("mask.importEmissivity", &json!({ "path": csv(&dir, "eps.csv", eps) })).unwrap();
    assert!(s.unsaved(), "an emissivity image is a change to save");
    let shown: Vec<Option<f32>> = (0..W).map(|x| s.temperature_at(x, 7)).collect();
    s.run("analysis.save", &json!(null)).unwrap();
    assert!(!s.unsaved());
    let sidecar = dir.join("wall.jpg.planck.json");
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    assert_eq!((saved["emissivityImage"]["name"].as_str(), saved["emissivityImage"]["width"].as_u64()), (Some("eps.csv"), Some(40)));
    // Without the file it came from.
    std::fs::remove_file(dir.join("eps.csv")).unwrap();
    let s = opened(&path);
    let e = s.doc().unwrap().emissivity.clone().expect("applied");
    for (i, v) in e.image.values.iter().enumerate() {
        let want = eps(i % W, i / W);
        assert!(if want == 0.0 { v.is_nan() } else { *v == want }, "pixel {i}: {v} vs {want}");
    }
    assert_eq!((0..W).map(|x| s.temperature_at(x, 7)).collect::<Vec<_>>(), shown, "the same numbers");
    assert!(!s.unsaved());
    // Values that aren't the image's: the analysis is refused whole.
    let mut v = saved.clone();
    v["emissivityImage"]["values"] = json!("not base64!");
    std::fs::write(&sidecar, serde_json::to_vec(&v).unwrap()).unwrap();
    assert!(opened(&path).doc().unwrap().emissivity.is_none(), "refused, not applied in part");
    let mut v = saved;
    v["emissivityImage"]["height"] = json!(20);
    std::fs::write(&sidecar, serde_json::to_vec(&v).unwrap()).unwrap();
    assert!(opened(&path).doc().unwrap().emissivity.is_none(), "another size");
}

#[test]
fn pixels_left_without_a_temperature_are_said() {
    let dir = temp_dir("emissivity-lost");
    let mut s = opened(&file(&dir, "wall.jpg"));
    // A hot surrounding reflected by an object that emits little: its own radiation can't be told from the reflection.
    s.run("params.set", &json!({ "reflected": 300 })).unwrap();
    let msg = s.run("mask.importEmissivity", &json!({ "path": csv(&dir, "low.csv", |_, _| 0.01) })).unwrap();
    assert!(msg.contains("of them have no temperature with their emissivity"), "{msg}");
    assert_eq!(s.temperature_at(5, 5), None);
    // Ones that keep theirs: nothing to say.
    let msg = s.run("mask.importEmissivity", &json!({ "path": csv(&dir, "high.csv", |_, _| 0.95) })).unwrap();
    assert!(!msg.contains("no temperature"), "{msg}");
}

#[test]
fn each_pixel_reads_as_its_emissivity_would_with_a_window_and_air() {
    let dir = temp_dir("emissivity-window");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run("params.set", &json!({ "window": 0.7, "reflected": 35 })).unwrap();
    let eps = |x: usize, y: usize| 0.3 + 0.7 * (x * H + y) as f32 / (W * H) as f32;
    s.run("mask.importEmissivity", &json!({ "path": csv(&dir, "eps.csv", eps) })).unwrap();
    for (x, y) in [(0, 0), (13, 7), (39, 29)] {
        let mut m = opened(&path);
        m.run("params.set", &json!({ "window": 0.7, "reflected": 35 })).unwrap();
        m.run("measure.add", &json!({ "items": [{ "shape": [x, y], "parameters": { "emissivity": eps(x, y) } }] })).unwrap();
        let want = m.readings()[0].0.unwrap().mean;
        let got = s.temperature_at(x, y).unwrap();
        assert!((got - want).abs() < 1e-4, "pixel ({x}, {y}): {got} vs {want}");
    }
}
