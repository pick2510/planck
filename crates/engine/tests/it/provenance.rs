//! Where a measurement's parameters come from: the file's, changed in planck, or its local ones, and the
//! measurements whose local parameters part of it is read with.

use std::path::{Path, PathBuf};

use planck_engine::provenance::{Parameter, Source, text};
use planck_engine::stats::StatsFormat;
use planck_thermogram::Unit;
use serde_json::{Value, json};

use super::{fixture, opened, temp_dir, tiff};

/// A radiometric file made here, warming from 20 °C to 60 °C, with an atmosphere model.
fn file(dir: &Path, name: &str) -> PathBuf {
    let mut b = fixture::Builder::gradient(40, 30, 20.0, 60.0);
    b.realistic_atmosphere = true;
    let path = dir.join(name);
    std::fs::write(&path, b.jpeg()).unwrap();
    path
}

fn find<'a>(ps: &'a [Parameter], name: &str) -> &'a Parameter {
    ps.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no {name} in {ps:?}"))
}

#[test]
fn each_parameter_says_whether_it_is_the_files_changed_or_local() {
    let dir = temp_dir("provenance-sources");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    let r = s.doc().unwrap().t.metadata.radiometry.unwrap();
    s.run("measure.add", &json!({ "items": [{ "shape": "5,5,10,8", "name": "A" }] })).unwrap();
    // As the file has them.
    let p = s.provenance(0).unwrap();
    let names: Vec<&str> = p.parameters.iter().map(|q| q.name).collect();
    assert_eq!(names, ["emissivity", "distance", "air", "humidity", "reflected", "window"]);
    assert!(p.parameters.iter().all(|q| q.source == Source::File && q.file.is_none()), "{p:?}");
    assert_eq!(text(&p, Unit::Celsius), "Read with the file's parameters");
    assert_eq!(find(&p.parameters, "emissivity").value, r.emissivity);
    // The image's emissivity changed: so said, with the file's.
    s.run("params.set", &json!({ "emissivity": 0.8 })).unwrap();
    let e = find(&s.provenance(0).unwrap().parameters, "emissivity").clone();
    assert_eq!((e.value, e.source, e.file), (0.8, Source::Changed, Some(r.emissivity)));
    // A local reflected temperature: local; the emissivity still the image's, changed.
    s.run("measure.setParameters", &json!({ "name": "A", "reflected": 5 })).unwrap();
    let p = s.provenance(0).unwrap();
    assert_eq!((find(&p.parameters, "reflected").value, find(&p.parameters, "reflected").source), (5.0, Source::Local));
    assert_eq!(find(&p.parameters, "emissivity").source, Source::Changed);
    assert_eq!(find(&p.parameters, "distance").source, Source::File);
    assert!(p.partly_local.is_empty());
    // In words, only what isn't the file's.
    assert_eq!(
        text(&p, Unit::Celsius),
        format!(
            "Read with the file's parameters, except emissivity 0.800 (changed from the file's {:.3}), reflected \
             temperature 5.0 °C (local)",
            r.emissivity
        )
    );
}

#[test]
fn a_measurement_without_local_parameters_names_those_it_is_partly_read_with() {
    let dir = temp_dir("provenance-partly");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run(
        "measure.add",
        &json!({ "items": [
            { "shape": "0,0,40,30", "name": "Wall" },
            { "shape": "5,5,10,8", "name": "Pipe", "parameters": { "emissivity": 0.6 } },
            { "shape": "30,20,5,5", "name": "Corner" },
            { "shape": "8,6,4,4", "name": "Patch", "parameters": { "emissivity": 0.4 } },
        ] }),
    )
    .unwrap();
    assert_eq!(s.provenance(0).unwrap().partly_local, ["Pipe", "Patch"]);
    assert!(s.provenance(2).unwrap().partly_local.is_empty(), "Corner is clear of them");
    // Pipe reads with its own throughout, Patch over it or not.
    assert!(s.provenance(1).unwrap().partly_local.is_empty());
    assert_eq!(find(&s.provenance(1).unwrap().parameters, "emissivity").value, 0.6);
    // Patch covers all of Pipe's pixels it shares; a measurement inside Patch only names Patch.
    s.run("measure.add", &json!({ "items": [{ "shape": "9,7,2,2", "name": "Inner" }] })).unwrap();
    assert_eq!(s.provenance(4).unwrap().partly_local, ["Patch"]);
    assert!(
        text(&s.provenance(4).unwrap(), Unit::Celsius)
            .ends_with("Read with the file's parameters, except where the local parameters of Patch cover it")
    );
}

#[test]
fn the_statistics_saved_tell_where_the_parameters_come_from() {
    let dir = temp_dir("provenance-stats");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run(
        "measure.add",
        &json!({ "items": [
            { "shape": "0,0,40,30", "name": "Wall" },
            { "shape": "5,5,10,8", "name": "Pipe", "parameters": { "emissivity": 0.6 } },
        ] }),
    )
    .unwrap();
    let json: Value = serde_json::from_slice(&s.measurements_bytes(StatsFormat::Json).unwrap()).unwrap();
    let wall = &json["measurements"][0]["readWith"];
    assert_eq!(wall["partlyLocal"], json!(["Pipe"]));
    let pipe = &json["measurements"][1]["readWith"];
    assert!(pipe.get("partlyLocal").is_none());
    let e = pipe["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "emissivity").unwrap();
    assert_eq!((e["value"].as_f64(), e["source"].as_str()), (Some(0.6), Some("local")));
    // The CSV's columns stay as they were.
    let csv = String::from_utf8(s.measurements_bytes(StatsFormat::Csv(planck_thermogram::plain::CsvSeparator::Comma)).unwrap()).unwrap();
    assert!(!csv.lines().next().unwrap().contains("source"), "{csv}");
}

#[test]
fn finished_temperatures_have_no_parameters_to_tell() {
    let dir = temp_dir("provenance-finished");
    let tif = dir.join("t.tiff");
    tiff(&tif, 40, 30, 20.0);
    let mut s = opened(&tif);
    s.run("measure.add", &json!({ "items": [{ "shape": "5,5,10,8" }] })).unwrap();
    assert!(s.provenance(0).is_none());
    let json: Value = serde_json::from_slice(&s.measurements_bytes(StatsFormat::Json).unwrap()).unwrap();
    assert!(json["measurements"][0].get("readWith").is_none());
}

#[test]
fn removing_a_measurement_ahead_keeps_the_names_right() {
    let dir = temp_dir("provenance-removed-ahead");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run(
        "measure.add",
        &json!({ "items": [
            { "shape": "30,20,5,5", "name": "Corner" },
            { "shape": "5,5,10,8", "name": "Pipe", "parameters": { "emissivity": 0.6 } },
            { "shape": "0,0,40,30", "name": "Wall" },
        ] }),
    )
    .unwrap();
    assert_eq!(s.provenance(2).unwrap().partly_local, ["Pipe"]);
    s.run("measure.remove", &json!({ "name": "Corner" })).unwrap();
    assert_eq!(s.provenance(1).unwrap().partly_local, ["Pipe"], "not itself");
}

#[test]
fn a_pixel_tells_whose_local_parameters_read_it() {
    let dir = temp_dir("provenance-pixel");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run(
        "measure.add",
        &json!({ "items": [
            { "shape": "0,0,20,20", "name": "Pipe", "parameters": { "emissivity": 0.6 } },
            { "shape": "10,10,10,10", "name": "Valve", "parameters": { "emissivity": 0.4 } },
        ] }),
    )
    .unwrap();
    assert_eq!(s.local_parameters_at(2, 2).as_deref(), Some("Pipe"));
    assert_eq!(s.local_parameters_at(12, 12).as_deref(), Some("Valve"), "the one listed last where they overlap");
    assert_eq!(s.local_parameters_at(30, 25), None, "the file's");
}

#[test]
fn a_point_past_the_right_edge_has_no_local_parameters() {
    let dir = temp_dir("provenance-past-edge");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run("measure.add", &json!({ "items": [{ "shape": "0,3,5,5", "name": "Pipe", "parameters": { "emissivity": 0.6 } }] })).unwrap();
    let w = s.doc().unwrap().t.width();
    assert_eq!(s.local_parameters_at(1, 3).as_deref(), Some("Pipe"));
    assert_eq!(s.local_parameters_at(w + 1, 2), None, "not the next row's first pixels");
}
