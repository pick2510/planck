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
    assert_eq!(s.run("measure.addThreshold", &json!({ "above": 24 })).unwrap(), "Added the alarm T1 (max above 24)");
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
    assert_eq!((t.name.as_str(), t.when.id(), t.limit_c, t.of.id(), t.only.clone()), ("Warm", "below", 30.0, "mean", None));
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
