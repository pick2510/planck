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

#[test]
fn the_outside_air_gives_frsi_and_the_risk_its_critical_temperature() {
    use planck_thermogram::building::{Building, Limits};
    let dir = temp_dir("climate-risk");
    let mut s = opened(&wall(&dir));
    assert!(s.run("risk.set", &json!({ "show": true })).is_err(), "no climate");
    s.run("climate.set", &json!({ "air": 20, "humidity": 50 })).unwrap();
    assert_eq!(s.frsi_at(5, 5), None, "no outside temperature");
    assert!(s.run("export.frsi", &json!({ "path": dir.join("f.tif") })).is_err());
    // Too warm outside, or out of range: refused.
    for e in [19.5, 20.0, 30.0, -41.0] {
        assert!(s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": e })).is_err(), "{e}");
    }
    s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": 0 })).unwrap();
    for (x, y) in [(0, 0), (20, 10), (39, 29)] {
        let t = f64::from(s.temperature_at(x, y).unwrap());
        assert!((s.frsi_at(x, y).unwrap() - t / 20.0).abs() < 1e-12, "({x}, {y}) at {t} °C");
    }
    // Kept when the climate is set again without it, let go of with null; refused once the inside is too cold for it.
    s.run("climate.set", &json!({ "air": 21, "humidity": 50 })).unwrap();
    assert_eq!(s.building().unwrap().outside_c, Some(0.0));
    assert!(s.run("climate.set", &json!({ "air": 0.5, "humidity": 50 })).is_err());
    assert_eq!(s.climate().unwrap().air_c, 21.0, "nothing changed");
    s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": null })).unwrap();
    assert_eq!(s.building().unwrap().outside_c, None);
    s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": 0 })).unwrap();

    // The critical temperature: 80 % surface humidity by default (12.6 °C for 20 °C and 50 %).
    let b = s.building().unwrap();
    assert_eq!(b.limits, Limits::default());
    let critical = b.critical_c().unwrap();
    assert!((critical - 12.6).abs() < 0.05, "{critical}");
    assert!((b.climate.surface_humidity_pct(critical).unwrap() - 80.0).abs() < 1e-9);
    // The minimum fRsi (as EN ISO 13788 works it out) is that surface's.
    assert!((b.frsi_min().unwrap() - critical / 20.0).abs() < 1e-12);
    // Air more humid than the limit: the critical temperature is above the air's, and the minimum fRsi above 1.
    s.run("climate.set", &json!({ "air": 20, "humidity": 90, "outside": 0 })).unwrap();
    let humid = s.building().unwrap();
    assert!(humid.critical_c().unwrap() > 20.0 && humid.frsi_min().unwrap() > 1.0, "{:?}", humid.critical_c());
    s.run("climate.set", &json!({ "air": 20, "humidity": 50 })).unwrap();
    // At 100 %, the dew point; with an fRsi limit above, the fRsi's.
    s.run("risk.set", &json!({ "humidity": 100 })).unwrap();
    assert!((s.building().unwrap().critical_c().unwrap() - b.climate.dew_point_c().unwrap()).abs() < 1e-9);
    let msg = s.run("risk.set", &json!({ "humidity": 80, "frsi": 0.75 })).unwrap();
    assert!(msg.contains("15.0 °C") && msg.contains("fRsi 0.75"), "{msg}");
    assert_eq!(s.building().unwrap().critical_c(), Some(15.0));
    for bad in [json!({ "humidity": 40 }), json!({ "humidity": 101 }), json!({ "frsi": 1 }), json!({ "frsi": 0 }), json!({ "show": "yes" })] {
        assert!(s.run("risk.set", &bad).is_err(), "{bad}");
    }

    // A measurement's share at risk: its pixels at or below 15 °C.
    s.run("measure.add", &json!({ "items": [{ "shape": [0, 0, 40, 30] }, { "shape": [36, 0, 4, 30] }] })).unwrap();
    let shares = s.risk_shares();
    let expected = |x0: usize, x1: usize| {
        let all: Vec<f32> = (x0..x1).flat_map(|x| (0..30).map(move |y| (x, y))).map(|(x, y)| s.temperature_at(x, y).unwrap()).collect();
        100.0 * all.iter().filter(|&&t| t <= 15.0).count() as f64 / all.len() as f64
    };
    assert!((shares[0].unwrap() - expected(0, 40)).abs() < 1e-9, "{shares:?}");
    assert!(shares[0].unwrap() > 10.0 && shares[0].unwrap() < 90.0);
    assert!((shares[1].unwrap() - expected(36, 40)).abs() < 1e-9, "{shares:?}");
    s.run("measure.addFormula", &json!({ "name": "R", "formula": "m[0].atRisk" })).unwrap();
    s.run("measure.addFormula", &json!({ "name": "F", "formula": "m[0].frsi" })).unwrap();
    s.run("measure.addFormula", &json!({ "name": "E", "formula": "outsideAir" })).unwrap();
    let f = s.formulas();
    assert_eq!(f[0].value, shares[0]);
    let min = f64::from(s.readings()[0].0.unwrap().min);
    assert!((f[1].value.unwrap() - min / 20.0).abs() < 1e-12);
    assert_eq!(f[2].value, Some(0.0));

    // Shown on the picture: the pixels at or below it in the risk colour.
    s.update_picture().unwrap();
    let colour_at = |s: &planck_engine::Session, x: usize| {
        let c = s.doc().unwrap().composite().unwrap();
        let i = x * 4;
        [c.rgba[i], c.rgba[i + 1], c.rgba[i + 2]]
    };
    assert_ne!(colour_at(&s, 0), planck_thermogram::palette::RISK_COLOUR, "not shown yet");
    s.run("risk.set", &json!({ "show": true })).unwrap();
    s.update_picture().unwrap();
    assert_eq!(colour_at(&s, 0), planck_thermogram::palette::RISK_COLOUR);
    assert_ne!(colour_at(&s, 39), planck_thermogram::palette::RISK_COLOUR);

    // Saved, and back as saved; removing the climate takes the rest along.
    let v = s.analysis_json().unwrap();
    assert_eq!(v["climate"], json!({ "air": 20.0, "humidity": 50.0, "outside": 0.0 }));
    assert_eq!(v["risk"], json!({ "humidity": 80.0, "frsi": 0.75, "show": true }));
    let kept = s.building();
    s.run("climate.clear", &Value::Null).unwrap();
    assert!(!s.risk_shown());
    assert_eq!(s.risk_shares()[0], None);
    s.apply_analysis(&v.to_string()).unwrap();
    assert_eq!(s.building(), kept);
    assert!(s.risk_shown());
    // An fRsi limit without the outside air is kept, and said to do nothing yet.
    s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": null })).unwrap();
    let msg = s.run("risk.set", &json!({ "frsi": 0.8 })).unwrap();
    assert!(msg.contains("acts only with the outside air"), "{msg}");
    assert!((s.building().unwrap().critical_c().unwrap() - critical).abs() < 1e-9);
    s.run("climate.clear", &Value::Null).unwrap();
    s.run("climate.set", &json!({ "air": 20, "humidity": 50 })).unwrap();
    let b = s.building().unwrap();
    assert_eq!(b, Building { climate: b.climate, outside_c: None, limits: Limits::default() });
    assert!(s.analysis_json().unwrap().get("risk").is_none(), "the defaults aren't saved");
}

#[test]
fn the_frsi_map_is_exported_and_never_opened_as_temperatures() {
    let dir = temp_dir("climate-frsi-export");
    let mut s = opened(&wall(&dir));
    s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": 0 })).unwrap();
    let tif = dir.join("f.tif");
    s.run("export.frsi", &json!({ "path": tif })).unwrap();
    let data = std::fs::read(&tif).unwrap();
    assert_eq!(planck_thermogram::plain::map_of(std::io::Cursor::new(&data)), Some(planck_thermogram::plain::Map::Frsi));
    assert!(planck_thermogram::plain::read_tiff(&data).is_err());
    let csv = dir.join("f.csv");
    s.run("export.frsi", &json!({ "path": csv })).unwrap();
    let first: f64 = std::fs::read_to_string(&csv).unwrap().lines().next().unwrap().split(',').next().unwrap().parse().unwrap();
    assert!((first - s.frsi_at(0, 0).unwrap()).abs() < 1e-6, "{first}");
    assert!(s.run("export.frsi", &json!({ "path": dir.join("f.png") })).is_err());
    let e = planck_engine::Session::default().open(&tif, false).unwrap_err().to_string();
    assert!(e.contains("fRsi map"), "{e}");
}

#[test]
fn the_shares_at_risk_read_each_measurement_with_its_own_parameters() {
    let dir = temp_dir("climate-risk-local");
    let mut s = opened(&wall(&dir));
    s.run("climate.set", &json!({ "air": 20, "humidity": 50 })).unwrap();
    // Boxes alternating between three emissivities and the image's, more sets than images are kept.
    let items: Vec<serde_json::Value> = (0..40)
        .map(|i| {
            let shape = json!([i % 36, (i / 36) * 10, 4, 10]);
            match i % 4 {
                0 => json!({ "shape": shape }),
                k => json!({ "shape": shape, "parameters": { "emissivity": 0.7 + 0.05 * f64::from(k) } }),
            }
        })
        .collect();
    s.run("measure.add", &json!({ "items": items })).unwrap();
    let shares = s.risk_shares();
    let critical = s.building().unwrap().critical_c().unwrap() as f32;
    let doc = s.doc().unwrap();
    for (i, m) in doc.measurements.iter().enumerate() {
        let t = s.read_by(m).unwrap();
        assert_eq!(shares[i], m.share_at_or_below(&t, critical), "measurement {i}");
    }
    // Local parameters change what is at risk.
    assert!(shares.iter().any(|v| v.is_some_and(|p| p > 0.0)));
    // A formula reading .atRisk gets the share.
    s.run("measure.addFormula", &json!({ "name": "A", "formula": "m[0].atRisk" })).unwrap();
    assert_eq!(s.formulas()[0].value, shares[0]);
}

#[test]
fn the_range_follows_the_climate_from_the_outside_air_to_the_inside_air() {
    let dir = temp_dir("climate-range");
    let path = wall(&dir);
    let mut s = opened(&path);
    // It needs both air temperatures, and says which is missing.
    assert_eq!(s.disabled_reason("range.climate"), Some("No inside climate is given"));
    s.run("climate.set", &json!({ "air": 20, "humidity": 50 })).unwrap();
    assert_eq!(s.disabled_reason("range.climate"), Some("No outside air temperature is given"));
    s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": 0 })).unwrap();
    let msg = s.run("range.climate", &Value::Null).unwrap();
    let unit = s.view().unit;
    assert!(msg.contains(&format!("{} to {}", unit.format(Some(0.0)), unit.format(Some(20.0)))), "{msg}");
    assert_eq!((s.view().range, s.view().climate_range, s.view().auto_range), ((0.0, 20.0), true, false));
    // It follows the climate; without one it stays where it was until one is given again.
    s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": -10 })).unwrap();
    assert_eq!(s.view().range, (-10.0, 20.0));
    s.run("climate.clear", &Value::Null).unwrap();
    assert_eq!((s.view().range, s.view().climate_range), ((-10.0, 20.0), true));
    s.run("climate.set", &json!({ "air": 21, "humidity": 50, "outside": 1 })).unwrap();
    assert_eq!(s.view().range, (1.0, 21.0));
    // Saved with its span, and opened following it.
    let scale = s.analysis_json().unwrap()["scale"].clone();
    assert_eq!((&scale["auto"], &scale["climate"], &scale["low"], &scale["high"]), (&json!(false), &json!(true), &json!(1.0), &json!(21.0)));
    s.run("analysis.save", &Value::Null).unwrap();
    let again = opened(&path);
    assert_eq!((again.view().range, again.view().climate_range), ((1.0, 21.0), true));
    // Another file with its own climate: the range takes that one's span, so the two compare by colour.
    let other = dir.join("other.jpg");
    std::fs::copy(&path, &other).unwrap();
    let mut b = opened(&other);
    b.run("climate.set", &json!({ "air": 22, "humidity": 50, "outside": -5 })).unwrap();
    b.run("range.climate", &Value::Null).unwrap();
    b.run("analysis.save", &Value::Null).unwrap();
    s.open(&other, false).unwrap();
    assert_eq!((s.view().range, s.view().climate_range), ((-5.0, 22.0), true));
    // A range set or fitted to the image ends it; saved without it.
    s.run("range.set", &json!({ "low": 0, "high": 30 })).unwrap();
    assert!(!s.view().climate_range);
    assert!(s.analysis_json().unwrap()["scale"].get("climate").is_none());
    s.run("range.climate", &Value::Null).unwrap();
    s.run("range.fit", &Value::Null).unwrap();
    assert_eq!((s.view().climate_range, s.view().auto_range), (false, true));
    // Refused as saved where it doesn't fit.
    let mut v = s.analysis_json().unwrap();
    for bad in [json!(true), json!("yes")] {
        v["scale"]["climate"] = bad.clone();
        assert!(s.apply_analysis(&v.to_string()).is_err(), "{bad}");
    }
}

#[test]
fn a_range_following_the_climate_from_a_files_analysis_goes_with_that_file() {
    let dir = temp_dir("climate-range-file");
    let plain = wall(&dir);
    let (saved, after) = (dir.join("saved.jpg"), dir.join("after.jpg"));
    std::fs::copy(&plain, &saved).unwrap();
    std::fs::copy(&plain, &after).unwrap();
    let mut b = opened(&saved);
    b.run("climate.set", &json!({ "air": 22, "humidity": 50, "outside": -5 })).unwrap();
    b.run("range.climate", &Value::Null).unwrap();
    b.run("analysis.save", &Value::Null).unwrap();
    // Brought by its analysis, it goes when the next file has none: the range follows the image again.
    let mut s = opened(&plain);
    assert!(s.view().auto_range);
    s.open(&saved, false).unwrap();
    assert_eq!((s.view().range, s.view().climate_range), ((-5.0, 22.0), true));
    s.open(&after, false).unwrap();
    assert_eq!((s.view().climate_range, s.view().auto_range), (false, true));
    // Turned off and on again by hand on that file, it is a choice like any other: it goes on to the next file.
    s.open(&saved, false).unwrap();
    s.run("range.fit", &Value::Null).unwrap();
    s.run("range.climate", &Value::Null).unwrap();
    // It goes on as last shown: with the span of a climate changed after it was chosen.
    let chosen = s.view().range;
    s.run("climate.set", &json!({ "air": 25, "humidity": 50, "outside": 1 })).unwrap();
    let span = s.view().range;
    assert_ne!(span, chosen);
    s.open(&after, false).unwrap();
    assert_eq!((s.view().range, s.view().climate_range, s.view().auto_range), (span, true, false));
    // Likewise following the image, chosen again by hand on a file whose analysis follows the image.
    let fits = dir.join("fits.jpg");
    std::fs::copy(&plain, &fits).unwrap();
    let mut f = opened(&fits);
    f.run("range.fit", &Value::Null).unwrap();
    f.run("analysis.save", &Value::Null).unwrap();
    s.run("climate.set", &json!({ "air": 21, "humidity": 50, "outside": -3 })).unwrap();
    s.run("range.climate", &Value::Null).unwrap();
    s.open(&fits, false).unwrap();
    assert_eq!((s.view().climate_range, s.view().auto_range), (false, true));
    s.run("range.fit", &Value::Null).unwrap();
    s.open(&after, false).unwrap();
    assert_eq!((s.view().climate_range, s.view().auto_range), (false, true));
    // A range typed in after a mode chosen by hand is like one typed in alone: the same as its file's analysis, it
    // goes with the file.
    let fixed = dir.join("fixed.jpg");
    std::fs::copy(&plain, &fixed).unwrap();
    let mut x = opened(&fixed);
    let (lo, hi) = x.view().range;
    x.run("range.set", &json!({ "low": lo - 1.0, "high": hi + 1.0 })).unwrap();
    x.run("analysis.save", &Value::Null).unwrap();
    s.open(&fixed, false).unwrap();
    let (lo, hi) = s.view().range;
    assert!(!s.view().auto_range);
    s.run("range.fit", &Value::Null).unwrap();
    s.run("range.set", &json!({ "low": lo, "high": hi })).unwrap();
    s.open(&after, false).unwrap();
    assert_eq!((s.view().climate_range, s.view().auto_range), (false, true));
    // A choice by hand that an analysis applied afterwards sets again is that analysis's: it goes with the file.
    s.open(&saved, false).unwrap();
    s.run("range.climate", &Value::Null).unwrap();
    s.apply_analysis(&b.analysis_json().unwrap().to_string()).unwrap();
    assert!(s.view().climate_range);
    s.open(&after, false).unwrap();
    assert_eq!((s.view().climate_range, s.view().auto_range), (false, true));
    // Switched on by hand, it goes on to the next file, keeping its span there without a climate.
    s.run("climate.set", &json!({ "air": 21, "humidity": 50, "outside": -3 })).unwrap();
    s.run("range.climate", &Value::Null).unwrap();
    s.open(&plain, false).unwrap();
    assert_eq!((s.view().range, s.view().climate_range), ((-3.0, 21.0), true));
    // Read back without a climate: its low and high are the range until one is given, which it then takes.
    let mut v = s.analysis_json().unwrap();
    v["scale"]["low"] = json!(3.0);
    v["scale"]["high"] = json!(7.0);
    assert!(v.get("climate").is_none());
    s.apply_analysis(&v.to_string()).unwrap();
    assert_eq!((s.view().range, s.view().climate_range), ((3.0, 7.0), true));
    s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": 2 })).unwrap();
    assert_eq!(s.view().range, (2.0, 20.0));
    // Reverted: as it was when the file opened, following the climate with the span it came with.
    s.run("analysis.revert", &Value::Null).unwrap();
    assert_eq!((s.view().range, s.view().climate_range, s.climate()), ((-3.0, 21.0), true, None));
}
