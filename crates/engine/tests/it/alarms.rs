//! Alarm thresholds: added, changed and removed by command, checked against the measurements they name, exported,
//! and taken along as measurements go.

use planck_engine::Session;
use planck_engine::stats::StatsFormat;
use planck_thermogram::plain::CsvSeparator;
use serde_json::{Value, json};

use super::{Cleanup, opened, temp_dir, tiff};

/// Each alarm's verdicts, as the export writes them.
fn verdicts(s: &Session) -> Vec<Vec<Option<&'static str>>> {
    s.alarms().iter().map(|(_, v)| v.iter().map(|v| v.map(|v| v.id())).collect()).collect()
}

#[test]
fn alarms_check_the_measurements_they_name_and_go_with_them() {
    // 8 × 6, each pixel 20 °C + its column: Box over columns 1 to 3 (21 to 23 °C), Hot a spot at 26 °C.
    let dir = temp_dir("alarms");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    assert_eq!(s.disabled_reason("measure.addThreshold"), Some("There are no measurements"));
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1, 3, 2], "name": "Box" }, { "shape": [6.5, 2.5], "name": "Hot" }] })).unwrap();
    assert_eq!(s.disabled_reason("measure.setThreshold"), Some("There are no alarms"));
    // Above 24 °C (the maximum, by default): Hot crosses it, Box does not.
    assert_eq!(s.run("measure.addThreshold", &json!({ "above": 24 })).unwrap(), "Added the alarm T1 (max above 24 °C)");
    // Below 22 °C, the minimum by default, of Box alone.
    s.run("measure.addThreshold", &json!({ "name": "Cold", "below": 22, "only": ["box"] })).unwrap();
    assert_eq!(verdicts(&s), [vec![Some("clear"), Some("crossed")], vec![Some("crossed"), None]]);
    // Changed: only what is given; the name it has now, when given, must match.
    s.run("measure.setThreshold", &json!({ "index": 0, "alarm": "t1", "above": 22.5 })).unwrap();
    assert_eq!(verdicts(&s)[0], [Some("crossed"), Some("crossed")]);
    s.run("measure.setThreshold", &json!({ "index": 0, "of": "mean", "name": "Warm" })).unwrap();
    assert_eq!(verdicts(&s)[0], [Some("clear"), Some("crossed")], "Box's mean is 22 °C");
    s.run("measure.setThreshold", &json!({ "index": 0, "only": [1] })).unwrap();
    assert_eq!(verdicts(&s)[0], [None, Some("crossed")]);
    s.run("measure.setThreshold", &json!({ "index": 0, "only": null, "below": 30 })).unwrap();
    let (t, _) = &s.alarms()[0];
    assert_eq!((t.name.as_str(), t.when.id(), t.limit, t.of.id(), t.only.clone()), ("Warm", "below", 30.0, "mean", None));
    s.run("measure.setThreshold", &json!({ "index": 0, "above": 22.5, "of": "max" })).unwrap();
    let before = s.alarms();
    for (id, p) in [
        ("measure.addThreshold", json!({})),
        ("measure.addThreshold", json!({ "above": 1, "below": 2 })),
        ("measure.addThreshold", json!({ "above": "hot" })),
        ("measure.addThreshold", json!({ "above": 1e7 })),
        ("measure.addThreshold", json!({ "above": 1, "of": "p95" })),
        ("measure.addThreshold", json!({ "above": 1, "only": [] })),
        ("measure.addThreshold", json!({ "above": 1, "only": [2] })),
        ("measure.addThreshold", json!({ "above": 1, "only": ["Nobody"] })),
        ("measure.addThreshold", json!({ "above": 1, "only": "Box" })),
        ("measure.addThreshold", json!({ "above": 1, "name": "cold" })),
        ("measure.addThreshold", json!({ "above": 1, "name": " " })),
        ("measure.setThreshold", json!({ "index": 2, "above": 1 })),
        ("measure.setThreshold", json!({ "index": 0, "alarm": "Cold", "above": 1 })),
        ("measure.setThreshold", json!({ "index": 0, "name": "COLD" })),
        ("measure.setThreshold", json!({ "index": 0, "above": 1, "below": 1 })),
        ("measure.removeThreshold", json!({ "index": 2 })),
        ("measure.removeThreshold", json!({ "index": 1, "alarm": "Warm" })),
    ] {
        assert!(s.run(id, &p).is_err(), "{id} {p}");
    }
    assert_eq!(s.alarms(), before);

    // The JSON export: each as saved, with its verdicts; the CSV: what each measurement crosses.
    let export: Value = serde_json::from_slice(&s.measurements_bytes(StatsFormat::Json).unwrap()).unwrap();
    assert_eq!(export["unit"]["threshold"], "celsius");
    assert_eq!(
        export["thresholds"],
        json!([
            { "name": "Warm", "above": 22.5, "of": "max", "verdicts": ["crossed", "crossed"] },
            { "name": "Cold", "below": 22.0, "of": "min", "only": [0], "verdicts": ["crossed", null] },
        ])
    );
    let csv = String::from_utf8(s.measurements_bytes(StatsFormat::Csv(CsvSeparator::Comma)).unwrap()).unwrap();
    let rows: Vec<&str> = csv.lines().collect();
    assert!(rows[0].ends_with(",alarms"), "{}", rows[0]);
    assert!(rows[1].starts_with("Box,") && rows[1].ends_with(",Warm; Cold"), "{}", rows[1]);
    assert!(rows[2].starts_with("Hot,") && rows[2].ends_with(",Warm"), "{}", rows[2]);

    // Removing a measurement takes the alarms that checked only it; the others check those left.
    assert_eq!(s.run("measure.remove", &json!({ "name": "Box" })).unwrap(), "Removed Box and the alarm that checked only it");
    assert_eq!(verdicts(&s), [vec![Some("crossed")]]);
    assert_eq!(s.run("measure.removeThreshold", &json!({ "index": 0, "alarm": "warm" })).unwrap(), "Removed the alarm Warm");
    let export: Value = serde_json::from_slice(&s.measurements_bytes(StatsFormat::Json).unwrap()).unwrap();
    assert!(export.get("thresholds").is_none() && export["unit"].get("threshold").is_none());
    let csv = String::from_utf8(s.measurements_bytes(StatsFormat::Csv(CsvSeparator::Comma)).unwrap()).unwrap();
    assert!(!csv.contains("alarms"));
}

#[test]
fn an_alarm_for_every_measurement_outlasts_the_last_one_and_is_saved() {
    let dir = temp_dir("alarms-none-left");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1], "name": "A" }] })).unwrap();
    s.run("measure.addThreshold", &json!({ "name": "Hot", "above": 60 })).unwrap();
    s.run("measure.remove", &json!({ "name": "A" })).unwrap();
    assert_eq!(s.alarms().len(), 1, "it checks every measurement, of which there are none");
    // Saved and read back: kept.
    s.run("analysis.save", &Value::Null).unwrap();
    let again = opened(&file);
    assert_eq!(again.alarms(), s.alarms());
}

#[test]
fn insulation_alarms_check_frsi_or_the_difference_to_the_inside_air_with_the_climate() {
    // 8 × 6, each pixel 20 °C + its column: Box's minimum 21 °C, Hot a spot at 26 °C.
    let dir = temp_dir("alarms-insulation");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1, 3, 2], "name": "Box" }, { "shape": [6.5, 2.5], "name": "Hot" }] })).unwrap();
    // Each needs its climate, and says which.
    let e = s.run("measure.addThreshold", &json!({ "below": 0.6, "on": "frsi" })).unwrap_err();
    assert!(e.contains("needs the inside climate"), "{e}");
    s.run("climate.set", &json!({ "air": 30, "humidity": 50 })).unwrap();
    let e = s.run("measure.addThreshold", &json!({ "below": 0.6, "on": "frsi" })).unwrap_err();
    assert!(e.contains("needs the outside air"), "{e}");
    // Below the inside air by more than 5 K: Box at -9 K crosses, Hot at -4 K does not.
    let msg = s.run("measure.addThreshold", &json!({ "name": "Drop", "below": -5, "on": "insidedifference" })).unwrap();
    assert_eq!(msg, "Added the alarm Drop (min − inside air below -5 K)");
    assert_eq!(verdicts(&s), [vec![Some("crossed"), Some("clear")]]);
    // fRsi with 10 °C outside: Box (21 - 10) / 20 = 0.55, Hot 0.8.
    s.run("climate.set", &json!({ "air": 30, "humidity": 50, "outside": 10 })).unwrap();
    let msg = s.run("measure.addThreshold", &json!({ "name": "Mould", "below": 0.6, "on": "frsi" })).unwrap();
    assert_eq!(msg, "Added the alarm Mould (fRsi of min below 0.6)");
    assert_eq!(verdicts(&s)[1], [Some("crossed"), Some("clear")]);
    // What it checks changed without a limit: the limit kept where it lies, 0.6 at 22 °C, -8 K from the inside air.
    s.run("measure.setThreshold", &json!({ "index": 1, "on": "temperature" })).unwrap();
    assert_eq!(s.alarms()[1].0.limit, 22.0);
    s.run("measure.setThreshold", &json!({ "index": 1, "on": "insideDifference" })).unwrap();
    assert_eq!(s.alarms()[1].0.limit, -8.0);
    s.run("measure.setThreshold", &json!({ "index": 1, "on": "frsi" })).unwrap();
    assert_eq!(s.alarms()[1].0.limit, 0.6);
    // With a limit, that limit.
    s.run("measure.setThreshold", &json!({ "index": 1, "on": "temperature", "below": 21.5 })).unwrap();
    assert_eq!((s.alarms()[1].0.limit, verdicts(&s)[1].clone()), (21.5, vec![Some("crossed"), Some("clear")]));
    s.run("measure.setThreshold", &json!({ "index": 1, "on": "frsi", "below": 0.6 })).unwrap();
    for p in [json!({ "below": 1, "on": "kelvin" }), json!({ "below": 1, "on": 3 }), json!({ "below": 1, "on": ["frsi"] })] {
        assert!(s.run("measure.addThreshold", &p).is_err(), "{p}");
    }
    assert_eq!(s.alarms().len(), 2);

    // Exported and saved with `on`; one on the temperature without it.
    s.run("measure.addThreshold", &json!({ "name": "Hot", "above": 60 })).unwrap();
    let export: Value = serde_json::from_slice(&s.measurements_bytes(StatsFormat::Json).unwrap()).unwrap();
    assert_eq!(export["thresholds"][0]["on"], "insideDifference");
    assert_eq!(export["thresholds"][1]["on"], "frsi");
    assert!(export["thresholds"][2].get("on").is_none());
    s.run("analysis.save", &Value::Null).unwrap();
    let again = opened(&file);
    assert_eq!(again.alarms(), s.alarms());

    // The outside air removed: the fRsi alarm has no climate, is kept, and checks again once it is given.
    s.run("climate.set", &json!({ "air": 30, "humidity": 50, "outside": null })).unwrap();
    assert_eq!(verdicts(&s)[1], [Some("no climate"), Some("no climate")]);
    assert_eq!(verdicts(&s)[0], [Some("crossed"), Some("clear")], "the difference needs only the inside air");
    let e = s.run("measure.setThreshold", &json!({ "index": 0, "on": "frsi" })).unwrap_err();
    assert!(e.contains("needs the outside air"), "{e}");
    s.run("climate.clear", &Value::Null).unwrap();
    assert_eq!(verdicts(&s)[0], [Some("no climate"), Some("no climate")]);
    assert_eq!(verdicts(&s)[2], [Some("clear"), Some("clear")]);
    let e = s.run("measure.setThreshold", &json!({ "index": 2, "on": "insideDifference" })).unwrap_err();
    assert!(e.contains("needs the inside climate"), "{e}");
    s.run("climate.set", &json!({ "air": 30, "humidity": 50, "outside": 10 })).unwrap();
    assert_eq!(verdicts(&s)[1], [Some("crossed"), Some("clear")]);
    // A limit moved keeps its place as a verdict reads it, even where a billionth would move it: 0 °C is fRsi 1/3 with
    // 30 °C inside and -15 °C outside, and 0.333333333 lies 1.5e-8 K below it.
    s.run("climate.set", &json!({ "air": 30, "humidity": 50, "outside": -15 })).unwrap();
    s.run("measure.setThreshold", &json!({ "index": 2, "on": "temperature", "above": 0 })).unwrap();
    s.run("measure.setThreshold", &json!({ "index": 2, "on": "frsi" })).unwrap();
    let limit = s.alarms()[2].0.limit;
    assert!((limit - 1.0 / 3.0).abs() < 1e-12 && limit != 0.333_333_333, "{limit}");
    let at = s.alarms()[2].0.limit_temperature_c(s.building().as_ref()).unwrap();
    assert!(at as f32 >= 0.0, "{at}");
}

#[test]
fn an_alarm_reads_with_its_limit_in_the_unit_shown() {
    use planck_engine::thresholds::{limit_text, rule_shown, rule_text};
    use planck_thermogram::Unit;
    use planck_thermogram::difference::Stat;
    use planck_thermogram::threshold::{On, Threshold, When};
    let t = |on: On, limit: f64| Threshold { name: "T1".into(), when: When::Below, limit, of: Stat::Min, only: None, on };
    assert_eq!(rule_shown(&t(On::Temperature, 5.0), Unit::Fahrenheit), "min below 41.0 °F");
    assert_eq!(rule_shown(&t(On::Frsi, 0.7), Unit::Fahrenheit), "fRsi of min below 0.7");
    // A difference is a span: kelvin in °C and K, °F in °F.
    assert_eq!(rule_shown(&t(On::InsideDifference, -5.0), Unit::Celsius), "min − inside air below -5.0 K");
    assert_eq!(limit_text(&t(On::InsideDifference, -5.0), Unit::Kelvin), "-5.0 K");
    assert_eq!(limit_text(&t(On::InsideDifference, -5.0), Unit::Fahrenheit), "-9.0 °F");
    assert_eq!(rule_text(&t(On::InsideDifference, -5.0)), "min − inside air below -5 K");
    assert_eq!(rule_text(&t(On::Frsi, 0.7)), "fRsi of min below 0.7");
    assert_eq!(rule_text(&t(On::Temperature, 5.0)), "min below 5 °C");
}
