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
