//! The emissivity mask: regions read with their own parameters, under the measurements' local ones, making the
//! picture without readings of their own; made by command or from a measurement, saved in the analysis.

use std::path::{Path, PathBuf};

use planck_engine::provenance::text;
use planck_thermogram::Unit;
use serde_json::json;

use super::{fixture, opened, temp_dir, tiff};

/// A radiometric file made here: 40 × 30, warming from 20 °C to 60 °C across, without an atmosphere model.
fn file(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, fixture::Builder::gradient(40, 30, 20.0, 60.0).jpeg()).unwrap();
    path
}

#[test]
fn a_mask_region_reads_its_pixels_with_its_emissivity() {
    let dir = temp_dir("mask-reads");
    let mut s = opened(&file(&dir, "wall.jpg"));
    let before = s.temperature_at(30, 10).unwrap();
    let outside = s.temperature_at(2, 2).unwrap();
    s.run("mask.add", &json!({ "items": [{ "shape": [25, 5, 10, 10], "name": "Glass", "parameters": { "emissivity": 0.5 } }] })).unwrap();
    // As a measurement with those local parameters reads it.
    s.run("measure.add", &json!({ "items": [{ "shape": [30, 10], "name": "Own", "parameters": { "emissivity": 0.5 } }] })).unwrap();
    let own = s.readings()[0].0.unwrap().mean;
    let masked = s.temperature_at(30, 10).unwrap();
    assert!((masked - own).abs() < 1e-4, "{masked} vs {own}");
    assert!(masked > before + 1.0, "a lower emissivity reads warmer: {masked} vs {before}");
    assert_eq!(s.temperature_at(2, 2), Some(outside), "outside it, the image's");
    assert_eq!(s.mask_at(30, 10), None, "the measurement's own local parameters there");
    assert_eq!(s.mask_at(32, 12).as_deref(), Some("Glass"));
    assert_eq!(s.mask_at(2, 2), None);
    // No readings of its own: the measurements are only Own.
    assert_eq!(s.readings().len(), 1);
}

#[test]
fn a_plain_measurement_over_the_mask_reads_it_and_says_so() {
    let dir = temp_dir("mask-plain");
    let mut s = opened(&file(&dir, "wall.jpg"));
    s.run("measure.add", &json!({ "items": [{ "shape": [28, 8, 4, 4], "name": "Spot" }] })).unwrap();
    let before = s.readings()[0].0.unwrap().mean;
    s.run("mask.add", &json!({ "items": [{ "shape": [25, 5, 10, 10], "name": "Glass", "parameters": { "emissivity": 0.5 } }] })).unwrap();
    let after = s.readings()[0].0.unwrap().mean;
    assert!(after > before + 1.0, "the readings follow the mask: {after} vs {before}");
    let p = s.provenance(0).unwrap();
    assert_eq!(p.partly_masked, ["Glass"]);
    assert_eq!(text(&p, Unit::Celsius), "Read with the file's parameters, except where the mask's region Glass covers it");
    // Changed: the readings again.
    s.run("mask.set", &json!({ "name": "glass", "emissivity": 0.9 })).unwrap();
    let changed = s.readings()[0].0.unwrap().mean;
    assert!(changed < after, "{changed} vs {after}");
    s.run("mask.remove", &json!({ "name": "Glass" })).unwrap();
    assert!((s.readings()[0].0.unwrap().mean - before).abs() < 1e-5);
    assert!(s.provenance(0).unwrap().partly_masked.is_empty());
}

#[test]
fn a_measurements_local_parameters_win_over_the_mask() {
    let dir = temp_dir("mask-precedence");
    let mut s = opened(&file(&dir, "wall.jpg"));
    s.run(
        "measure.add",
        &json!({ "items": [
            { "shape": [28, 8, 4, 4], "name": "Pipe", "parameters": { "emissivity": 0.8 } },
            { "shape": [20, 0, 20, 30], "name": "Plain" },
        ] }),
    )
    .unwrap();
    let pipe = s.readings()[0].0.unwrap().mean;
    // Added after the measurement, it still lies under it.
    s.run("mask.add", &json!({ "items": [{ "shape": [25, 5, 10, 10], "parameters": { "emissivity": 0.5 } }] })).unwrap();
    assert_eq!(s.readings()[0].0.unwrap().mean, pipe, "its own throughout");
    assert_eq!(s.local_parameters_at(29, 9).as_deref(), Some("Pipe"));
    assert_eq!(s.mask_at(29, 9), None, "the measurement's there");
    assert_eq!(s.mask_at(26, 6).as_deref(), Some("M1"));
    let p = s.provenance(1).unwrap();
    assert_eq!((p.partly_local.as_slice(), p.partly_masked.as_slice()), (&["Pipe".to_owned()][..], &["M1".to_owned()][..]));
    assert_eq!(
        text(&p, Unit::Celsius),
        "Read with the file's parameters, except where the local parameters of Pipe cover it, and where the mask's region M1 covers it"
    );
}

#[test]
fn a_measurement_becomes_a_mask_region() {
    let dir = temp_dir("mask-from-measurement");
    let mut s = opened(&file(&dir, "wall.jpg"));
    s.run(
        "measure.add",
        &json!({ "items": [{ "shape": [25, 5, 10, 10], "name": "Glass" }, { "shape": [2, 2], "name": "Sp" }, { "shape": [1, 1, 5, 5], "name": "Kept" }] }),
    )
    .unwrap();
    s.run("measure.addThreshold", &json!({ "above": 50, "only": ["Glass"] })).unwrap();
    let msg = s.run("mask.fromMeasurement", &json!({ "name": "Glass", "emissivity": 0.6 })).unwrap();
    assert!(msg.contains("Removed Glass and the alarm that checked only it"), "{msg}");
    let doc = s.doc().unwrap();
    assert_eq!(doc.measurements.len(), 2, "it went");
    assert_eq!(doc.mask.len(), 1);
    assert_eq!((doc.mask[0].label.as_str(), doc.mask[0].parameters.unwrap().emissivity), ("Glass", Some(0.6)));
    // Kept, and without parameters: the image's emissivity, to be changed.
    s.run("mask.fromMeasurement", &json!({ "name": "Kept", "keep": true })).unwrap();
    let doc = s.doc().unwrap();
    assert_eq!(doc.measurements.len(), 2, "kept");
    assert_eq!(doc.mask[1].parameters.unwrap().emissivity, Some(doc.t.metadata.radiometry.unwrap().emissivity));
    // A spot isn't a region.
    let e = s.run("mask.fromMeasurement", &json!({ "name": "Sp" })).unwrap_err();
    assert!(e.contains("box, an ellipse or a polygon"), "{e}");
}

#[test]
fn what_a_mask_region_needs() {
    let dir = temp_dir("mask-refused");
    let mut s = opened(&file(&dir, "wall.jpg"));
    let add = |s: &mut planck_engine::Session, item: serde_json::Value| s.run("mask.add", &json!({ "items": [item] }));
    assert!(add(&mut s, json!({ "shape": [1, 1, 4, 4] })).unwrap_err().contains("needs its parameters"));
    let e = add(&mut s, json!({ "shape": [1, 1, 4, 4], "parameters": { "distance": 5 } })).unwrap_err();
    assert!(e.contains("distance"), "{e}");
    assert!(add(&mut s, json!({ "shape": [1, 1, 4, 4], "parameters": { "emissivity": 1.5 } })).is_err());
    assert!(add(&mut s, json!({ "shape": [1, 1], "parameters": { "emissivity": 0.5 } })).unwrap_err().contains("box, an ellipse or a polygon"));
    assert!(add(&mut s, json!({ "shape": [35, 1, 10, 4], "parameters": { "emissivity": 0.5 } })).unwrap_err().contains("not inside"));
    add(&mut s, json!({ "shape": [1, 1, 4, 4], "name": "A", "parameters": { "emissivity": 0.5 } })).unwrap();
    assert!(add(&mut s, json!({ "shape": [1, 1, 4, 4], "name": "a", "parameters": { "emissivity": 0.5 } })).unwrap_err().contains("already"));
    // Not on finished temperatures.
    let plain = dir.join("plain.tiff");
    tiff(&plain, 8, 6, 20.0);
    let mut s = opened(&plain);
    assert!(add(&mut s, json!({ "shape": [1, 1, 4, 4], "parameters": { "emissivity": 0.5 } })).unwrap_err().contains("temperatures"));
}

#[test]
fn the_mask_is_saved_and_applied_with_the_analysis() {
    let dir = temp_dir("mask-saved");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run(
        "mask.add",
        &json!({ "items": [
            { "shape": { "ellipse": [20, 5, 30, 15] }, "name": "Glass", "parameters": { "emissivity": 0.5, "reflected": 30 } },
            { "shape": { "polygon": [[2, 2], [12, 2], [7, 12]] }, "parameters": { "emissivity": 0.7 } },
        ] }),
    )
    .unwrap();
    let masked = s.temperature_at(25, 10).unwrap();
    assert!(s.unsaved(), "a mask is a change to save");
    s.run("analysis.save", &json!(null)).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("wall.jpg.planck.json")).unwrap()).unwrap();
    assert_eq!(
        saved["mask"][0],
        json!({ "name": "Glass", "shape": { "ellipse": [20.0, 5.0, 30.0, 15.0] }, "parameters": { "emissivity": 0.5, "reflected": 30.0 } })
    );
    let s = opened(&path);
    assert_eq!(s.doc().unwrap().mask.len(), 2);
    assert_eq!(s.temperature_at(25, 10), Some(masked));
    assert_eq!(s.mask_at(7, 5).as_deref(), Some("M1"), "the first unnamed one");
}

#[test]
fn a_saved_mask_that_does_not_fit_is_refused() {
    let dir = temp_dir("mask-refused-sidecar");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run("mask.add", &json!({ "items": [{ "shape": [1, 1, 4, 4], "parameters": { "emissivity": 0.5 } }] })).unwrap();
    s.run("analysis.save", &json!(null)).unwrap();
    let sidecar = dir.join("wall.jpg.planck.json");
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    v["mask"][0]["parameters"] = json!({ "emissivity": 2.0 });
    std::fs::write(&sidecar, serde_json::to_vec(&v).unwrap()).unwrap();
    let s = opened(&path);
    assert!(s.doc().unwrap().mask.is_empty(), "refused, not applied in part");
    v["mask"][0]["parameters"] = json!({ "emissivity": 0.5 });
    v["mask"][0]["colour"] = json!("red");
    std::fs::write(&sidecar, serde_json::to_vec(&v).unwrap()).unwrap();
    assert!(opened(&path).doc().unwrap().mask.is_empty(), "an unknown key");
}

#[test]
fn a_distance_that_changes_nothing_is_left_behind() {
    let dir = temp_dir("mask-from-distance");
    let mut s = opened(&file(&dir, "wall.jpg"));
    s.run("measure.add", &json!({ "items": [{ "shape": [2, 2, 5, 5], "name": "Far", "parameters": { "distance": 5 } }] })).unwrap();
    s.run("mask.fromMeasurement", &json!({ "name": "Far" })).unwrap();
    let p = s.doc().unwrap().mask[0].parameters.unwrap();
    assert_eq!((p.distance_m, p.emissivity.is_some()), (None, true));
}
