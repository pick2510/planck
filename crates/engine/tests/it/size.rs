//! The measurements' physical size: the field of view and the object distance from the file, a parameter or by hand,
//! each measurement's length or area, saved with the analysis and exported.

use planck_engine::size::Source;
use planck_engine::stats::StatsFormat;
use planck_thermogram::plain::CsvSeparator;
use serde_json::{Value, json};

use super::{Cleanup, flir, opened, temp_dir, tiff};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

#[test]
fn a_file_without_a_field_of_view_or_distance_takes_them_by_hand() {
    let dir = temp_dir("size-hand");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    tiff(&file, 100, 50, 20.0);
    let mut s = opened(&file);
    let items =
        json!([{ "shape": [1, 1, 10, 5], "name": "Box" }, { "shape": [[0, 0], [30, 40]], "name": "Line" }, { "shape": [5.5, 5.5], "name": "Spot" }]);
    s.run("measure.add", &json!({ "items": items })).unwrap();
    // Neither stored: no size, and why.
    assert_eq!(s.scale().unwrap(), Err("the file stores no field of view: give it by hand".to_owned()));
    assert!(s.sizes().iter().all(Result::is_err));
    let csv = |s: &planck_engine::Session| String::from_utf8(s.measurements_bytes(StatsFormat::Csv(CsvSeparator::Comma)).unwrap()).unwrap();
    assert!(!csv(&s).contains("pixel_m"), "no size, no columns");
    // The field of view by hand: the distance is still missing.
    assert_eq!(s.run("size.set", &json!({ "fov": 90 })).unwrap(), "No size: the file stores no object distance: give it by hand");
    // And the distance: 90° at 2 m over 100 pixels, 4 cm a pixel.
    assert_eq!(s.run("size.set", &json!({ "distance": 2 })).unwrap(), "One pixel is 4.00 cm across at 2 m (field of view 90°)");
    let sc = s.scale().unwrap().unwrap();
    assert_eq!((sc.fov_from, sc.distance_from), (Source::Hand, Source::Hand));
    assert!(close(sc.pixel_m, 0.04));
    let sizes = s.sizes();
    let box_ = sizes[0].as_ref().unwrap();
    assert!(close(box_.metres, 50.0 * 0.04 * 0.04), "10 × 5 px, 0.4 × 0.2 m");
    assert_eq!(planck_engine::size::describe(box_, &s.doc().unwrap().measurements[0].shape), "40.0 cm × 20.0 cm (800 cm²)");
    assert!(close(sizes[1].as_ref().unwrap().metres, 2.0), "50 px long");
    let spot = sizes[2].as_ref().unwrap();
    assert!(close(spot.metres, 0.04));
    // Exported: JSON each measurement's, and the scale; CSV three columns.
    let v: Value = serde_json::from_slice(&s.measurements_bytes(StatsFormat::Json).unwrap()).unwrap();
    assert!(close(v["measurements"][0]["size"]["area"].as_f64().unwrap(), 0.08), "{v}");
    assert_eq!(v["size"]["fieldOfViewFrom"], "hand");
    assert_eq!(v["size"]["byHand"], json!({ "fov": 90.0, "distance": 2.0 }));
    let csv = csv(&s);
    let rows: Vec<&str> = csv.lines().collect();
    assert!(rows[0].ends_with(",pixel_m,length_m,area_m2"), "{}", rows[0]);
    assert!(rows[1].ends_with(",0.04,,0.08"), "{}", rows[1]);
    assert!(rows[2].ends_with(",0.04,2,"), "{}", rows[2]);
    assert!(rows[3].ends_with(",0.04,,"), "{}", rows[3]);
    // Refused: out of range, not numbers, unknown keys; nothing changes.
    for p in [
        json!({ "fov": 0 }),
        json!({ "fov": 180 }),
        json!({ "fov": "wide" }),
        json!({ "distance": -1 }),
        json!({ "distance": 1e7 }),
        json!({ "zoom": 2 }),
    ] {
        assert!(s.run("size.set", &p).is_err(), "{p}");
    }
    assert_eq!(s.scale().unwrap().unwrap(), sc);
    // A change to save; saved, none; read back.
    assert!(s.unsaved());
    s.run("analysis.save", &Value::Null).unwrap();
    assert!(!s.unsaved());
    let again = opened(&file);
    assert_eq!(again.doc().unwrap().size, s.doc().unwrap().size);
    assert_eq!(again.scale(), s.scale());
    // Cleared: back to the file's (none).
    s.run("size.set", &json!({ "fov": null })).unwrap();
    assert!(s.scale().unwrap().is_err());
    assert_eq!(s.doc().unwrap().size.distance_m, Some(2.0), "the other stays");
    // An analysis refused for another reason leaves the size as it was.
    s.run("size.set", &json!({ "fov": 60 })).unwrap();
    let mut v = s.analysis_json().unwrap();
    v["size"] = json!({ "fov": 30 });
    v["thresholds"] = json!([{ "name": "X", "above": 1, "only": [9] }]);
    assert!(s.apply_analysis(&v.to_string()).is_err());
    assert_eq!(s.doc().unwrap().size.fov_deg, Some(60.0));
    // Back to the file's own: none by hand.
    s.run("analysis.revert", &Value::Null).unwrap();
    assert!(s.doc().unwrap().size.is_empty());
}

#[test]
fn a_stored_distance_that_is_a_parameter_is_the_one_used_and_a_measurements_own_is_its_own() {
    let mut s = opened(&flir());
    let sc = s.scale().unwrap().unwrap();
    assert_eq!((sc.fov_from, sc.distance_from), (Source::File, Source::Parameter));
    let width = s.doc().unwrap().t.width();
    assert!(close(sc.pixel_m, planck_thermogram::size::pixel_size_m(sc.fov_deg, sc.distance_m, width).unwrap()));
    // A distance by hand is refused: it is set as a parameter, which changes the temperatures too.
    let e = s.run("size.set", &json!({ "distance": 2 })).unwrap_err();
    assert!(e.contains("one of this file's parameters"), "{e}");
    s.run("params.set", &json!({ "distance": 2 })).unwrap();
    let at2 = s.scale().unwrap().unwrap();
    assert_eq!((at2.distance_m, at2.distance_from), (2.0, Source::Parameter));
    // A measurement with its own distance is sized at it; the others at the image's.
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1, 4, 4], "name": "Near" }, { "shape": [1, 1, 4, 4], "name": "Far" }] })).unwrap();
    s.run("measure.setParameters", &json!({ "name": "Near", "distance": 1 })).unwrap();
    let sizes = s.sizes();
    let (near, far) = (sizes[sizes.len() - 2].as_ref().unwrap(), sizes[sizes.len() - 1].as_ref().unwrap());
    assert_eq!((near.scale.distance_from, far.scale.distance_from), (Source::Measurement, Source::Parameter));
    assert!(close(near.metres * 4.0, far.metres), "half as far, a quarter of the area");
    // The field of view by hand overrides the file's.
    s.run("size.set", &json!({ "fov": 10 })).unwrap();
    assert_eq!(s.scale().unwrap().unwrap().fov_from, Source::Hand);
    // An analysis with parameters and a size together: both applied, the size at the parameters' distance.
    let mut v = s.analysis_json().unwrap();
    v["parameters"]["distance"] = json!(5.0);
    v["size"] = json!({ "fov": 20 });
    s.apply_analysis(&v.to_string()).unwrap();
    let sc = s.scale().unwrap().unwrap();
    assert_eq!((sc.distance_m, sc.distance_from, sc.fov_deg, sc.fov_from), (5.0, Source::Parameter, 20.0, Source::Hand));
    // A saved analysis giving a distance for this file is refused.
    let mut v = s.analysis_json().unwrap();
    v["size"] = json!({ "distance": 2 });
    let e = s.apply_analysis(&v.to_string()).unwrap_err();
    assert!(e.contains("distance is one of its parameters"), "{e}");
    for bad in [json!({ "fov": 200 }), json!({ "zoom": 1 }), json!("wide"), json!({ "fov": "x" })] {
        v["size"] = bad.clone();
        assert!(s.apply_analysis(&v.to_string()).is_err(), "{bad}");
    }
}

#[test]
fn formulas_read_a_measurements_length_and_area() {
    let dir = temp_dir("size-formula");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    tiff(&file, 100, 50, 20.0);
    let mut s = opened(&file);
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1, 10, 5], "name": "Box" }, { "shape": [[0, 0], [30, 40]], "name": "Line" }] })).unwrap();
    s.run("measure.addFormula", &json!({ "name": "Density", "formula": "Box.area / Line.length" })).unwrap();
    let value = |s: &planck_engine::Session| s.formulas()[0].value;
    assert_eq!(value(&s), None, "no size yet");
    // 90° at 2 m over 100 pixels, 4 cm a pixel: a 10 × 5 px box of 0.08 m², a 50 px line of 2 m.
    s.run("size.set", &json!({ "fov": 90, "distance": 2 })).unwrap();
    assert!(close(value(&s).unwrap(), 0.04), "{:?}", value(&s));
    // Saved by place and read back with its value.
    s.run("analysis.save", &Value::Null).unwrap();
    let again = opened(&file);
    assert_eq!(again.formulas()[0].text, "Box.area / Line.length");
    assert!(close(value(&again).unwrap(), 0.04));
    // The field of view back to the file's, which stores none: no size, no value.
    s.run("size.set", &json!({ "fov": null })).unwrap();
    assert_eq!(value(&s), None);
}

#[test]
fn a_formulas_size_follows_the_distance_parameter_and_a_measurements_own() {
    let mut s = opened(&flir());
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1, 4, 4], "name": "Near" }, { "shape": [1, 1, 4, 4], "name": "Far" }] })).unwrap();
    s.run("measure.addFormula", &json!({ "name": "Ratio", "formula": "Far.area / Near.area" })).unwrap();
    s.run("measure.addFormula", &json!({ "name": "FarArea", "formula": "Far.area" })).unwrap();
    let values = |s: &planck_engine::Session| s.formulas().iter().map(|f| f.value.unwrap()).collect::<Vec<_>>();
    assert!(close(values(&s)[0], 1.0), "both at the image's distance");
    // The distance as a parameter: twice as far, four times the area.
    let before = values(&s)[1];
    let d = s.scale().unwrap().unwrap().distance_m;
    s.run("params.set", &json!({ "distance": d * 2.0 })).unwrap();
    assert!(close(values(&s)[1], before * 4.0), "{} vs {before}", values(&s)[1]);
    // Near's own distance, half the image's: a quarter of the area.
    s.run("measure.setParameters", &json!({ "name": "Near", "distance": d })).unwrap();
    assert!(close(values(&s)[0], 4.0), "{:?}", values(&s));
}
