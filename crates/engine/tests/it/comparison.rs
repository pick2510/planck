//! A second thermogram compared with the one shown (`compare.open`, `compare.close`).

use super::*;

#[test]
fn a_file_compared_shares_the_range_and_keeps_its_own_measurements() {
    let dir = temp_dir("compare");
    // 10..29 °C, and 40..59 °C.
    tiff(&dir.join("a.tif"), 20, 10, 10.0);
    tiff(&dir.join("b.tif"), 20, 10, 40.0);
    // b's own measurement, in its sidecar.
    let mut b = opened(&dir.join("b.tif"));
    b.run("measure.add", &json!({ "items": [{ "shape": "2,2,5,5", "name": "Hot" }] })).unwrap();
    b.run("analysis.save", &Value::Null).unwrap();
    let mut s = opened(&dir.join("a.tif"));
    assert_eq!(s.view().range, (10.0, 29.0));
    // Commands about it refuse until there is one.
    assert!(s.run("compare.close", &Value::Null).unwrap_err().contains("No file is compared"));
    // By its place in the folder (a.tif, b.tif).
    let msg = s.run("compare.open", &json!({ "index": 1 })).unwrap();
    assert!(msg.contains("b.tif"), "{msg}");
    // The range covers both; the file shown and its measurements are as they were.
    assert_eq!(s.view().range, (10.0, 59.0));
    assert!(s.view().auto_range);
    assert!(s.doc().unwrap().measurements.is_empty());
    let side = s.compared().unwrap();
    assert_eq!(side.doc().unwrap().path.file_name().unwrap(), "b.tif");
    assert_eq!(labels(side), ["Hot"], "its own sidecar's measurements");
    // Its reading is its own temperatures (columns 2..7 of 40 + x).
    let r = side.readings()[0].0.unwrap();
    assert!((r.min - 42.0).abs() < 1e-3 && (r.max - 46.0).abs() < 1e-3, "{r:?}");
    // Its picture uses the shared colours: the same temperature, the same colour, on either side.
    s.run("view.palette", &json!({ "palette": "white hot" })).unwrap();
    // In the Thermal view on the tab, whatever the thermal image's tab shows.
    assert!(s.update_compared_pictures().unwrap());
    let (left, right) = s.compared_pictures().map(|(l, r)| (l.rgba.clone(), r.rgba.clone())).unwrap();
    // Left's hottest column (29 °C) is darker than right's coldest (40 °C); right's hottest is the top colour.
    let px = |v: &[u8], x: usize| v[4 * x];
    assert!(px(&left, 19) < px(&right, 0));
    assert_eq!(px(&right, 19), 255);
    assert_eq!(px(&left, 0), 0);
    // Nothing changed: composed once.
    assert!(!s.update_compared_pictures().unwrap());
    // A range set by hand is both sides'.
    s.run("range.set", &json!({ "low": 0.0, "high": 100.0 })).unwrap();
    assert!(s.update_compared_pictures().unwrap());
    // Uncertainties given reach the file compared too.
    s.run("range.fit", &Value::Null).unwrap();
    assert_eq!(s.view().range, (10.0, 59.0));
    // Another file shown: the comparison stays, and the range covers it and the file compared.
    tiff(&dir.join("c.tif"), 20, 10, -5.0);
    s.run("file.open", &json!({ "path": dir.join("c.tif") })).unwrap();
    assert!(s.compared().is_some());
    assert_eq!(s.view().range, (-5.0, 59.0));
    // Closed: the range is the file shown's alone again.
    let generation = s.compared_generation();
    assert!(s.run("compare.close", &Value::Null).unwrap().contains("b.tif"));
    assert!(s.compared().is_none());
    assert_ne!(s.compared_generation(), generation);
    assert_eq!(s.view().range, (-5.0, 14.0));
}

#[test]
fn a_comparison_refuses_the_file_shown_and_what_does_not_open() {
    let dir = temp_dir("compare-refused");
    tiff(&dir.join("a.tif"), 8, 8, 10.0);
    std::fs::write(dir.join("not.tif"), b"not a TIFF").unwrap();
    let mut s = Session::default();
    // No file shown: nothing to compare with.
    assert!(s.run("compare.open", &json!({ "path": dir.join("a.tif") })).unwrap_err().contains("Open a thermogram"));
    s.open(&dir.join("a.tif"), true).unwrap();
    let e = s.run("compare.open", &json!({ "path": dir.join("a.tif") })).unwrap_err();
    assert!(e.contains("is the file shown"), "{e}");
    let e = s.run("compare.open", &json!({ "path": dir.join("not.tif") })).unwrap_err();
    assert!(e.contains("not.tif"), "{e}");
    let e = s.run("compare.open", &json!({ "index": 5 })).unwrap_err();
    assert!(e.contains("folder holds"), "{e}");
    for p in [json!({}), json!({ "index": 0, "path": "x.tif" }), json!({ "index": -1 }), json!({ "index": 0.5 })] {
        assert!(s.run("compare.open", &p).is_err(), "{p}");
    }
    assert!(s.compared().is_none());
    // Closing the file shown closes the comparison too.
    tiff(&dir.join("b.tif"), 8, 8, 30.0);
    s.run("compare.open", &json!({ "path": dir.join("b.tif") })).unwrap();
    s.run("file.close", &Value::Null).unwrap();
    assert!(s.compared().is_none());
}

#[test]
fn a_file_given_as_bytes_is_compared_as_a_file_on_disk_is() {
    let dir = temp_dir("compare-bytes");
    tiff(&dir.join("a.tif"), 12, 6, 0.0);
    tiff(&dir.join("b.tif"), 12, 6, 20.0);
    let mut disk = opened(&dir.join("a.tif"));
    disk.run("compare.open", &json!({ "path": dir.join("b.tif") })).unwrap();
    let mut given = Session::default();
    given.open_files(vec![("a.tif".to_owned(), tiff_bytes(12, 6, 0.0))]).unwrap();
    given.compare_with_bytes("b.tif", tiff_bytes(12, 6, 20.0)).unwrap();
    assert_eq!(given.view().range, disk.view().range);
    for s in [&mut disk, &mut given] {
        s.update_compared_pictures().unwrap();
    }
    let rgba = |s: &Session| s.compared_pictures().unwrap().1.rgba.clone();
    assert_eq!(rgba(&given), rgba(&disk));
    assert!(given.compare_with_bytes("x.txt", b"hello".to_vec()).is_err());
    // The file shown given again (no metadata tells bytes apart): refused, by name or by place.
    let e = given.compare_with_bytes("a.tif", tiff_bytes(12, 6, 0.0)).unwrap_err();
    assert!(e.contains("is the file shown"), "{e}");
    let e = given.run("compare.open", &json!({ "index": 0 })).unwrap_err();
    assert!(e.contains("is the file shown"), "{e}");
}

#[test]
fn uncertainties_given_reach_the_file_compared() {
    let dir = temp_dir("compare-uncertainty");
    std::fs::copy(flir(), dir.join("a.jpg")).unwrap();
    std::fs::copy(flir(), dir.join("b.jpg")).unwrap();
    let mut s = opened(&dir.join("a.jpg"));
    s.run("compare.open", &json!({ "path": dir.join("b.jpg") })).unwrap();
    let u = Uncertainties { emissivity: 0.02, ..Uncertainties::default() };
    s.set_uncertainties(u).unwrap();
    assert_eq!(*s.compared().unwrap().uncertainties(), u);
    // The same image under another name: each pixel's uncertainty alike on both sides.
    let (a, b) = (s.uncertainty_at(10, 10), s.compared().unwrap().uncertainty_at(10, 10));
    assert!(b.is_some(), "the premise: an uncertainty there");
    assert_eq!(a, b);
}

#[test]
fn the_tab_shows_both_thermal_images_whatever_the_file_shown_shows() {
    let dir = temp_dir("compare-visible");
    std::fs::copy(flir(), dir.join("a.jpg")).unwrap();
    std::fs::copy(flir(), dir.join("b.jpg")).unwrap();
    let mut s = opened(&dir.join("a.jpg"));
    s.run("compare.open", &json!({ "path": dir.join("b.jpg") })).unwrap();
    for mode in ["visible", "overlay", "thermal"] {
        s.run("view.mode", &json!({ "mode": mode })).unwrap();
        s.update_compared_pictures().unwrap();
        let (l, r) = s.compared_pictures().unwrap();
        // Both thermal images, mapped alike: the same file twice gives the same picture.
        let map = l.thermal.unwrap();
        assert_eq!(map.origin, (0.0, 0.0), "{mode}");
        assert_eq!((l.width, l.height, &l.rgba), (r.width, r.height, &r.rgba), "{mode}");
    }
    // The palette's colours are the file shown's, the camera's too (one table for both).
    s.run("view.palette", &json!({ "palette": "camera" })).unwrap();
    s.update_compared_pictures().unwrap();
    let (l, r) = s.compared_pictures().unwrap();
    assert_eq!(l.rgba, r.rgba);
}

#[test]
fn a_file_given_compared_by_its_place_takes_its_sidecar_and_says_what_became_of_it() {
    let dir = temp_dir("compare-sidecar");
    tiff(&dir.join("b.tif"), 12, 6, 20.0);
    let mut b = opened(&dir.join("b.tif"));
    b.run("measure.add", &json!({ "items": [{ "shape": "1,1", "name": "Mine" }] })).unwrap();
    b.run("analysis.save", &Value::Null).unwrap();
    let sidecar = std::fs::read(dir.join("b.tif.planck.json")).unwrap();
    // Given together, as a browser gives them: its sidecar by its name.
    let mut s = Session::default();
    s.open_files(vec![
        ("a.tif".to_owned(), tiff_bytes(12, 6, 0.0)),
        ("b.tif".to_owned(), tiff_bytes(12, 6, 20.0)),
        ("b.tif.planck.json".to_owned(), sidecar),
    ])
    .unwrap();
    s.run("compare.open", &json!({ "index": 1 })).unwrap();
    assert_eq!(labels(s.compared().unwrap()), ["Mine"]);
    // A sidecar that doesn't apply (another image's): compared without it, and said.
    std::fs::write(dir.join("c.tif.planck.json"), std::fs::read(dir.join("b.tif.planck.json")).unwrap()).unwrap();
    tiff(&dir.join("c.tif"), 7, 7, 30.0);
    tiff(&dir.join("a.tif"), 12, 6, 0.0);
    let mut s = opened(&dir.join("a.tif"));
    let msg = s.run("compare.open", &json!({ "path": dir.join("c.tif") })).unwrap();
    assert!(msg.starts_with("Comparing with c.tif") && msg.len() > "Comparing with c.tif".len(), "{msg}");
    assert!(labels(s.compared().unwrap()).is_empty());
}

#[test]
fn the_range_follows_the_file_compared_when_the_file_shown_has_no_temperatures() {
    let dir = temp_dir("compare-nan");
    plain::write_tiff(&Thermogram::new(6, 4, vec![f32::NAN; 24], SourceFormat::Tiff).unwrap(), &dir.join("a.tif")).unwrap();
    tiff(&dir.join("b.tif"), 6, 4, 40.0);
    let mut s = opened(&dir.join("a.tif"));
    s.run("compare.open", &json!({ "path": dir.join("b.tif") })).unwrap();
    // The file compared's own coldest to hottest.
    let c = s.compared().unwrap().picture_stats().unwrap();
    assert_eq!(s.view().range, (c.min, c.max));
}

#[test]
fn uncertainties_that_cant_be_propagated_for_the_file_compared_leave_it_none_and_say_so() {
    let dir = temp_dir("compare-uncertainty-refused");
    std::fs::copy(flir(), dir.join("a.jpg")).unwrap();
    // Temperatures already: nothing to propagate uncertainties of the parameters to.
    tiff(&dir.join("b.tif"), 8, 8, 20.0);
    let mut s = opened(&dir.join("a.jpg"));
    s.run("compare.open", &json!({ "path": dir.join("b.tif") })).unwrap();
    let msg = s.set_uncertainties(Uncertainties { emissivity: 0.02, ..Uncertainties::default() }).unwrap();
    let side = s.compared().unwrap();
    assert!(side.uncertainty_at(1, 1).is_none());
    assert_eq!(msg.contains("b.tif, compared"), side.doc().unwrap().uncertainty_problem.is_some(), "{msg}");
    assert!(s.uncertainty_at(1, 1).is_some(), "the file shown has them");
}

/// A scene of patches with sharp edges on a slope, `shift` pixels to the right and `warmer` kelvin warmer.
fn scene(path: &std::path::Path, shift: f32, warmer: f32) {
    let (w, h) = (96, 72);
    #[allow(clippy::cast_precision_loss)]
    let celsius = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32 + 0.5 - shift, (i / w) as f32 + 0.5);
            let mut c = 15.0 + 0.02 * x + warmer;
            for (cx, cy, r, d) in [(25.0, 20.0, 9.0, 8.0), (65.0, 30.0, 7.0, -6.0), (45.0, 55.0, 11.0, 5.0)] {
                if (x - cx).hypot(y - cy) < r {
                    c += d;
                }
            }
            if (70.0..74.0).contains(&x) && (40.0..68.0).contains(&y) {
                c += 4.0;
            }
            c
        })
        .collect();
    plain::write_tiff(&Thermogram::new(w, h, celsius, SourceFormat::Tiff).unwrap(), path).unwrap();
}

#[test]
fn a_file_compared_is_registered_and_its_difference_read_and_saved() {
    let dir = temp_dir("compare-register");
    scene(&dir.join("a.tif"), 0.0, 0.0);
    scene(&dir.join("b.tif"), 6.0, 2.0);
    let mut s = opened(&dir.join("a.tif"));
    // Nothing compared: refused.
    assert!(s.run("compare.register", &Value::Null).is_err());
    s.run("compare.open", &json!({ "path": dir.join("b.tif") })).unwrap();
    assert!(s.registration().is_none());
    // As they are, the patches' edges disagree; registered, only the 2 K warmer is left.
    let unregistered = s.compared_difference().unwrap().stats.unwrap();
    let msg = s.run("compare.register", &Value::Null).unwrap();
    assert!(msg.starts_with("Registered"), "{msg}");
    let r = *s.registration().unwrap();
    assert!((r.transform.dx - 6.0).abs() < 0.75 && r.transform.dy.abs() < 0.75 && r.found.is_some(), "{r:?}");
    let d = s.compared_difference().unwrap().stats.unwrap();
    assert!((d.median - 2.0).abs() < 0.05 && d.sd < unregistered.sd / 3.0, "{d:?} vs {unregistered:?}");
    // Shown in place of the file compared: on the file shown's pixels, in colours about no change.
    s.run("compare.difference", &json!({ "on": true })).unwrap();
    assert!(s.update_compared_pictures().unwrap());
    let (left, right) = s.compared_pictures().unwrap();
    assert_eq!((right.width, right.height), (96, 72));
    assert_eq!(left.width % 96, 0);
    assert!(s.difference_span().unwrap() >= d.p95.abs());
    // A registration moved by hand: the difference follows.
    s.run("compare.registration", &json!({ "dx": 0.0 })).unwrap();
    assert!(s.registration().unwrap().found.is_none());
    assert_eq!(s.registration().unwrap().transform.dy, r.transform.dy, "the others as they were");
    assert!(s.update_compared_pictures().unwrap());
    assert!(s.compared_difference().unwrap().stats.unwrap().sd > d.sd);
    assert!(s.run("compare.registration", &json!({ "scale": 0.0 })).is_err());
    // Saved: a marked map (never read as temperatures), or CSV.
    s.run("compare.registration", &json!({ "dx": r.transform.dx })).unwrap();
    s.run("export.difference", &json!({ "path": dir.join("d.tif") })).unwrap();
    let data = std::fs::read(dir.join("d.tif")).unwrap();
    assert_eq!(plain::map_of(std::io::Cursor::new(&data)), Some(plain::Map::Difference));
    assert!(Thermogram::open(&dir.join("d.tif")).is_err());
    s.run("export.difference", &json!({ "path": dir.join("d.csv"), "separator": "semicolon" })).unwrap();
    let csv = std::fs::read_to_string(dir.join("d.csv")).unwrap();
    assert_eq!(csv.lines().count(), 72);
    assert!(s.run("export.difference", &json!({ "path": dir.join("a.tif") })).is_err(), "never over a thermogram");
    let e = s.run("export.difference", &json!({ "path": dir.join("b.tif") })).unwrap_err();
    assert!(e.contains("file compared"), "never over the file compared: {e}");
    assert!(Thermogram::open(&dir.join("b.tif")).is_ok());
    assert!(s.run("export.difference", &json!({ "path": dir.join("d.png") })).is_err());
    // The difference shown belongs to this comparison: another compared shows that file.
    assert!(s.showing_difference());
    s.run("compare.close", &Value::Null).unwrap();
    s.run("compare.open", &json!({ "path": dir.join("b.tif") })).unwrap();
    assert!(!s.showing_difference());
    s.run("compare.registration", &json!({ "dx": r.transform.dx })).unwrap();
    // Cleared: as they are again.
    s.run("compare.registration", &json!({})).unwrap();
    assert!(s.registration().is_none());
    // Another file shown, or compared: the registration was for the pair before.
    s.run("compare.register", &Value::Null).unwrap();
    scene(&dir.join("c.tif"), 0.0, 1.0);
    s.run("compare.open", &json!({ "path": dir.join("c.tif") })).unwrap();
    assert!(s.registration().is_none());
}

#[test]
fn images_with_nothing_to_register_by_are_said_so_and_compared_as_they_are() {
    let dir = temp_dir("compare-register-flat");
    scene(&dir.join("a.tif"), 0.0, 0.0);
    plain::write_tiff(&Thermogram::new(96, 72, vec![20.0; 96 * 72], SourceFormat::Tiff).unwrap(), &dir.join("flat.tif")).unwrap();
    let mut s = opened(&dir.join("a.tif"));
    s.run("compare.open", &json!({ "path": dir.join("flat.tif") })).unwrap();
    let e = s.run("compare.register", &Value::Null).unwrap_err();
    assert!(e.contains("no registration found"), "{e}");
    assert!(s.registration().is_none());
    // The difference still reads, as they are.
    assert!(s.compared_difference().unwrap().stats.is_some());
}

#[test]
fn a_pair_kept_is_saved_with_the_analysis_and_compared_again_when_the_file_opens() {
    let dir = temp_dir("compare-keep");
    let _cleanup = Cleanup(dir.clone());
    scene(&dir.join("a.tif"), 0.0, 0.0);
    // The same scene 6 px to the right and 2 K warmer.
    scene(&dir.join("b.tif"), 6.0, 2.0);
    let mut s = opened(&dir.join("a.tif"));
    // Over the warm patch at (25, 20), and along the hot bar's row.
    s.run("measure.add", &json!({ "items": [{ "shape": "20,15,10,10", "name": "Patch" }, { "shape": "30,10", "name": "Sp1" }] })).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    assert!(!s.unsaved());
    // Opening a comparison, registering it, showing the difference: no change to the analysis.
    s.run("compare.open", &json!({ "path": dir.join("b.tif") })).unwrap();
    s.run("compare.register", &Value::Null).unwrap();
    assert!(!s.unsaved() && !s.comparison_kept() && s.kept_pair().is_none());
    // The file shown's measurements read on it through the registration: 2 K warmer.
    let before = s.readings();
    let after = s.compared_readings().unwrap();
    for i in 0..2 {
        let (b, a) = (before[i].0.unwrap(), after[i].unwrap());
        assert!((a.mean - b.mean - 2.0).abs() < 0.05 && a.pixels == b.pixels, "{i}: {b:?} → {a:?}");
    }
    // Kept: a change to the analysis, which saves it with its registration and difference.
    let msg = s.run("compare.keep", &json!({ "on": true })).unwrap();
    assert!(msg.contains("b.tif") && s.comparison_kept() && s.unsaved(), "{msg}");
    s.run("compare.difference", &json!({ "on": true })).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("a.tif.planck.json")).unwrap()).unwrap();
    let kept = &saved["compare"];
    assert_eq!(kept["file"], "b.tif");
    assert_eq!(kept["difference"], true);
    assert!((kept["registration"]["dx"].as_f64().unwrap() - 6.0).abs() < 0.75, "{kept}");
    assert!(kept["fingerprint"].as_str().unwrap().starts_with("fnv1a64:"));
    // The measurements' export reads them on it too, with their change.
    let csv = String::from_utf8(s.measurements_bytes(planck_engine::stats::StatsFormat::Csv(Default::default())).unwrap()).unwrap();
    assert!(csv.lines().next().unwrap().ends_with("change_min_k,change_max_k,change_mean_k,change_median_k"), "{csv}");
    let json: Value = serde_json::from_slice(&s.measurements_bytes(planck_engine::stats::StatsFormat::Json).unwrap()).unwrap();
    assert_eq!(json["compared"]["file"], "b.tif");
    assert!((json["measurements"][0]["compared"]["change"]["mean"].as_f64().unwrap() - 2.0).abs() < 0.05);
    // Opened again: compared as kept, unchanged.
    let mut s = Session::default();
    let msg = s.open(&dir.join("a.tif"), true).unwrap();
    assert!(msg.contains("compared with b.tif"), "{msg}");
    assert!(s.comparison_kept() && s.showing_difference() && !s.unsaved());
    assert!((s.registration().unwrap().transform.dx - 6.0).abs() < 0.75);
    // A kept pair follows its registration: moved by hand, the analysis changed.
    s.run("compare.registration", &json!({ "dx": 0.0 })).unwrap();
    assert!(s.unsaved());
    assert_eq!(s.kept_pair().unwrap().registration.unwrap().dx, 0.0);
    // Closed, it stays kept as it was then; no longer kept, it isn't saved.
    s.run("compare.close", &Value::Null).unwrap();
    assert_eq!(s.kept_pair().unwrap().registration.unwrap().dx, 0.0);
    s.run("compare.keep", &json!({ "on": false })).unwrap();
    assert!(s.kept_pair().is_none());
    assert!(s.analysis_json().unwrap().get("compare").is_none());
}

#[test]
fn a_pair_kept_whose_file_is_gone_or_changed_is_not_compared_and_stays_kept() {
    let dir = temp_dir("compare-keep-gone");
    let _cleanup = Cleanup(dir.clone());
    scene(&dir.join("a.tif"), 0.0, 0.0);
    scene(&dir.join("b.tif"), 0.0, 1.0);
    let mut s = opened(&dir.join("a.tif"));
    s.run("compare.open", &json!({ "path": dir.join("b.tif") })).unwrap();
    s.run("compare.keep", &json!({ "on": true })).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    // Another image under its name: not compared, said so; the analysis is applied, and keeps it.
    scene(&dir.join("b.tif"), 3.0, 1.0);
    let mut s = Session::default();
    let msg = s.open(&dir.join("a.tif"), true).unwrap();
    assert!(msg.contains("another image"), "{msg}");
    assert!(s.compared().is_none() && s.kept_pair().is_some() && !s.unsaved());
    // Gone: the same.
    std::fs::remove_file(dir.join("b.tif")).unwrap();
    let mut s = Session::default();
    let msg = s.open(&dir.join("a.tif"), true).unwrap();
    assert!(msg.contains("not opened"), "{msg}");
    assert!(s.compared().is_none() && s.kept_pair().is_some() && !s.unsaved());
    // Kept to be told (the command line's warning).
    assert!(s.kept_pair_note().is_some_and(|n| n.contains("not opened")), "{:?}", s.kept_pair_note());
}

#[test]
fn a_pair_kept_whose_own_analysis_is_refused_says_so_as_it_opens() {
    let dir = temp_dir("compare-keep-refused");
    let _cleanup = Cleanup(dir.clone());
    scene(&dir.join("a.tif"), 0.0, 0.0);
    scene(&dir.join("b.tif"), 0.0, 1.0);
    let mut s = opened(&dir.join("a.tif"));
    s.run("compare.open", &json!({ "path": dir.join("b.tif") })).unwrap();
    s.run("compare.keep", &json!({ "on": true })).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    let s = opened(&dir.join("a.tif"));
    assert!(s.comparison_kept() && s.kept_pair_note().is_none());
    // The file compared with an analysis of its own, applied: nothing to warn of.
    let mut b = opened(&dir.join("b.tif"));
    b.run("measure.add", &json!({ "items": [{ "shape": "5,5,10,10", "name": "Own" }] })).unwrap();
    b.run("analysis.save", &Value::Null).unwrap();
    let s = opened(&dir.join("a.tif"));
    assert!(s.comparison_kept() && s.kept_pair_note().is_none(), "{:?}", s.kept_pair_note());
    // The file compared's own analysis can't be applied: compared still, and said so.
    std::fs::write(planck_engine::analysis::sidecar_path(&dir.join("b.tif")), "not json").unwrap();
    let mut s = Session::default();
    let msg = s.open(&dir.join("a.tif"), true).unwrap();
    assert!(s.comparison_kept(), "{msg}");
    let note = s.kept_pair_note().unwrap_or_default().to_owned();
    assert!(note.contains("as kept") && note.contains("b.tif.planck.json") && msg.contains(&note), "{note} / {msg}");
    // Applied again with it compared already: said again.
    s.apply_analysis_file(&planck_engine::analysis::sidecar_path(&dir.join("a.tif"))).unwrap();
    assert!(s.comparison_kept() && s.kept_pair_note().is_some_and(|n| n.contains("not applied")), "{:?}", s.kept_pair_note());
}

#[test]
fn a_kept_pairs_unknown_keys_are_refused_briefly() {
    let dir = temp_dir("compare-keep-long-key");
    let _cleanup = Cleanup(dir.clone());
    scene(&dir.join("a.tif"), 0.0, 0.0);
    let mut s = opened(&dir.join("a.tif"));
    s.run("analysis.save", &Value::Null).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(planck_engine::analysis::sidecar_path(&dir.join("a.tif"))).unwrap()).unwrap();
    let long = "k".repeat(100_000);
    let fp = "fnv1a64:0000000000000001";
    for compare in
        [json!({ "file": "b.tif", "fingerprint": fp, &long: 1 }), json!({ "file": "b.tif", "fingerprint": fp, "registration": { &long: 1 } })]
    {
        let mut v = saved.clone();
        v["compare"] = compare;
        let text = v.to_string();
        let e = s.apply_analysis(&text).unwrap_err();
        assert!(e.contains("unknown key") && e.len() < 400, "{}", &e[..e.len().min(200)]);
    }
}

#[cfg(unix)]
#[test]
fn a_file_whose_name_isnt_text_is_compared_but_not_kept() {
    use std::os::unix::ffi::OsStrExt;
    let dir = temp_dir("compare-keep-bytes");
    let _cleanup = Cleanup(dir.clone());
    scene(&dir.join("a.tif"), 0.0, 0.0);
    let odd = dir.join(std::ffi::OsStr::from_bytes(b"after-\xff.tif"));
    scene(&dir.join("b.tif"), 0.0, 1.0);
    // (A file system that refuses such names, as macOS's does, has nothing to keep.)
    if std::fs::rename(dir.join("b.tif"), &odd).is_err() && cfg!(target_os = "macos") {
        return;
    }
    let mut s = opened(&dir.join("a.tif"));
    s.run("compare.open", &json!({ "index": s.folder().iter().position(|p| *p == odd).unwrap() })).unwrap();
    assert!(s.compared().is_some());
    let e = s.run("compare.keep", &json!({ "on": true })).unwrap_err();
    assert!(e.contains("isn't text"), "{e}");
    assert!(s.kept_pair().is_none());
    // A folder whose name isn't text, both files in it: the name kept is text, so it is kept.
    let folder = dir.join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
    std::fs::create_dir_all(&folder).unwrap();
    scene(&folder.join("a.tif"), 0.0, 0.0);
    scene(&folder.join("b.tif"), 0.0, 1.0);
    let mut s = opened(&folder.join("a.tif"));
    s.run("compare.open", &json!({ "index": s.folder().iter().position(|p| p.ends_with("b.tif")).unwrap() })).unwrap();
    s.run("compare.keep", &json!({ "on": true })).unwrap();
    assert_eq!(s.kept_pair().unwrap().file, "b.tif");
}

#[test]
fn two_files_keeping_each_other_open_once() {
    let dir = temp_dir("compare-keep-mutual");
    let _cleanup = Cleanup(dir.clone());
    scene(&dir.join("a.tif"), 0.0, 0.0);
    scene(&dir.join("b.tif"), 0.0, 1.0);
    for (shown, other) in [("a.tif", "b.tif"), ("b.tif", "a.tif")] {
        let mut s = opened(&dir.join(shown));
        s.run("compare.open", &json!({ "path": dir.join(other) })).unwrap();
        s.run("compare.keep", &json!({ "on": true })).unwrap();
        s.run("analysis.save", &Value::Null).unwrap();
    }
    let s = opened(&dir.join("a.tif"));
    let side = s.compared().unwrap();
    assert_eq!(side.doc().unwrap().path.file_name().unwrap(), "b.tif");
    // The file compared's own kept pair is not opened inside it.
    assert!(side.compared().is_none());
}

#[test]
fn a_pair_kept_is_taken_up_however_it_comes_to_be_compared() {
    let dir = temp_dir("compare-keep-again");
    let _cleanup = Cleanup(dir.clone());
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    scene(&dir.join("a.tif"), 0.0, 0.0);
    scene(&dir.join("b.tif"), 6.0, 2.0);
    scene(&dir.join("c.tif"), 0.0, 5.0);
    let mut s = opened(&dir.join("a.tif"));
    // Compared by a path that climbs (kept absolute, `..` and all).
    s.run("compare.open", &json!({ "path": dir.join("sub/../b.tif") })).unwrap();
    s.run("compare.register", &Value::Null).unwrap();
    let r = s.registration().unwrap().transform;
    s.run("compare.keep", &json!({ "on": true })).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    // Browsed to a file without one (the comparison stays, its registration was a's), and back: as kept, unchanged.
    s.run("file.open", &json!({ "path": dir.join("c.tif") })).unwrap();
    assert!(s.compared().is_some() && s.registration().is_none());
    let msg = s.run("file.open", &json!({ "path": dir.join("a.tif") })).unwrap();
    assert!(msg.contains("as kept"), "{msg}");
    assert!(s.comparison_kept() && !s.unsaved(), "nothing changed by opening it");
    assert_eq!(s.registration().unwrap().transform, r);
    // Closed, then compared again by hand: taken up as kept, with its registration.
    s.run("compare.close", &Value::Null).unwrap();
    s.run("compare.open", &json!({ "path": dir.join("b.tif") })).unwrap();
    assert!(s.comparison_kept() && !s.unsaved());
    assert_eq!(s.registration().unwrap().transform, r);
    // Another image under the kept name: the comparison open before stays.
    scene(&dir.join("b.tif"), 1.0, 2.0);
    std::fs::copy(dir.join("c.tif"), dir.join("d.tif")).unwrap();
    let mut t = opened(&dir.join("c.tif"));
    t.run("compare.open", &json!({ "path": dir.join("d.tif") })).unwrap();
    let msg = t.run("file.open", &json!({ "path": dir.join("a.tif") })).unwrap();
    assert!(msg.contains("another image"), "{msg}");
    assert_eq!(t.compared().unwrap().doc().unwrap().path.file_name().unwrap(), "d.tif", "the comparison open stays");
    assert!(!t.comparison_kept() && t.kept_pair().is_some() && !t.unsaved());
}

#[test]
fn an_analysis_applied_by_hand_keeps_its_own_pair_not_the_one_open() {
    let dir = temp_dir("compare-keep-apply");
    let _cleanup = Cleanup(dir.clone());
    scene(&dir.join("a.tif"), 0.0, 0.0);
    scene(&dir.join("c.tif"), 6.0, 2.0);
    scene(&dir.join("d.tif"), 0.0, 1.0);
    // An analysis of a keeping d, as they are, saved aside.
    let mut s = opened(&dir.join("a.tif"));
    s.run("compare.open", &json!({ "path": dir.join("d.tif") })).unwrap();
    s.run("compare.keep", &json!({ "on": true })).unwrap();
    s.run("analysis.save", &json!({ "path": dir.join("keeps-d.json") })).unwrap();
    // Now keeping c, registered; then the other analysis applied by hand.
    s.run("compare.open", &json!({ "path": dir.join("c.tif") })).unwrap();
    s.run("compare.register", &Value::Null).unwrap();
    s.run("compare.keep", &json!({ "on": true })).unwrap();
    assert!(s.registration().is_some());
    let msg = s.run("analysis.apply", &json!({ "path": dir.join("keeps-d.json") })).unwrap();
    assert!(msg.contains("as kept"), "{msg}");
    let p = s.kept_pair().unwrap();
    assert_eq!((p.file.as_str(), p.registration), ("d.tif", None), "d as it kept it, not c's registration");
    assert!(s.comparison_kept() && s.registration().is_none() && !s.unsaved());
    // Kept d gone: c's comparison isn't taken for it.
    s.run("compare.open", &json!({ "path": dir.join("c.tif") })).unwrap();
    std::fs::remove_file(dir.join("d.tif")).unwrap();
    s.run("analysis.apply", &json!({ "path": dir.join("keeps-d.json") })).unwrap();
    assert!(!s.comparison_kept() && s.kept_pair().unwrap().file == "d.tif");
}
