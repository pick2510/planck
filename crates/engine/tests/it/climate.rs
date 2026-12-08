//! The inside climate: given by hand, giving the dew point and each pixel's surface humidity; read by formulas; saved
//! in the analysis.

use planck_thermogram::humidity::Climate;
use serde_json::{Value, json};

use super::{fixture, opened, temp_dir};

/// A radiometric file made here: 40 × 30, warming from 5 °C to 25 °C across.
fn wall(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("wall.jpg");
    std::fs::write(&path, fixture::Builder::gradient(40, 30, 5.0, 25.0).jpeg()).unwrap();
    path
}

#[test]
fn the_climate_gives_the_dew_point_and_each_pixel_s_surface_humidity() {
    let dir = temp_dir("climate-reads");
    let path = wall(&dir);
    let mut s = opened(&path);
    assert_eq!(s.surface_humidity_at(5, 5), None, "without a climate");
    assert!(s.run("climate.clear", &Value::Null).is_err());
    let msg = s.run("climate.set", &json!({ "air": 20, "humidity": 50 })).unwrap();
    assert!(msg.contains("dew point 9.3 °C"), "{msg}");
    let c = Climate::new(20.0, 50.0).unwrap();
    for (x, y) in [(0, 0), (20, 10), (39, 29)] {
        let t = f64::from(s.temperature_at(x, y).unwrap());
        assert_eq!(s.surface_humidity_at(x, y), c.surface_humidity_pct(t), "({x}, {y}) at {t} °C");
    }
    // Colder is more humid.
    assert!(s.surface_humidity_at(0, 5).unwrap() > s.surface_humidity_at(39, 5).unwrap());
    // Refused; nothing changes.
    for p in [
        json!({ "air": 20 }),
        json!({ "humidity": 50 }),
        json!({ "air": 60, "humidity": 50 }),
        json!({ "air": 20, "humidity": 0 }),
        json!({ "air": "x", "humidity": 50 }),
    ] {
        assert!(s.run("climate.set", &p).is_err(), "{p}");
    }
    assert_eq!(s.climate(), Some(c));
}

#[test]
fn formulas_read_the_climate() {
    let dir = temp_dir("climate-formulas");
    let mut s = opened(&wall(&dir));
    s.run("measure.add", &json!({ "items": [{ "shape": [2, 2, 10, 10] }] })).unwrap();
    s.run("measure.addFormula", &json!({ "name": "D", "formula": "dewPoint" })).unwrap();
    s.run("measure.addFormula", &json!({ "name": "R", "formula": "m[0].surfaceRh" })).unwrap();
    s.run("measure.addFormula", &json!({ "name": "A", "formula": "insideAir + insideHumidity" })).unwrap();
    let values = |s: &planck_engine::Session| s.formulas().iter().map(|f| f.value).collect::<Vec<_>>();
    assert_eq!(values(&s), vec![None, None, None], "no climate: no values");
    s.run("climate.set", &json!({ "air": 20, "humidity": 50 })).unwrap();
    let c = Climate::new(20.0, 50.0).unwrap();
    let min = f64::from(s.readings()[0].0.unwrap().min);
    let v = values(&s);
    assert_eq!(v[0], c.dew_point_c());
    assert_eq!(v[1], c.surface_humidity_pct(min), "at the region's coldest pixel");
    assert_eq!(v[2], Some(70.0));
    // In °F, the temperatures; the humidities as they are.
    s.run("view.unit", &json!({ "unit": "f" })).unwrap();
    let f = values(&s);
    assert!((f[0].unwrap() - (c.dew_point_c().unwrap() * 1.8 + 32.0)).abs() < 1e-9);
    assert_eq!(f[1], v[1]);
    // A formula can't be named as one of them.
    assert!(s.run("measure.addFormula", &json!({ "name": "dewpoint", "formula": "1" })).is_err());
}

#[test]
fn the_climate_is_saved_in_the_analysis() {
    let dir = temp_dir("climate-saved");
    let path = wall(&dir);
    let mut s = opened(&path);
    s.run("climate.set", &json!({ "air": 21.5, "humidity": 55 })).unwrap();
    assert!(s.unsaved());
    assert_eq!(s.analysis_json().unwrap()["climate"], json!({ "air": 21.5, "humidity": 55.0 }));
    s.run("analysis.save", &Value::Null).unwrap();
    assert_eq!(opened(&path).climate(), s.climate());
    // Refused when it doesn't fit; nothing changes.
    let mut v = s.analysis_json().unwrap();
    for bad in [json!({ "air": 21 }), json!({ "air": 99, "humidity": 50 }), json!({ "air": 20, "humidity": 50, "x": 1 }), json!(5)] {
        v["climate"] = bad.clone();
        assert!(s.apply_analysis(&v.to_string()).is_err(), "{bad}");
    }
    assert_eq!(s.climate().unwrap().air_c, 21.5);
    s.run("climate.clear", &Value::Null).unwrap();
    assert!(s.analysis_json().unwrap().get("climate").is_none());
}

#[test]
fn the_surface_humidity_map_is_exported_and_never_opened_as_temperatures() {
    let dir = temp_dir("climate-export");
    let path = wall(&dir);
    let mut s = opened(&path);
    let tif = dir.join("rh.tif");
    assert!(s.run("export.surfaceHumidity", &json!({ "path": tif })).is_err(), "no climate");
    s.run("climate.set", &json!({ "air": 20, "humidity": 50 })).unwrap();
    s.run("export.surfaceHumidity", &json!({ "path": tif })).unwrap();
    let data = std::fs::read(&tif).unwrap();
    assert!(planck_thermogram::plain::read_tiff(&data).is_err());
    let map = planck_thermogram::plain::read_uncertainty_tiff(&data);
    assert!(map.is_err(), "not an uncertainty map either");
    let csv = dir.join("rh.csv");
    s.run("export.surfaceHumidity", &json!({ "path": csv, "separator": "semicolon" })).unwrap();
    let text = std::fs::read_to_string(&csv).unwrap();
    let first: f64 = text.lines().next().unwrap().split(';').next().unwrap().replace(',', ".").parse().unwrap();
    assert!((first - s.surface_humidity_at(0, 0).unwrap()).abs() < 1e-4, "{first}");
    assert!(s.run("export.surfaceHumidity", &json!({ "path": dir.join("rh.png") })).is_err());
    assert!(s.run("export.surfaceHumidity", &json!({ "path": tif, "separator": "tab" })).is_err());
    // Opened, it is refused, saying what it is.
    let e = planck_engine::Session::default().open(&tif, false).unwrap_err().to_string();
    assert!(e.contains("surface humidity map"), "{e}");
}

#[test]
fn a_formula_saved_with_a_name_that_became_a_parameter_s_still_opens() {
    let dir = temp_dir("climate-old-names");
    let path = wall(&dir);
    let mut s = opened(&path);
    s.run("measure.add", &json!({ "items": [{ "shape": [2, 2, 10, 10], "name": "Wall" }] })).unwrap();
    let mut v = s.analysis_json().unwrap();
    // As planck 0.2 saved them: formulas by place, one named as the dew point is now.
    v["formulas"] = json!([{ "name": "DewPoint", "formula": "m[0].min - 5" }, { "name": "Gap", "formula": "m[0].min - f[0]" }]);
    s.apply_analysis(&v.to_string()).unwrap();
    let f = s.formulas();
    assert_eq!(f.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["DewPoint", "Gap"]);
    assert_eq!(f[1].text, "Wall.min - \"DewPoint\"", "shown in quotes: bare, it is the parameter");
    assert!((f[1].value.unwrap() - 5.0).abs() < 1e-4);
    // Its text reads back as the same formula.
    s.run("measure.setFormula", &json!({ "index": 1, "formula": f[1].text })).unwrap();
    assert!((s.formulas()[1].value.unwrap() - 5.0).abs() < 1e-4);
    // A new one can't take such a name.
    assert!(s.run("measure.addFormula", &json!({ "name": "insideair", "formula": "1" })).is_err());
}
