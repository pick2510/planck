//! A measurement's own parameters (`measure.setParameters`): its temperatures read with another emissivity,
//! reflected temperature or distance than the image's.

use std::path::{Path, PathBuf};

use planck_engine::Session;
use planck_engine::clip::CopyWhat;
use planck_engine::stats::StatsFormat;
use serde_json::{Value, json};

use super::{fixture, opened, temp_dir, tiff};

/// A radiometric file made here, warming from 20 °C to 60 °C, with or without an atmosphere model.
fn file(dir: &Path, name: &str, atmosphere: bool) -> PathBuf {
    let mut b = fixture::Builder::gradient(40, 30, 20.0, 60.0);
    b.realistic_atmosphere = atmosphere;
    let path = dir.join(name);
    std::fs::write(&path, b.jpeg()).unwrap();
    path
}

/// A session on `path` with a box `A` and a line `L` (over the same pixels each time).
fn measured(path: &Path) -> Session {
    let mut s = opened(path);
    s.run(
        "measure.add",
        &json!({ "items": [{ "shape": "5,5,10,8", "name": "A" }, { "shape": "2,20;30,20", "name": "L" }, { "shape": "20,10,6,6", "name": "B" }] }),
    )
    .unwrap();
    s
}

/// A reading's numbers bit for bit, so "the same" means exactly that.
fn bits(s: &Session, i: usize) -> Vec<u32> {
    let r = s.readings()[i].0.expect("a reading");
    [r.min, r.max, r.mean, r.median, r.p5, r.p95, r.std_dev].iter().map(|v| v.to_bits()).collect()
}

#[test]
fn a_measurement_with_its_own_parameters_reads_what_the_image_would_with_them() {
    let dir = temp_dir("region-same-as-image");
    let path = file(&dir, "wall.jpg", true);
    let mut s = measured(&path);
    let b_before = bits(&s, 2);
    let msg = s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.6, "reflected": 5, "distance": 3 })).unwrap();
    assert_eq!(msg, "A is read with local emissivity 0.6, reflected 5 °C, distance 3 m");
    let own = (bits(&s, 0), s.histogram(Some(0), 16).unwrap());
    let l_image = s.profile(1).unwrap();
    // The others still read with the image's.
    assert_eq!(bits(&s, 2), b_before, "B unchanged");
    // The line follows the image's too until given its own.
    s.run("measure.setParameters", &json!({ "name": "L", "emissivity": 0.6, "reflected": 5, "distance": 3 })).unwrap();
    let l_with = s.profile(1).unwrap();
    assert_ne!(format!("{l_image:?}"), format!("{l_with:?}"), "the line's own parameters change its profile");

    // The same parameters for the whole image give the same numbers.
    let mut whole = measured(&path);
    whole.run("params.set", &json!({ "emissivity": 0.6, "reflected": 5, "distance": 3 })).unwrap();
    assert_eq!(own.0, bits(&whole, 0));
    assert_eq!(*own.1, *whole.histogram(Some(0), 16).unwrap());
    assert_eq!(format!("{l_with:?}"), format!("{:?}", whole.profile(1).unwrap()));
    assert_ne!(own.0, b_before, "the premise: other parameters, other temperatures");

    // What it doesn't give follows the image's, also when that changes later.
    s.run("measure.setParameters", &json!({ "name": "A", "reflected": null, "distance": null })).unwrap();
    s.run("params.set", &json!({ "reflected": 5, "distance": 3 })).unwrap();
    assert_eq!(bits(&s, 0), own.0);
    // Back to the image's: as B, read with the image's all along.
    assert_eq!(s.run("measure.clearParameters", &json!({ "name": "A" })).unwrap(), "A is read with the image's parameters");
    assert!(s.doc().unwrap().measurements[0].parameters.is_none());
    let mut image = measured(&path);
    image.run("params.set", &json!({ "reflected": 5, "distance": 3 })).unwrap();
    assert_eq!(bits(&s, 0), bits(&image, 0));
}

#[test]
fn uncertainties_are_propagated_with_the_measurements_own_parameters() {
    let dir = temp_dir("region-uncertainty");
    let path = file(&dir, "wall.jpg", true);
    let u = json!({ "emissivity": 0.02, "reflected": 2 });
    let mut s = measured(&path);
    s.run("params.uncertainty", &u).unwrap();
    s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.5 })).unwrap();
    let mut whole = measured(&path);
    whole.run("params.uncertainty", &u).unwrap();
    whole.run("params.set", &json!({ "emissivity": 0.5 })).unwrap();
    let own = s.reading_uncertainty(0).expect("an uncertainty");
    assert_eq!(format!("{own:?}"), format!("{:?}", whole.reading_uncertainty(0).unwrap()));
    // A lower emissivity: a larger uncertainty than the image's (0.95) gives B.
    let mut image = measured(&path);
    image.run("params.uncertainty", &u).unwrap();
    assert!(own.mean.combined_k > image.reading_uncertainty(0).unwrap().mean.combined_k);
}

#[test]
fn what_cant_be_a_measurements_parameters_is_refused_and_changes_nothing() {
    let dir = temp_dir("region-refused");
    let mut s = measured(&file(&dir, "flat.jpg", false));
    let before = format!("{:?}", s.doc().unwrap().measurements);
    for (args, why) in [
        (json!({ "name": "A", "emissivity": 0 }), "emissivity 0 is outside 0.01..1"),
        (json!({ "name": "A", "emissivity": 1.5 }), "emissivity 1.5 is outside 0.01..1"),
        (json!({ "name": "A", "reflected": -300 }), "-300 °C is not above absolute zero"),
        (json!({ "name": "A", "distance": -1 }), "distance -1 is negative"),
        (json!({ "name": "A", "distance": 2 }), "this file has no atmosphere model: a distance would change nothing"),
        (json!({ "name": "A", "emissivity": "high" }), "emissivity: a number, not \"high\""),
        (json!({ "name": "A" }), "give emissivity, reflected or distance"),
        (json!({ "name": "Nope", "emissivity": 0.5 }), ""),
    ] {
        let e = s.run("measure.setParameters", &args).unwrap_err();
        assert!(e.contains(why), "{args}: {e}");
        assert_eq!(format!("{:?}", s.doc().unwrap().measurements), before, "{args}");
    }
    // A file of finished temperatures can't be read with other parameters.
    let tif = dir.join("plain.tif");
    tiff(&tif, 20, 10, 20.0);
    let mut plain = opened(&tif);
    plain.run("measure.add", &json!({ "items": [{ "shape": "2,2,4,4", "name": "A" }] })).unwrap();
    assert!(plain.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.5 })).is_err());
}

#[test]
fn a_saved_analysis_keeps_a_measurements_own_parameters() {
    let dir = temp_dir("region-analysis");
    let path = file(&dir, "wall.jpg", true);
    let mut s = measured(&path);
    s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.6, "reflected": 5 })).unwrap();
    let a = bits(&s, 0);
    let saved = s.analysis_json().unwrap();
    assert_eq!(saved["measurements"][0]["parameters"], json!({ "emissivity": 0.6, "reflected": 5.0 }));
    assert!(saved["measurements"][2].get("parameters").is_none(), "only where there are some: {}", saved["measurements"][2]);
    s.save_analysis(None, true).unwrap();

    let mut again = opened(&path);
    assert_eq!(bits(&again, 0), a);
    assert_eq!(again.doc().unwrap().measurements[0].parameters, s.doc().unwrap().measurements[0].parameters);
    assert!(!again.unsaved());
    // Changing them is a change to the analysis.
    again.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.7 })).unwrap();
    assert!(again.unsaved());

    // Refused as measure.setParameters refuses them, with nothing applied.
    let with = |p: Value| {
        let mut v = saved.clone();
        v["measurements"][0]["parameters"] = p;
        v.to_string()
    };
    for (p, why) in [
        (json!({ "emissivity": 2 }), "emissivity 2 is outside 0.01..1"),
        (json!({ "emissivity": "x" }), "parameters: numbers only"),
        (json!({ "air": 20 }), "air"),
        (json!([0.5]), "parameters"),
    ] {
        let mut fresh = opened(&path);
        let e = fresh.apply_analysis(&with(p.clone())).unwrap_err();
        assert!(e.contains(why), "{p}: {e}");
    }
    // A file of finished temperatures refuses them.
    let tif = dir.join("plain.tif");
    tiff(&tif, 40, 30, 20.0);
    let mut plain = opened(&tif);
    let mut v = saved.clone();
    v["parameters"] = Value::Null;
    v["alignment"] = Value::Null;
    v["file"] = plain.analysis_json().unwrap()["file"].clone();
    let e = plain.apply_analysis(&v.to_string()).unwrap_err();
    assert!(e.contains("finished temperatures"), "{e}");
}

#[test]
fn the_statistics_saved_tell_a_measurements_own_parameters() {
    let dir = temp_dir("region-stats");
    let mut s = measured(&file(&dir, "wall.jpg", true));
    let plain_csv = String::from_utf8(s.measurements_bytes(StatsFormat::Csv(planck_thermogram::plain::CsvSeparator::Comma)).unwrap()).unwrap();
    assert!(!plain_csv.contains("local_"), "no columns while none has any");
    s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.6 })).unwrap();
    let csv = String::from_utf8(s.measurements_bytes(StatsFormat::Csv(planck_thermogram::plain::CsvSeparator::Comma)).unwrap()).unwrap();
    let rows: Vec<&str> = csv.lines().collect();
    assert!(rows[0].ends_with(",local_emissivity,local_reflected_celsius,local_distance_m"), "{}", rows[0]);
    assert!(rows[1].starts_with("A,") && rows[1].ends_with(",0.6,,"), "{}", rows[1]);
    assert!(rows[3].ends_with(",,,"), "{}", rows[3]);
    let json: Value = serde_json::from_slice(&s.measurements_bytes(StatsFormat::Json).unwrap()).unwrap();
    assert_eq!(json["measurements"][0]["parameters"], json!({ "emissivity": 0.6 }));
    assert!(json["measurements"][2].get("parameters").is_none());
    let a = s.readings()[0].0.unwrap();
    assert_eq!(json["measurements"][0]["mean"].as_f64().unwrap() as f32, a.mean, "the reading with its own");
}

#[test]
fn copies_pastes_differences_and_the_unsaved_state_follow_a_measurements_own_parameters() {
    let dir = temp_dir("region-clipboard");
    let path = file(&dir, "wall.jpg", true);
    let mut s = measured(&path);
    s.save_analysis(None, true).unwrap();
    s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.6 })).unwrap();
    assert!(s.unsaved());
    let a = s.readings()[0].0.unwrap();

    // Copied readings are the ones shown: read with its own.
    let copied = s.copy_text(CopyWhat::Readings(Some(0))).unwrap();
    let row = copied.lines().nth(1).unwrap();
    assert!(row.contains(&format!("\t{:.1}\t", a.max)), "{row}");

    // Differences take its own reading.
    s.run("measure.addDifference", &json!({ "a": "A", "ofA": "mean", "b": "B", "ofB": "mean" })).unwrap();
    let b = s.readings()[2].0.unwrap();
    assert_eq!(s.differences()[0].1, Some(a.mean - b.mean));

    // Copied and pasted onto another file: its own go with it.
    let measurements = s.copy_text(CopyWhat::Measurements(Some(0))).unwrap();
    assert!(measurements.contains("\"parameters\":{\"emissivity\":0.6}"), "{measurements}");
    let other = file(&dir, "other.jpg", true);
    let mut t = opened(&other);
    t.paste_text(&measurements).unwrap();
    assert_eq!(t.doc().unwrap().measurements[0].parameters.unwrap().emissivity, Some(0.6));
    assert_eq!(t.readings()[0].0.unwrap().mean.to_bits(), a.mean.to_bits(), "the same pixels, read alike");
    // Pasted again where it already is: nothing added, as for one without parameters.
    assert_eq!(t.paste_text(&measurements).unwrap(), "Nothing pasted: the measurement is already here");
    assert_eq!(t.doc().unwrap().measurements.len(), 1);
    // A value out of range is refused whatever the file, and nothing is added.
    let e = t.run("measure.add", &json!({ "items": [{ "shape": "20,10,6,6", "parameters": { "emissivity": 5 } }] })).unwrap_err();
    assert_eq!(e, "emissivity 5 is outside 0.01..1");
    assert_eq!(t.doc().unwrap().measurements.len(), 1);
    // Onto a file that can't take them: the measurement, read with the image's, and why.
    let tif = dir.join("plain.tif");
    tiff(&tif, 40, 30, 20.0);
    let mut plain = opened(&tif);
    let msg = plain.paste_text(&measurements).unwrap();
    assert!(msg.contains("A is read with the image's parameters (local parameters need a radiometric file"), "{msg}");
    assert!(plain.doc().unwrap().measurements[0].parameters.is_none());
    // A distance onto a file without an atmosphere model: likewise.
    let flat = file(&dir, "flat.jpg", false);
    let mut f = opened(&flat);
    let msg = f
        .run("measure.add", &json!({ "items": [{ "shape": "5,5,10,8", "name": "P", "parameters": { "distance": 3, "emissivity": 0.5 } }] }))
        .unwrap();
    assert!(msg.contains("P is read with the image's parameters (this file has no atmosphere model"), "{msg}");
    assert!(
        f.run("measure.add", &json!({ "items": [{ "shape": "5,5,2,2", "parameters": { "air": 3 } }] })).unwrap_err().contains("unknown parameter")
    );

    // Back to the image's: as saved again.
    s.run("measure.removeDifference", &json!({ "index": 0 })).unwrap();
    s.run("measure.clearParameters", &json!({ "name": "A" })).unwrap();
    assert!(!s.unsaved(), "as saved");
}

#[test]
fn own_parameters_that_give_no_temperature_are_taken_and_said() {
    let dir = temp_dir("region-none");
    let mut s = measured(&file(&dir, "wall.jpg", true));
    // So low an emissivity at such a distance that hardly any of the object's radiation is left.
    let msg = s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.01, "distance": 1e7 })).unwrap();
    assert!(msg.contains("(no temperatures: "), "{msg}");
    assert!(s.readings()[0].0.is_none());
    assert!(s.readings()[2].0.is_some(), "the others still read");
    // Said as well when added or pasted with them.
    let item = json!({ "items": [{ "shape": [1, 1], "name": "Far", "parameters": { "emissivity": 0.01, "distance": 1e7 } }] });
    let msg = s.run("measure.add", &item).unwrap();
    assert!(msg.contains("Far is read with local") && msg.contains("(no temperatures: "), "{msg}");
    assert!(s.readings().last().unwrap().0.is_none(), "Far reads nothing");
    let fine = json!({ "items": [{ "shape": [3, 1], "name": "Near", "parameters": { "emissivity": 0.8 } }] });
    let msg = s.run("measure.add", &fine).unwrap();
    assert!(!msg.contains("read with local"), "nothing to warn of: {msg}");
    let item = json!({ "cmd": "measure.add", "params": { "items": [{ "shape": [2, 1], "name": "Farther", "parameters": { "emissivity": 0.01, "distance": 1e7 } }] } });
    let msg = s.paste_text(&item.to_string()).unwrap();
    assert!(msg.contains("(no temperatures: "), "{msg}");
}

#[test]
fn a_formula_reads_a_measurements_own_parameters() {
    let dir = temp_dir("region-formula");
    let mut s = measured(&file(&dir, "wall.jpg", true));
    s.run("measure.addFormula", &json!({ "name": "Spread", "formula": "A - B" })).unwrap();
    let image = s.formulas()[0].value.unwrap();
    s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.5 })).unwrap();
    let own = s.formulas()[0].value.unwrap();
    // A plain name is its maximum: A's with its own less B's with the image's.
    let (a, b) = (s.readings()[0].0.unwrap(), s.readings()[2].0.unwrap());
    assert!((own - (f64::from(a.max) - f64::from(b.max))).abs() < 1e-4, "{own} from {} and {}", a.max, b.max);
    assert!(own > image, "a lower emissivity: a warmer A");
}

/// More measurements with parameters of their own than are kept recomputed: each still reads what it would alone.
#[test]
fn many_measurements_with_their_own_parameters_each_read_with_theirs() {
    let dir = temp_dir("region-many");
    let path = file(&dir, "wall.jpg", true);
    let mut s = opened(&path);
    // 18 sets, more than are kept recomputed, each shared by two measurements.
    let n = 36;
    let e = |i: u32| 0.5 + 0.02 * f64::from(i / 2);
    let u = json!({ "emissivity": 0.02 });
    s.run("params.uncertainty", &u).unwrap();
    let items: Vec<Value> =
        (0..n).map(|i| json!({ "shape": format!("{},{},3,3", 2 + i, 5), "name": format!("R{i}"), "parameters": { "emissivity": e(i) } })).collect();
    s.run("measure.add", &json!({ "items": items })).unwrap();
    let all = s.readings();
    for i in 0..n {
        let mut alone = opened(&path);
        alone.run("params.uncertainty", &u).unwrap();
        alone.run("measure.add", &json!({ "items": [{ "shape": format!("{},{},3,3", 2 + i, 5) }] })).unwrap();
        alone.run("params.set", &json!({ "emissivity": e(i) })).unwrap();
        let usize_i = usize::try_from(i).unwrap();
        assert_eq!(format!("{:?}", all[usize_i]), format!("{:?}", alone.readings()[0]), "R{i}: reading and uncertainty");
    }
}

/// A pasted measurement in the place of one here but with parameters it can't have is refused, not left out.
#[test]
fn a_pasted_repeat_with_bad_parameters_is_refused() {
    let dir = temp_dir("region-paste-bad");
    let mut s = measured(&file(&dir, "wall.jpg", true));
    let before = s.doc().unwrap().measurements.len();
    let text = json!({ "cmd": "measure.add", "params": { "items": [{ "shape": [3, 4], "name": "New" }, { "shape": "5,5,10,8", "parameters": { "emissivity": 5 } }] } });
    let e = s.paste_text(&text.to_string()).unwrap_err();
    assert!(e.contains("emissivity"), "{e}");
    assert_eq!(s.doc().unwrap().measurements.len(), before, "nothing added");
}

/// A measurement's own uncertainties are exported even where the image's can't be propagated.
#[test]
fn an_export_keeps_a_measurements_own_uncertainty() {
    let dir = temp_dir("region-export-u");
    let mut s = measured(&file(&dir, "wall.jpg", true));
    s.run("params.uncertainty", &json!({ "emissivity": 0.02 })).unwrap();
    s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.9, "distance": 1 })).unwrap();
    // The image seen from so far through so little emissivity that hardly any of its radiation reaches the camera:
    // nothing to propagate to, while A, close and bright, still has.
    s.run("params.set", &json!({ "emissivity": 0.01, "distance": 100000, "humidity": 100, "air": 50 })).unwrap();
    assert!(s.doc().unwrap().propagation.is_none(), "the premise: the image's can't be propagated");
    assert!(s.reading_uncertainty(0).is_some(), "the premise: A's own can");
    let v: Value = serde_json::from_slice(&s.measurements_bytes(StatsFormat::Json).unwrap()).unwrap();
    assert!(v["measurements"][0]["uncertainty"]["mean"].is_number(), "{}", v["measurements"][0]);
    assert!(v["measurements"][2]["uncertainty"].is_null());
}

/// Parameters that pass every check yet leave nothing of the object's radiation to read (a faint object before a hot
/// reflection): said when set, and when an analysis giving them is applied.
#[test]
fn own_parameters_that_leave_nothing_to_read_are_said_when_set_and_applied() {
    let dir = temp_dir("region-nothing");
    let path = file(&dir, "wall.jpg", true);
    let mut s = measured(&path);
    let msg = s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.01, "reflected": 1000 })).unwrap();
    assert!(s.readings()[0].0.is_none(), "the premise: nothing to read");
    assert!(msg.contains("(no temperatures: none of its pixels gives a temperature"), "{msg}");
    // Added with them: said too.
    let item = json!({ "items": [{ "shape": [1, 1], "name": "Faint", "parameters": { "emissivity": 0.01, "reflected": 1000 } }] });
    let msg = s.run("measure.add", &item).unwrap();
    assert!(msg.contains("Faint is read with local") && msg.contains("none of its pixels"), "{msg}");
    s.save_analysis(None, true).unwrap();
    let mut again = opened(&path);
    let msg = again.apply_analysis_file(&planck_engine::analysis::sidecar_path(&path)).unwrap();
    assert!(msg.contains("no temperatures with their local parameters: A, Faint)"), "{msg}");
    // Usable ones: nothing said.
    again.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.6, "reflected": 5 })).unwrap();
    again.run("measure.clearParameters", &json!({ "name": "Faint" })).unwrap();
    again.save_analysis(None, true).unwrap();
    let msg = opened(&path).apply_analysis_file(&planck_engine::analysis::sidecar_path(&path)).unwrap();
    assert!(!msg.contains("no temperatures"), "{msg}");
}

/// An alarm reads a measurement as it is read, with its own parameters, and allows for its uncertainty.
#[test]
fn an_alarm_checks_a_measurements_own_reading_and_its_uncertainty() {
    let dir = temp_dir("region-alarm");
    let mut s = measured(&file(&dir, "wall.jpg", true));
    let max = f64::from(s.readings()[0].0.unwrap().max);
    // Just under A's maximum: crossed; just over: clear.
    s.run("measure.addThreshold", &json!({ "above": max - 0.01, "only": ["A"] })).unwrap();
    s.run("measure.addThreshold", &json!({ "above": max + 0.5, "only": ["A"] })).unwrap();
    let says = |s: &Session| s.alarms().iter().map(|(_, v)| v[0].map(|v| v.id())).collect::<Vec<_>>();
    assert_eq!(says(&s), [Some("crossed"), Some("clear")]);
    // A's own, lower emissivity reads it warmer: past both.
    s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.5 })).unwrap();
    assert_eq!(says(&s), [Some("crossed"), Some("crossed")]);
    s.run("measure.clearParameters", &json!({ "name": "A" })).unwrap();
    // With the emissivity uncertain, a limit 0.01 K from the reading can't be told apart from it.
    s.run("params.uncertainty", &json!({ "emissivity": 0.005 })).unwrap();
    let u = s.readings()[0].1.as_ref().unwrap().max.combined_k;
    assert!(u > 0.01 && 2.0 * u < 0.5, "the premise: {u}");
    assert_eq!(says(&s), [Some("undecided"), Some("clear")]);
    let export: Value = serde_json::from_slice(&s.measurements_bytes(planck_engine::stats::StatsFormat::Json).unwrap()).unwrap();
    assert_eq!(export["thresholds"][0]["verdicts"][0], "undecided");
    // Parameters that move the uncertainty past its range (an emissivity of 0.5 ± 0.6 leaves 0 to 1 both ways): the
    // uncertainties are refused for this file, and the readings' unknown, so no longer decided.
    s.run("params.uncertainty", &json!({ "emissivity": 0.6 })).unwrap();
    s.run("params.set", &json!({ "emissivity": 0.5 })).unwrap();
    assert!(s.doc().unwrap().propagation.is_none() && s.doc().unwrap().uncertainty_problem.is_some(), "the premise");
    s.run("measure.setThreshold", &json!({ "index": 1, "above": 1000 })).unwrap();
    assert_eq!(says(&s), [Some("undecided"), Some("undecided")]);
}
