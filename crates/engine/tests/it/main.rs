//! The engine: the command registry and what the commands do to a session.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use planck_engine::{FitStatus, ParamsChange, Session, commands};
use planck_thermogram::compose::Mode;
use planck_thermogram::measure::Shape;
use planck_thermogram::uncertainty::Uncertainties;
use planck_thermogram::{SourceFormat, Thermogram, Unit, plain};
use serde_json::{Value, json};

mod alarms;
mod analysis;
mod climate;
mod comparison;
mod emissivity;
mod masks;
mod picture;
mod project;
mod provenance;
mod region;
mod report;
mod sensors;
mod size;
mod stitching;
// The synthetic radiometric files the reading crate's tests build.
#[allow(dead_code, reason = "shared with the reading crate's tests, which use more of it")]
#[path = "../../../thermogram/tests/it/fixture.rs"]
mod fixture;

/// A folder of its own per test.
/// Removes a test's folder when the test ends, passed or failed.
struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        // Permissions a test took away come back first, so everything can be removed.
        #[cfg(unix)]
        for e in walk(&self.0) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&e, std::fs::Permissions::from_mode(0o700));
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every folder and file under `dir` (not following links), folders first.
#[cfg(unix)]
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![dir.to_path_buf()];
    let mut i = 0;
    while let Some(d) = out.get(i).cloned() {
        i += 1;
        if std::fs::symlink_metadata(&d).is_ok_and(|m| m.is_dir()) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
            out.extend(std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()));
        }
    }
    out
}

fn temp_dir(name: &str) -> PathBuf {
    // Under WASI (cargo xtask web-parity) there is no temporary folder or process id: the runner names a folder,
    // one per run (it wipes it first and runs one test program at a time).
    let (base, id) = match std::env::var_os("PLANCK_TEST_TMP") {
        Some(base) => (PathBuf::from(base), 0),
        None => (std::env::temp_dir(), std::process::id()),
    };
    let dir = base.join(format!("planck-engine-{id}-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A plain °C TIFF, warming from left to right.
fn tiff(path: &Path, w: usize, h: usize, base: f32) {
    let celsius = (0..w * h).map(|i| base + (i % w) as f32).collect();
    plain::write_tiff(&Thermogram::new(w, h, celsius, SourceFormat::Tiff).unwrap(), path).unwrap();
}

/// One of the published sample files: radiometric, with a photo and its alignment.
fn flir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testfiles/flir_c2.jpg")
}

fn opened(path: &Path) -> Session {
    let mut s = Session::default();
    s.open(path, true).unwrap();
    s
}

fn labels(s: &Session) -> Vec<String> {
    s.doc().unwrap().measurements.iter().map(|m| m.display_label()).collect()
}

/// Polls until background work ends.
fn settle(s: &mut Session) {
    let start = Instant::now();
    while s.poll() {
        assert!(start.elapsed() < Duration::from_secs(60), "background work did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn every_command_is_described_and_takes_what_it_says() {
    let all = commands();
    for (i, c) in all.iter().enumerate() {
        assert!(!all.iter().skip(i + 1).any(|o| o.id == c.id), "{} twice", c.id);
        assert!(c.id.contains('.') && !c.label.is_empty() && c.location.contains(" › "), "{}", c.id);
        for k in c.keys {
            assert!(c.params.contains(k), "{}: {k} is not described in {:?}", c.id, c.params);
        }
        assert_eq!(c.keys.is_empty(), c.params.is_empty(), "{}", c.id);
    }
}

#[test]
fn without_a_file_commands_refuse_with_a_reason_and_change_nothing() {
    let mut s = Session::default();
    for c in commands() {
        let r = s.run(c.id, &Value::Null);
        if let Some(why) = (c.enabled)(&s) {
            assert_eq!(r, Err(why.to_owned()), "{}", c.id);
            assert!(!why.is_empty());
        }
    }
    assert!(s.doc().is_none());
    assert_eq!(s.run("no.such", &Value::Null), Err("unknown command \"no.such\"".to_owned()));
}

#[test]
fn hostile_parameters_never_panic() {
    let values = [
        json!(null),
        json!(true),
        json!(-1),
        json!(1e308),
        json!(-1e308),
        json!(18446744073709551615u64),
        json!(""),
        json!("\u{202e}x\n"),
        json!("1,2,3"),
        json!("-5,-5,1e30,1e30"),
        json!([]),
        json!([1e38, 1e38]),
        json!([0, 0, -3, 2]),
        json!({"shape": "1,1"}),
        json!([{"shape": [1, 1]}, {"shape": "0,0,999999,2"}, {"name": 5}]),
        json!([[1, 1], [1e30, 2], [3, "x"]]),
        json!([{"shape": [[1, 1], [2, 2], [3, null]]}, {"shape": [[0, 0]]}, {"shape": [[-1e38, 1e38], [1, 1]]}]),
        json!("1,1;2,2;3"),
    ];
    let dir = temp_dir("hostile");
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    // A copy of the sample: commands that save without a path (the analysis) write beside the file.
    let sample = dir.join("flir_c2.jpg");
    std::fs::copy(flir(), &sample).unwrap();
    for open in [file, sample] {
        let mut s = opened(&open);
        let _ = s.update_picture();
        for c in commands() {
            let mut params = vec![json!(null), json!([1]), json!("x")];
            for &k in c.keys {
                params.extend(values.iter().map(|v| json!({ k: v })));
            }
            params.push(Value::Object(c.keys.iter().map(|k| ((*k).to_owned(), json!(0))).collect()));
            for p in params {
                // Never write next to the inputs: paths go to the test folder.
                let p = match p.get("path").and_then(Value::as_str) {
                    Some(path) if !path.is_empty() => json!({ "path": dir.join("out").join(path.replace(['/', '\\'], "_")) }),
                    _ => p,
                };
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.run(c.id, &p)));
                assert!(r.is_ok(), "{} panicked on {p}", c.id);
            }
            let _ = s.update_picture();
        }
        settle(&mut s);
    }
}

#[test]
fn unknown_and_mistyped_parameters_are_refused() {
    let dir = temp_dir("params");
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    assert!(s.run("view.mode", &json!({"mode": "thermal", "colour": 1})).unwrap_err().contains("unknown parameter \"colour\""));
    assert!(s.run("view.mode", &json!({"mode": 3})).is_err());
    assert!(s.run("view.mode", &json!([1])).is_err());
    assert!(s.run("view.edges", &json!({"percent": 150})).is_err());
    assert_eq!(s.view().edges, 0.0);
}

#[test]
fn modes_need_what_they_show() {
    let dir = temp_dir("modes");
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    for mode in ["overlay", "visible"] {
        assert!(s.run("view.mode", &json!({ "mode": mode })).is_err(), "{mode} without a photo");
        assert_eq!(s.view().mode, Mode::Thermal);
    }
    let mut s = opened(&flir());
    for mode in Mode::ALL {
        s.set_mode(mode).unwrap();
        assert_eq!(s.view().mode, mode);
        assert_eq!(s.update_picture(), Ok(true), "{mode:?} composes");
        assert_eq!(s.update_picture(), Ok(false), "and stays until something changes");
    }
    // A file without a photo brings the view back to Thermal.
    s.open(&file, false).unwrap();
    assert_eq!(s.view().mode, Mode::Thermal);
}

#[test]
fn the_range_follows_the_image_until_set_by_hand() {
    let dir = temp_dir("range");
    let (a, b) = (dir.join("a.tiff"), dir.join("b.tiff"));
    tiff(&a, 8, 6, 20.0);
    tiff(&b, 8, 6, 50.0);
    let mut s = opened(&a);
    assert_eq!(s.view().range, (20.0, 27.0));
    assert!(s.run("range.set", &json!({"low": 5, "high": 5})).is_err(), "empty");
    s.run("range.set", &json!({"low": 30, "high": 10})).unwrap();
    assert_eq!(s.view().range, (30.0, 10.0), "inverted is allowed");
    s.run("range.set", &json!({"low": 0, "high": 100})).unwrap();
    s.open(&b, false).unwrap();
    assert_eq!(s.view().range, (0.0, 100.0), "kept when set by hand");
    s.run("range.fit", &Value::Null).unwrap();
    assert_eq!(s.view().range, (50.0, 57.0));
    s.open(&a, false).unwrap();
    assert_eq!(s.view().range, (20.0, 27.0), "follows each file again");
}

#[test]
fn measurements_are_added_named_renamed_moved_and_removed() {
    let dir = temp_dir("measure");
    let file = dir.join("a.tiff");
    tiff(&file, 20, 10, 20.0);
    let mut s = opened(&file);
    let add = |s: &mut Session, items: Value| s.run("measure.add", &json!({ "items": items }));
    // Named ones get their names before unnamed ones are numbered, whatever the order given.
    add(&mut s, json!([{"shape": "1,1"}, {"shape": [2, 2], "name": "Sp1"}, {"shape": "0,0,4,4"}])).unwrap();
    assert_eq!(labels(&s), ["Sp2", "Sp1", "Bx1"]);
    // A name in use, ignoring case, refuses the whole list.
    assert!(add(&mut s, json!([{"shape": "3,3"}, {"shape": "4,4", "name": "sp2"}])).is_err());
    assert_eq!(labels(&s).len(), 3);
    // Outside the image or less than a pixel: refused.
    assert!(add(&mut s, json!([{"shape": "20,1"}])).is_err());
    assert!(add(&mut s, json!([{"shape": "1,1,0.5,0.5"}])).is_err());

    s.run("measure.rename", &json!({"name": "SP2", "to": "Pipe"})).unwrap();
    assert!(s.run("measure.rename", &json!({"index": 0, "to": "bx1"})).is_err(), "another's name");
    assert!(s.run("measure.rename", &json!({"index": 9, "to": "X"})).is_err());
    assert_eq!(labels(&s), ["Pipe", "Sp1", "Bx1"]);

    s.run("measure.setShape", &json!({"name": "bx1", "shape": [5, 5, 3, 2]})).unwrap();
    assert_eq!(s.doc().unwrap().measurements[2].shape, Shape::Area { x: 5.0, y: 5.0, w: 3.0, h: 2.0 });
    assert!(s.run("measure.setShape", &json!({"index": 0, "shape": "1,1,2,2"})).is_err(), "a spot stays a spot");

    s.run("measure.remove", &json!({"name": "pipe"})).unwrap();
    assert_eq!(labels(&s), ["Sp1", "Bx1"]);
    // A file's measurements are a working copy: opening it again brings back the file's own.
    s.open(&file, false).unwrap();
    assert!(labels(&s).is_empty());
}

#[test]
fn buttons_add_measurements_in_the_middle_of_what_is_shown() {
    let dir = temp_dir("buttons");
    let file = dir.join("a.tiff");
    tiff(&file, 20, 10, 20.0);
    let mut s = opened(&file);
    // Nothing composed yet: the picture is made first, as a script never draws it.
    s.run("measure.addSpot", &Value::Null).unwrap();
    s.run("measure.addBox", &Value::Null).unwrap();
    let ms = &s.doc().unwrap().measurements;
    assert_eq!(ms[0].shape, Shape::Spot { x: 10.0, y: 5.0 });
    let Shape::Area { x, y, w, h } = ms[1].shape else { panic!("a box") };
    assert!((x + w / 2.0 - 10.0).abs() <= 1.0 && (y + h / 2.0 - 5.0).abs() <= 1.0, "centred");
    assert!((9.0..=11.0).contains(&w) && (4.0..=6.0).contains(&h), "half the size");
    // Not on the photo alone.
    let mut s = opened(&flir());
    s.run("view.mode", &json!({"mode": "visible"})).unwrap();
    assert!(s.run("measure.addSpot", &Value::Null).is_err());
    s.run("view.mode", &json!({"mode": "overlay"})).unwrap();
    s.run("measure.addSpot", &Value::Null).unwrap();
}

#[test]
fn measurements_stay_on_the_image_and_their_number_is_bounded() {
    let dir = temp_dir("bounded");
    let file = dir.join("a.tiff");
    tiff(&file, 20, 10, 20.0);
    let mut s = opened(&file);
    s.run("measure.add", &json!({"items": [{"shape": "1,1"}, {"shape": "0,0,4,4"}]})).unwrap();
    for shape in [json!([1e30, -1e30]), json!([25, 1])] {
        assert!(s.run("measure.setShape", &json!({"index": 0, "shape": shape})).is_err(), "{shape}");
    }
    for shape in [json!([0, 0, 1e30, 1e30]), json!([0, 0, 0.5, 0.5])] {
        assert!(s.run("measure.setShape", &json!({"index": 1, "shape": shape})).is_err(), "{shape}");
    }
    assert!(s.run("measure.setShape", &json!({"index": 1.0, "shape": [2, 2, 3, 3]})).is_ok(), "a whole float is an index");
    assert!(s.run("measure.add", &json!({"items": [{"shape": "1,1", "nmae": "x"}]})).is_err(), "unknown item key");
    // A bounded number: a long list is refused at once, not numbered for minutes.
    let many: Vec<Value> = (0..planck_engine::MAX_MEASUREMENTS).map(|_| json!({"shape": [1, 1]})).collect();
    let start = Instant::now();
    assert!(s.run("measure.add", &json!({ "items": many })).is_err());
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(labels(&s).len(), 2);
}

#[test]
fn ids_round_trip_through_the_commands() {
    use planck_engine::cmd::{mode_id, palette_id, unit_id};
    use planck_thermogram::{Palette, Unit};
    let mut s = opened(&flir());
    for p in Palette::ALL {
        s.run("view.palette", &json!({ "palette": palette_id(p) })).unwrap();
        assert_eq!(s.view().palette, p);
    }
    for u in Unit::ALL {
        s.run("view.unit", &json!({ "unit": unit_id(u) })).unwrap();
        assert_eq!(s.view().unit, u);
    }
    for m in Mode::ALL {
        s.run("view.mode", &json!({ "mode": mode_id(m) })).unwrap();
        assert_eq!(s.view().mode, m);
    }
}

#[cfg(unix)]
#[test]
fn browsing_reads_regular_files_only() {
    let dir = temp_dir("fifo");
    tiff(&dir.join("a.tiff"), 8, 6, 20.0);
    // A pipe named like a thermogram would block a reader forever.
    assert!(std::process::Command::new("mkfifo").arg(dir.join("b.jpg")).status().unwrap().success());
    let mut s = opened(&dir.join("a.tiff"));
    assert_eq!(s.position(), Some((0, 1)));
    s.run("file.next", &Value::Null).unwrap();
    settle(&mut s);
    assert!(s.status.starts_with("Last thermogram"), "{}", s.status);
}

#[test]
fn parameters_recompute_and_reset() {
    let mut s = opened(&flir());
    let before = s.doc().unwrap().stats.unwrap();
    s.run("params.set", &json!({"emissivity": 0.5})).unwrap();
    let lower = s.doc().unwrap().stats.unwrap();
    assert!(lower.max > before.max, "lower emissivity reads warm objects warmer");
    assert_eq!(s.view().range, (lower.min, lower.max), "the range follows");
    assert!(s.run("params.set", &json!({"emissivity": 0})).is_err());
    assert!(s.run("params.set", &json!({"window": 2})).is_err());
    s.run("params.reset", &Value::Null).unwrap();
    assert_eq!(s.doc().unwrap().stats.unwrap(), before);
    assert_eq!(s.set_params(&ParamsChange::default()), Ok(String::new()), "nothing to change");
    // Not for files that hold temperatures.
    let dir = temp_dir("params-plain");
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    s.open(&file, false).unwrap();
    assert!(s.run("params.set", &json!({"emissivity": 0.5})).is_err());
}

#[test]
fn exports_write_new_files_and_never_the_open_one() {
    let dir = temp_dir("export");
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let original = std::fs::read(&file).unwrap();
    let mut s = opened(&file);
    for (id, out) in [
        ("export.render", "r.png"),
        ("export.render", "r.jpg"),
        ("export.temperatures", "t.tiff"),
        ("export.temperatures", "t.png"),
        ("export.temperatures", "t.csv"),
    ] {
        let path = dir.join(out);
        s.run(id, &json!({ "path": path })).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > 0, "{out}");
    }
    let back = Thermogram::open(&dir.join("t.tiff")).unwrap();
    assert_eq!(back.celsius(), s.doc().unwrap().t.celsius());
    for id in ["export.render", "export.temperatures"] {
        assert!(s.run(id, &json!({ "path": file })).unwrap_err().contains("overwrite"), "{id}");
    }
    assert!(s.run("export.temperatures", &json!({"path": dir.join("t.bmp")})).is_err());
    // A chosen format wins over the name.
    s.run("export.temperatures", &json!({"path": dir.join("named"), "format": "tiff"})).unwrap();
    s.run("export.temperatures", &json!({"path": dir.join("x.tiff"), "format": "png16"})).unwrap();
    assert_eq!(Thermogram::open(&dir.join("named")).unwrap().celsius(), back.celsius());
    assert_eq!(Thermogram::open(&dir.join("x.tiff")).unwrap().format, SourceFormat::Png16);
    assert_eq!(std::fs::read(&file).unwrap(), original);
    // Nor over its saved analysis, whatever format is chosen.
    let sidecar = planck_engine::analysis::sidecar_path(&file);
    // Also before it exists.
    assert!(s.refuse_input(&sidecar).unwrap_err().contains("saved analysis"));
    assert!(!sidecar.exists());
    s.run("analysis.save", &json!({})).unwrap();
    let saved = std::fs::read(&sidecar).unwrap();
    for (id, params) in [
        ("export.temperatures", json!({ "path": sidecar, "format": "csv" })),
        ("export.temperatures", json!({ "path": sidecar, "format": "tiff" })),
        ("export.render", json!({ "path": sidecar })),
    ] {
        assert!(s.run(id, &params).unwrap_err().contains("saved analysis"), "{id} {params}");
    }
    assert_eq!(std::fs::read(&sidecar).unwrap(), saved);
    // Nor over another file's, or any spelled otherwise.
    for name in ["other.jpg.planck.json", "X.PLANCK.JSON", "site-visit.json"] {
        let p = dir.join(name);
        assert!(s.run("export.temperatures", &json!({ "path": p, "format": "csv" })).unwrap_err().contains("saved analysis"), "{name}");
        assert!(!p.exists());
    }
    // Nor through a link to one, whether it exists yet or not.
    #[cfg(unix)]
    for (link, target) in [
        ("via.csv", sidecar.clone()),
        ("dangling.csv", dir.join("later.json")),
        ("chain.csv", dir.join("dangling.csv")),
        ("relative.csv", std::path::PathBuf::from("relative.json")),
    ] {
        let link = dir.join(link);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(s.run("export.temperatures", &json!({ "path": link })).unwrap_err().contains("saved analysis"), "{}", link.display());
    }
    assert_eq!(std::fs::read(&sidecar).unwrap(), saved);
    assert!(!dir.join("later.json").exists());
}

#[test]
fn browsing_skips_ordinary_files_and_stops_at_the_ends() {
    let dir = temp_dir("browse");
    tiff(&dir.join("a.tiff"), 8, 6, 20.0);
    std::fs::write(dir.join("b.png"), b"not an image").unwrap();
    tiff(&dir.join("c.tiff"), 8, 6, 30.0);
    let mut s = opened(&dir.join("a.tiff"));
    assert_eq!(s.position(), Some((0, 3)));
    let first = s.generation();
    s.run("file.next", &Value::Null).unwrap();
    settle(&mut s);
    assert!(s.doc().unwrap().path.ends_with("c.tiff"), "{}", s.status);
    assert_eq!(s.status, "Opened c.tiff", "an ordinary file is passed over quietly");
    assert_ne!(s.generation(), first);
    s.run("file.next", &Value::Null).unwrap();
    settle(&mut s);
    assert!(s.status.starts_with("Last thermogram"), "{}", s.status);
    assert!(s.doc().unwrap().path.ends_with("c.tiff"));
    s.run("file.previous", &Value::Null).unwrap();
    settle(&mut s);
    assert!(s.doc().unwrap().path.ends_with("a.tiff"));
}

#[test]
fn the_parallax_fit_runs_when_the_photo_is_used() {
    let mut s = opened(&flir());
    assert!(!s.poll(), "nothing to do in Thermal without edges");
    assert_eq!(s.fit_status(), FitStatus::NotNeeded);
    s.run("view.mode", &json!({"mode": "overlay"})).unwrap();
    s.poll();
    settle(&mut s);
    assert!(matches!(s.fit_status(), FitStatus::Done(_)), "{:?}", s.fit_status());
    // The shift moves the alignment in use and belongs to one file.
    let g = s.geometry().unwrap();
    s.run("align.shift", &json!({"x": 4, "y": -2})).unwrap();
    let moved = s.geometry().unwrap();
    assert_eq!((moved.offset_x - g.offset_x, moved.offset_y - g.offset_y), (4.0, -2.0));
    s.open(&flir(), false).unwrap();
    assert_eq!(s.view().shift, (0.0, 0.0));
}

#[test]
fn settings_survive_broken_files_and_keep_what_they_do_not_know() {
    use planck_engine::Prefs;
    let dir = temp_dir("prefs");
    let _cleanup = Cleanup(dir.clone());
    let path = dir.join("sub").join("prefs.json");
    // Missing, broken, the wrong shape, an unknown theme, too large, a folder: the defaults.
    assert_eq!(Prefs::load(&path), Prefs::default());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    for text in ["{", "[1]", "\"light\"", r#"{"theme": "blue"}"#, r#"{"theme": 1}"#] {
        std::fs::write(&path, text).unwrap();
        assert_eq!(Prefs::load(&path).theme, None, "{text}");
    }
    std::fs::write(&path, format!(r#"{{"theme": "light", "pad": "{}"}}"#, "x".repeat(100_000))).unwrap();
    assert_eq!(Prefs::load(&path).theme, None, "too large");
    assert_eq!(Prefs::load(&dir).theme, None, "a folder");
    // A newer planck's keys are written back as read.
    std::fs::write(&path, r#"{"theme": "dark", "ribbon": {"minimised": true}}"#).unwrap();
    let mut p = Prefs::load(&path);
    assert_eq!(p.theme.as_deref(), Some("dark"));
    p.theme = Some("light".to_owned());
    p.save(&path).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, json!({"theme": "light", "ribbon": {"minimised": true}}));
    assert!(!path.with_extension("json.tmp").exists());
    // The ribbon and inspector choices: kept, and a value of the wrong kind is left as it was.
    std::fs::write(&path, r#"{"ribbonMinimized": true, "inspector": "wide"}"#).unwrap();
    let mut p = Prefs::load(&path);
    assert_eq!((p.ribbon_minimized, p.inspector), (Some(true), None));
    p.save(&path).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, json!({"ribbonMinimized": true, "inspector": "wide"}), "an unrelated save keeps it");
    p.inspector = Some(false);
    p.save(&path).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, json!({"ribbonMinimized": true, "inspector": false}));
    // The folder strip's choice likewise.
    std::fs::write(&path, r#"{"folderStrip": false}"#).unwrap();
    let mut p = Prefs::load(&path);
    assert_eq!(p.strip, Some(false));
    p.strip = Some(true);
    p.save(&path).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, json!({"folderStrip": true}));
    std::fs::write(&path, r#"{"folderStrip": "below"}"#).unwrap();
    assert_eq!(Prefs::load(&path).strip, None);
    // Whether the uncertainty tools are shown likewise (none until chosen: off).
    std::fs::write(&path, "{}").unwrap();
    let mut p = Prefs::load(&path);
    assert_eq!(p.uncertainty, None);
    p.uncertainty = Some(true);
    p.save(&path).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, json!({"uncertainty": true}));
    assert_eq!(Prefs::load(&path).uncertainty, Some(true));
    // The number of colours: kept; one this planck can't show is left as it was.
    std::fs::write(&path, r#"{"colours": 6}"#).unwrap();
    let mut p = Prefs::load(&path);
    assert_eq!(p.colours, Some(6));
    p.colours = Some(0);
    p.save(&path).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, json!({"colours": 0}));
    for bad in ["1", "65", "-2", "2.5", "\"8\""] {
        std::fs::write(&path, format!(r#"{{"colours": {bad}}}"#)).unwrap();
        let p = Prefs::load(&path);
        assert_eq!(p.colours, None, "{bad}");
        p.save(&path).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains(bad), "kept as it was: {bad}");
    }
    // Palette, unit and hidden cards: kept; one this planck doesn't know is left as it was.
    std::fs::write(&path, r#"{"palette": "turbo", "unit": "f", "hiddenCards": ["Camera"]}"#).unwrap();
    let p = Prefs::load(&path);
    assert_eq!((p.palette.as_deref(), p.unit.as_deref(), p.hidden_cards.as_deref()), (Some("turbo"), Some("f"), Some(&["Camera".to_owned()][..])));
    std::fs::write(&path, r#"{"palette": "sepia", "unit": "x", "hiddenCards": [1]}"#).unwrap();
    let mut p = Prefs::load(&path);
    assert_eq!((p.palette.as_deref(), p.unit.as_deref(), p.hidden_cards.as_deref()), (None, None, None));
    p.unit = Some("k".to_owned());
    p.save(&path).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, json!({"palette": "sepia", "unit": "k", "hiddenCards": [1]}));
    // A file too large to read is not overwritten (it may hold a newer planck's settings).
    std::fs::write(&path, format!(r#"{{"theme": "dark", "pad": "{}"}}"#, "x".repeat(100_000))).unwrap();
    let mut big = Prefs::load(&path);
    big.theme = Some("light".to_owned());
    assert!(big.save(&path).is_err());
    assert!(std::fs::metadata(&path).unwrap().len() > 100_000);
    // Saves leave no temporary files, and two at once each write a whole file (one after the other under WASI,
    // which has no threads).
    std::fs::write(&path, r#"{"theme": "dark"}"#).unwrap();
    let write = |path: PathBuf, t: &'static str| {
        move || {
            for _ in 0..50 {
                let mut p = Prefs::load(&path);
                p.theme = Some(t.to_owned());
                p.save(&path).unwrap();
            }
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let writers: Vec<_> = ["light", "dark"].into_iter().map(|t| std::thread::spawn(write(path.clone(), t))).collect();
        for w in writers {
            w.join().unwrap();
        }
    }
    #[cfg(target_arch = "wasm32")]
    for t in ["light", "dark"] {
        write(path.clone(), t)();
    }
    assert!(Prefs::load(&path).theme.is_some());
    let names: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, [std::ffi::OsString::from("prefs.json")]);
    // A link to the settings stays a link; the file it points to changes.
    #[cfg(unix)]
    {
        let real = dir.join("real.json");
        let link = dir.join("link.json");
        std::fs::write(&real, r#"{"theme": "dark"}"#).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let mut p = Prefs::load(&link);
        p.theme = Some("light".to_owned());
        p.save(&link).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(Prefs::load(&real).theme.as_deref(), Some("light"));
    }
    // A dangling link is followed: its target is created and the link kept.
    #[cfg(unix)]
    {
        let target = dir.join("made.json");
        let link = dir.join("dangling.json");
        std::os::unix::fs::symlink("made.json", &link).unwrap();
        let mut p = Prefs::default();
        p.theme = Some("dark".to_owned());
        p.save(&link).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(Prefs::load(&target).theme.as_deref(), Some("dark"));
        // Eight links deep is followed; nine is not.
        let chain = |n: usize, tag: &str| {
            for i in 0..n {
                let next = if i + 1 == n { "made.json".to_owned() } else { format!("{tag}{}.json", i + 1) };
                std::os::unix::fs::symlink(next, dir.join(format!("{tag}{i}.json"))).unwrap();
            }
            dir.join(format!("{tag}0.json"))
        };
        assert!(p.save(&chain(8, "eight")).is_ok());
        assert!(p.save(&chain(9, "nine")).is_err());
        let looped = dir.join("loop.json");
        std::os::unix::fs::symlink("loop.json", &looped).unwrap();
        assert!(p.save(&looped).is_err());
    }
    // What is saved can be read back: readable when it fits, compact when only that fits, never past the limit.
    let near = dir.join("near.json");
    for (pad, compact) in [(65_400, false), (65_505, true)] {
        std::fs::write(&near, format!(r#"{{"theme":"dark","pad":"{}"}}"#, "x".repeat(pad))).unwrap();
        let mut p = Prefs::load(&near);
        assert_eq!(p.theme.as_deref(), Some("dark"));
        p.theme = Some("light".to_owned());
        p.save(&near).unwrap();
        assert_eq!(Prefs::load(&near).theme.as_deref(), Some("light"), "{pad}");
        let text = std::fs::read_to_string(&near).unwrap();
        assert!(text.len() <= 64 * 1024);
        assert_eq!(!text.contains("\n  "), compact, "{pad}");
    }
    std::fs::write(&near, format!(r#"{{"theme":"dark","pad":"{}"}}"#, "x".repeat(65_510))).unwrap();
    let mut p = Prefs::load(&near);
    p.theme = Some("system".to_owned());
    assert!(p.save(&near).is_err(), "would not fit");
    assert_eq!(Prefs::load(&near).theme.as_deref(), Some("dark"), "left as it was");
    // A file that can't be read is not overwritten either (unless running with permission to read anything).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = dir.join("locked.json");
        std::fs::write(&locked, r#"{"theme": "dark", "other": 1}"#).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o200)).unwrap();
        if std::fs::read(&locked).is_err() {
            let mut p = Prefs::load(&locked);
            assert_eq!(p.theme, None);
            p.theme = Some("light".to_owned());
            assert!(p.save(&locked).unwrap_err().contains("not overwritten"));
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(Prefs::load(&locked).theme.as_deref(), Some("dark"));
        }
    }
    // A private file stays private; a folder that can't be looked into is not written over.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let private = dir.join("private.json");
        std::fs::write(&private, r#"{"theme": "dark"}"#).unwrap();
        std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mut p = Prefs::load(&private);
        p.theme = Some("light".to_owned());
        p.save(&private).unwrap();
        assert_eq!(std::fs::metadata(&private).unwrap().permissions().mode() & 0o777, 0o600);
        // A file others may read stays readable to them (the temporary file's privacy is not carried over).
        std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o644)).unwrap();
        p.save(&private).unwrap();
        assert_eq!(std::fs::metadata(&private).unwrap().permissions().mode() & 0o777, 0o644);
        // A new file is private.
        let fresh = dir.join("fresh.json");
        p.save(&fresh).unwrap();
        assert_eq!(std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777, 0o600);
        let shut = dir.join("shut");
        std::fs::create_dir(&shut).unwrap();
        std::fs::write(shut.join("prefs.json"), r#"{"theme": "dark"}"#).unwrap();
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o200)).unwrap();
        // Root may look into any folder: then there is nothing to check.
        if std::fs::metadata(shut.join("prefs.json")).is_err() {
            let mut p = Prefs::load(&shut.join("prefs.json"));
            p.theme = Some("light".to_owned());
            let refused = p.save(&shut.join("prefs.json"));
            std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert!(refused.unwrap_err().contains("not overwritten"));
            assert_eq!(Prefs::load(&shut.join("prefs.json")).theme.as_deref(), Some("dark"));
        } else {
            std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    // Saving creates the folder.
    let fresh = dir.join("new").join("prefs.json");
    let mut p = Prefs::default();
    p.theme = Some("system".to_owned());
    p.save(&fresh).unwrap();
    assert_eq!(Prefs::load(&fresh).theme.as_deref(), Some("system"));
}

/// The bytes of a plain °C TIFF (as a browser hands over a picked file).
fn tiff_bytes(w: usize, h: usize, base: f32) -> Vec<u8> {
    let celsius = (0..w * h).map(|i| base + (i % w) as f32).collect();
    plain::tiff_bytes(&Thermogram::new(w, h, celsius, SourceFormat::Tiff).unwrap()).unwrap()
}

#[test]
fn files_given_as_bytes_browse_like_a_folder() {
    let mut s = Session::default();
    let files = vec![
        ("c.tiff".to_owned(), tiff_bytes(4, 3, 30.0)),
        ("notes.txt".to_owned(), b"not a thermogram".to_vec()),
        ("a.tiff".to_owned(), tiff_bytes(4, 3, 10.0)),
        ("b.jpg".to_owned(), b"\xFF\xD8 an ordinary photo".to_vec()),
    ];
    // The first by name that reads is shown.
    s.open_files(files).unwrap();
    assert_eq!(s.doc().unwrap().path, PathBuf::from("a.tiff"));
    // As in a folder, only names planck opens are listed (the photo is, the notes aren't).
    assert_eq!(s.position(), Some((0, 3)), "first of three");
    // Next passes over what isn't a thermogram, as in a folder; then it is the last.
    s.run("file.next", &Value::Null).unwrap();
    settle(&mut s);
    assert_eq!(s.doc().unwrap().path, PathBuf::from("c.tiff"));
    s.run("file.next", &Value::Null).unwrap();
    settle(&mut s);
    assert_eq!(s.doc().unwrap().path, PathBuf::from("c.tiff"));
    assert!(s.status.starts_with("Last thermogram"), "{}", s.status);
    s.run("file.previous", &Value::Null).unwrap();
    settle(&mut s);
    assert_eq!(s.doc().unwrap().path, PathBuf::from("a.tiff"));
    // Nothing readable: an error naming a file, and the open one stays.
    assert!(s.open_files(vec![("x.tiff".to_owned(), b"no".to_vec())]).unwrap_err().contains("x.tiff"));
    assert!(s.open_files(vec![("x.txt".to_owned(), tiff_bytes(2, 2, 0.0))]).is_err(), "not a name planck opens");
    assert!(s.open_files(Vec::new()).is_err());
    assert_eq!(s.doc().unwrap().path, PathBuf::from("a.tiff"));
    // A name given twice is kept twice, beside one given with the number the second would get.
    let t = || tiff_bytes(4, 3, 10.0);
    let given = [("a.tiff", 10.0), ("a.tiff", 20.0), ("a (2).tiff", 30.0), ("a.tiff", 40.0)];
    s.open_files(given.iter().map(|(n, v)| (n.to_string(), tiff_bytes(4, 3, *v))).collect()).unwrap();
    assert_eq!(s.position(), Some((0, 4)));
    // By name: the file given as "a (2).tiff" keeps its name; the repeats take the numbers after it.
    let mut seen = Vec::new();
    for _ in 0..4 {
        let doc = s.doc().unwrap();
        seen.push((doc.path.to_string_lossy().into_owned(), doc.stats.as_ref().map(|st| st.mean.round()).unwrap_or(f32::NAN)));
        s.run("file.next", &Value::Null).unwrap();
        settle(&mut s);
    }
    // (Each file's temperatures are its value plus the same pattern, so the means differ as the values do.)
    let want = [("a (2).tiff", 30.0), ("a (3).tiff", 20.0), ("a (4).tiff", 40.0), ("a.tiff", 10.0)];
    let offset = seen[0].1 - want[0].1;
    assert_eq!(seen, want.map(|(n, v)| (n.to_owned(), v + offset)));
    // Files that look like thermograms but don't open are read in full only up to the search's limit.
    let broken = |i: usize| (format!("b{i:03}.tiff"), b"II*\0broken".to_vec());
    let mut many: Vec<_> = (0..planck_engine::folder::MAX_FAILED_OPENS + 5).map(broken).collect();
    many.push(("z.tiff".to_owned(), t()));
    let e = s.open_files(many).unwrap_err();
    assert!(e.contains("b000.tiff") && e.contains(&format!("stopped after {}", planck_engine::folder::MAX_FAILED_OPENS)), "{e}");
    // Ordinary images don't count: the thermogram after them opens.
    let mut images: Vec<_> =
        (0..planck_engine::folder::MAX_FAILED_OPENS + 5).map(|i| (format!("p{i:03}.jpg"), b"\xff\xd8 a photo".to_vec())).collect();
    images.push(("z.tiff".to_owned(), t()));
    s.open_files(images).unwrap();
    assert_eq!(s.doc().unwrap().path, PathBuf::from("z.tiff"));
}

#[test]
fn saving_as_bytes_gives_the_bytes_a_file_gets() {
    let dir = temp_dir("bytes");
    let mut s = opened(&flir());
    s.run("view.mode", &json!({"mode": "overlay"})).unwrap();
    settle(&mut s);
    s.export_render(&dir.join("r.png")).unwrap();
    s.export_render(&dir.join("r.jpg")).unwrap();
    s.export_temperatures(&dir.join("t.tiff"), None).unwrap();
    s.export_temperatures(&dir.join("t.png"), None).unwrap();
    s.export_temperatures(&dir.join("t.csv"), None).unwrap();
    let file = |n: &str| std::fs::read(dir.join(n)).unwrap();
    use planck_engine::TemperatureFormat;
    use planck_thermogram::palette::RenderFormat;
    assert_eq!(s.render_bytes(RenderFormat::Png).unwrap(), file("r.png"));
    assert_eq!(s.render_bytes(RenderFormat::Jpeg).unwrap(), file("r.jpg"));
    assert_eq!(s.temperatures_bytes(TemperatureFormat::Tiff).unwrap(), file("t.tiff"));
    assert_eq!(s.temperatures_bytes(TemperatureFormat::Png16).unwrap(), file("t.png"));
    assert_eq!(s.temperatures_bytes(TemperatureFormat::Csv(Default::default())).unwrap(), file("t.csv"));
    // The same file given as bytes reads the same.
    let mut b = Session::default();
    b.open_files(vec![("flir_c2.jpg".to_owned(), std::fs::read(flir()).unwrap())]).unwrap();
    assert_eq!(b.temperatures_bytes(TemperatureFormat::Tiff).unwrap(), file("t.tiff"));
    assert_eq!(b.temperatures_bytes(TemperatureFormat::Csv(Default::default())).unwrap(), file("t.csv"));
}

#[test]
fn lines_and_polylines_are_added_and_their_profile_saved() {
    let dir = temp_dir("profile");
    let file = dir.join("a.tiff");
    tiff(&file, 20, 10, 20.0);
    let mut s = opened(&file);
    let add = |s: &mut Session, items: Value| s.run("measure.add", &json!({ "items": items }));
    add(&mut s, json!([{"shape": [[1, 1], [15, 1]]}, {"shape": "1,1;5,8;15,2"}, {"shape": [[1, 1], [2, 5], [3, 1]], "name": "Pipe"}])).unwrap();
    assert_eq!(labels(&s), ["Li1", "Pl1", "Pipe"]);
    // Every point on the image; at least two of them.
    for bad in [json!([[1, 1], [25, 1]]), json!([[1, 1], [2, 2], [3, -1]]), json!([[1, 1]]), json!([[1, 1], [2, "x"]])] {
        assert!(add(&mut s, json!([{ "shape": bad }])).is_err(), "{bad}");
    }
    assert_eq!(labels(&s).len(), 3);
    // A line stays a line when moved.
    s.run("measure.setShape", &json!({"name": "li1", "shape": [[2, 2], [10, 2]]})).unwrap();
    assert!(s.run("measure.setShape", &json!({"name": "li1", "shape": [3, 3]})).is_err());

    // The line warms by 1 °C a pixel from left to right: its profile does too.
    let samples = s.profile(0).unwrap();
    assert!(samples.windows(2).all(|w| w[1].distance > w[0].distance && w[1].celsius > w[0].celsius));
    assert!(s.profile(9).is_err());
    add(&mut s, json!([{"shape": [3, 3]}])).unwrap();
    assert!(s.profile(3).unwrap_err().contains("only lines and polylines"));

    // The CSV: a header, then one row per sample, as the samples say.
    let csv = String::from_utf8(s.profile_csv(1).unwrap()).unwrap();
    let samples = s.profile(1).unwrap();
    let mut rows = csv.lines();
    assert_eq!(rows.next(), Some("distance_px,x,y,celsius"));
    let rows: Vec<Vec<f32>> = rows.map(|r| r.split(',').map(|v| v.parse().unwrap()).collect()).collect();
    assert_eq!(rows.len(), samples.len());
    for (row, p) in rows.iter().zip(&samples) {
        assert!((row[0] - p.distance).abs() < 1e-3 && (row[3] - p.celsius.unwrap()).abs() < 1e-3);
    }
    // Saved by the command: the same bytes, never over the open file.
    let out = dir.join("p.csv");
    s.run("measure.saveProfile", &json!({"name": "pl1", "path": out})).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), s.profile_csv(1).unwrap());
    assert!(s.run("measure.saveProfile", &json!({"name": "pl1", "path": file})).is_err());
    assert!(s.run("measure.saveProfile", &json!({"index": 3, "path": dir.join("q.csv")})).is_err(), "a spot has none");
}

#[test]
fn the_folder_strip_gets_thumbnails_in_the_background_and_opens_files_in_place() {
    use planck_engine::thumbs::{THUMB_HEIGHT, THUMB_WIDTH, Thumb};
    let dir = temp_dir("strip");
    let _cleanup = Cleanup(dir.clone());
    // Wide, tall and tiny thermograms, and one that isn't.
    tiff(&dir.join("a.tiff"), 400, 100, 10.0);
    tiff(&dir.join("b.tiff"), 60, 300, 20.0);
    tiff(&dir.join("c.tiff"), 8, 6, 30.0);
    std::fs::write(dir.join("d.tiff"), b"not a tiff").unwrap();
    let mut s = opened(&dir.join("a.tiff"));
    let folder: Vec<PathBuf> = s.folder().to_vec();
    assert_eq!(folder.len(), 4);
    // Asking never makes one there and then: it comes with a later poll.
    for p in &folder {
        assert!(s.thumbnail(p).is_none());
    }
    let start = Instant::now();
    let mut thumbs = Vec::new();
    while thumbs.len() < folder.len() {
        assert!(start.elapsed() < Duration::from_secs(60), "thumbnails not made");
        s.poll();
        thumbs = folder.iter().filter_map(|p| s.thumbnail(p)).collect();
        std::thread::sleep(Duration::from_millis(5));
    }
    let size = |t: &Thumb| match t {
        Thumb::Ready { width, height, rgba, .. } => {
            assert_eq!(rgba.len(), width * height * 4);
            Some((*width, *height))
        }
        Thumb::Failed(_) => None,
    };
    let sizes: Vec<_> = thumbs.iter().map(size).collect();
    // Shrunk into the box keeping the shape; a small image is never enlarged; the broken file has none.
    let (aw, ah) = sizes[0].unwrap();
    assert!(aw <= THUMB_WIDTH && ah <= THUMB_HEIGHT && aw == THUMB_WIDTH && (aw as f32 / ah as f32 - 4.0).abs() < 0.1);
    let (bw, bh) = sizes[1].unwrap();
    assert!(bh == THUMB_HEIGHT && (bh as f32 / bw as f32 - 5.0).abs() < 0.2);
    assert_eq!(sizes[2], Some((8, 6)));
    assert_eq!(sizes[3], None);
    // Another palette starts afresh.
    let epoch = s.thumbnails_epoch();
    s.run("view.palette", &json!({ "palette": "white-hot" })).unwrap();
    assert_ne!(s.thumbnails_epoch(), epoch);
    assert!(s.thumbnail(&folder[0]).is_none());
    // A file opened from the strip keeps the folder as listed; the open one again, or a place outside, changes nothing.
    let generation = s.generation();
    s.run("file.openAt", &json!({ "index": 2 })).unwrap();
    // It opens in the background, as a folder search does.
    settle(&mut s);
    assert_eq!(s.doc().unwrap().path, folder[2]);
    assert_eq!(s.folder(), &folder[..]);
    assert_eq!(s.generation(), generation + 1);
    s.run("file.openAt", &json!({ "index": 2 })).unwrap();
    assert_eq!(s.generation(), generation + 1);
    for bad in [json!({ "index": 4 }), json!({ "index": -1 }), json!({ "index": 1.5 }), json!({})] {
        assert!(s.run("file.openAt", &bad).is_err(), "{bad}");
    }
    // Clicks in quick succession: only the last choice is shown, installed once; the one being read again is no
    // second read.
    let generation = s.generation();
    for i in [0, 1, 1, 0, 1] {
        s.run("file.openAt", &json!({ "index": i })).unwrap();
    }
    settle(&mut s);
    assert_eq!(s.doc().unwrap().path, folder[1]);
    assert_eq!(s.generation(), generation + 1);
    // Choosing the file shown while another is read keeps the one shown.
    s.run("file.openAt", &json!({ "index": 2 })).unwrap();
    s.run("file.openAt", &json!({ "index": 1 })).unwrap();
    settle(&mut s);
    assert_eq!(s.doc().unwrap().path, folder[1]);
    assert_eq!(s.generation(), generation + 1);
    // A file that doesn't open says so and leaves the open one shown.
    s.run("file.openAt", &json!({ "index": 3 })).unwrap();
    settle(&mut s);
    assert!(s.status.starts_with("error: d.tiff"), "{}", s.status);
    assert_eq!(s.doc().unwrap().path, folder[1]);
    // Another folder starts the thumbnails afresh; a file of the same folder keeps them.
    let epoch = s.thumbnails_epoch();
    s.run("file.openAt", &json!({ "index": 0 })).unwrap();
    settle(&mut s);
    assert_eq!(s.thumbnails_epoch(), epoch);
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    tiff(&other.join("e.tiff"), 10, 10, 5.0);
    s.open(&other.join("e.tiff"), true).unwrap();
    assert_ne!(s.thumbnails_epoch(), epoch);
    s.open(&folder[2], true).unwrap();
    // A file that failed is tried again when the folder is listed again (it may have been copied meanwhile).
    std::fs::copy(dir.join("c.tiff"), dir.join("d.tiff")).unwrap();
    s.run("file.openAt", &json!({ "index": 0 })).unwrap();
    settle(&mut s);
    let start = Instant::now();
    while !matches!(s.thumbnail(&folder[3]), Some(Thumb::Ready { .. })) {
        assert!(start.elapsed() < Duration::from_secs(60), "the failed thumbnail was not made again");
        s.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    settle(&mut s);
}

#[test]
fn values_are_copied_as_text_and_pasted_back() {
    // Radiometric files, made here: one with an atmosphere model, one without.
    let dir = temp_dir("clip");
    let (with_air, without) = (dir.join("air.jpg"), dir.join("plain.jpg"));
    let mut b = fixture::Builder::gradient(32, 24, 10.0, 40.0);
    b.realistic_atmosphere = true;
    std::fs::write(&with_air, b.jpeg()).unwrap();
    b.realistic_atmosphere = false;
    std::fs::write(&without, b.jpeg()).unwrap();

    // Parameters, copied, changed back and pasted.
    let mut s = opened(&with_air);
    s.run("params.set", &json!({"emissivity": 0.5, "reflected": 5})).unwrap();
    let params = s.run("edit.copy", &json!({"what": "parameters"})).unwrap();
    assert!(params.starts_with(r#"{"cmd":"params.set","params":{"#) && !params.contains('\n'), "{params}");
    let changed = s.doc().unwrap().t.metadata.radiometry.unwrap();
    s.run("params.reset", &Value::Null).unwrap();
    assert_eq!(s.run("edit.paste", &json!({ "text": params })).unwrap(), "Pasted parameters");
    assert_eq!(s.doc().unwrap().t.metadata.radiometry.unwrap(), changed);
    // The range, as set by hand.
    s.run("range.set", &json!({"low": 10.1, "high": 30})).unwrap();
    let range = s.run("edit.copy", &json!({"what": "range"})).unwrap();
    assert!(range.contains("10.1,") || range.contains("10.1}"), "written as short as it is: {range}");
    s.run("range.fit", &Value::Null).unwrap();
    assert_eq!(s.run("edit.paste", &json!({ "text": range })).unwrap(), "Pasted range");
    assert_eq!((s.view().range, s.view().auto_range), ((10.1, 30.0), false));
    // Onto a file without an atmosphere model: what it can't take is left out, and said so.
    s.open(&without, false).unwrap();
    let pasted = s.run("edit.paste", &json!({ "text": params })).unwrap();
    assert!(pasted.starts_with("Pasted parameters (without distance"), "{pasted}");
    assert_eq!(s.doc().unwrap().t.metadata.radiometry.unwrap().emissivity, 0.5);

    // Measurements: all, onto another file; then one whose name is taken there by another, which gets a number.
    let (file, other) = (dir.join("a.tiff"), dir.join("b.tiff"));
    tiff(&file, 40, 30, 20.0);
    tiff(&other, 40, 30, 10.0);
    let mut s = opened(&file);
    let items =
        json!({"items": [{"shape": [3, 4], "name": "Pipe"}, {"shape": [5, 6, 10, 8]}, {"shape": [[1, 1], [20, 10], [30, 2]], "name": "Path"}]});
    s.run("measure.add", &items).unwrap();
    let copied = s.doc().unwrap().measurements.clone();
    let all = s.run("edit.copy", &json!({"what": "measurements"})).unwrap();
    let one = s.run("edit.copy", &json!({"what": "measurements", "name": "pipe"})).unwrap();
    s.open(&other, false).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": [9, 9], "name": "Pipe"}]})).unwrap();
    let pasted = s.run("edit.paste", &json!({ "text": all })).unwrap();
    assert_eq!(pasted, format!("Pasted Pipe 2, {}, Path", copied[1].label));
    let ms = &s.doc().unwrap().measurements;
    for k in 0..3 {
        assert_eq!(ms[k + 1].shape, copied[k].shape, "{} keeps its place", copied[k].label);
    }
    // The same again: in the same places, so not added twice; once one is moved, it is pasted again.
    assert_eq!(s.run("edit.paste", &json!({ "text": all })).unwrap(), "Nothing pasted: the measurements are already here");
    assert_eq!(s.run("edit.paste", &json!({ "text": one })).unwrap(), "Nothing pasted: the measurement is already here");
    s.run("measure.setShape", &json!({"name": "Pipe 2", "shape": [7, 7]})).unwrap();
    assert_eq!(s.run("edit.paste", &json!({ "text": all })).unwrap(), "Pasted Pipe 3 (2 left out: each in the place of another)");
    // Written by hand with whole numbers: the same places all the same.
    let by_hand = r#"{"cmd":"measure.add","params":{"items":[{"shape":[3,4],"name":"Pipe"},{"shape":[5,6,10,8]}]}}"#;
    assert_eq!(s.run("edit.paste", &json!({ "text": by_hand })).unwrap(), "Nothing pasted: the measurements are already here");
    // More than a file may hold is refused before any work on them.
    let many: Vec<Value> = (0..600).map(|k| json!({"shape": [k % 40, k / 40], "name": "a"})).collect();
    let many = json!({"cmd": "measure.add", "params": {"items": many}}).to_string();
    let n = labels(&s).len();
    assert!(s.run("edit.paste", &json!({ "text": many })).unwrap_err().contains("at most"));
    assert_eq!(labels(&s).len(), n);
    // The same place twice in one paste: added once. With the file full, one already here is still left out.
    let twice = r#"{"cmd":"measure.add","params":{"items":[{"shape":[39,29]},{"shape":[39,29]}]}}"#;
    assert!(s.run("edit.paste", &json!({ "text": twice })).unwrap().ends_with("(one left out: in the place of another)"));
    // (Filled on rows 10 to 22, away from that place.)
    let free: Vec<Value> = (0..planck_engine::MAX_MEASUREMENTS - labels(&s).len()).map(|k| json!({"shape": [k % 40, 10 + k / 40]})).collect();
    s.run("measure.add", &json!({ "items": free })).unwrap();
    assert_eq!(s.run("edit.paste", &json!({ "text": twice })).unwrap(), "Nothing pasted: the measurements are already here");
    // A malformed item is refused, even in a taken place; so is a paste of none.
    let bad = r#"{"cmd":"measure.add","params":{"items":[{"shape":[39,29],"colour":"red"}]}}"#;
    assert!(s.run("edit.paste", &json!({ "text": bad })).is_err());
    let none = r#"{"cmd":"measure.add","params":{"items":[]}}"#;
    assert!(s.run("edit.paste", &json!({ "text": none })).is_err());
    // A box stored from its far corner (as cameras may) is copied as drawn, and pastes.
    s.open(&file, false).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": [30, 20, 2, 2], "name": "Back"}]})).unwrap();
    let back = labels(&s).len() - 1;
    s.drag_shape(back, Shape::Area { x: 30.0, y: 20.0, w: -5.0, h: -4.0 }).unwrap();
    let text = s.run("edit.copy", &json!({"what": "measurements", "name": "back"})).unwrap();
    assert!(text.contains("[25.0,16.0,5.0,4.0]"), "{text}");
    assert_eq!(s.run("edit.paste", &json!({ "text": text })).unwrap(), "Nothing pasted: the measurement is already here");
    s.run("measure.remove", &json!({"name": "back"})).unwrap();
    assert_eq!(s.run("edit.paste", &json!({ "text": text })).unwrap(), "Pasted Back");
    // A name that starts like a formula is copied as text.
    s.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "=1+1"}]})).unwrap();
    assert!(s.run("edit.copy", &json!({"what": "readings", "name": "=1+1"})).unwrap().contains("\n'=1+1\tspot\t"));
    s.open(&file, false).unwrap();
    s.run("measure.add", &items).unwrap();

    // Readings and a temperature: text for a spreadsheet, in the unit shown.
    let r = s.run("edit.copy", &json!({"what": "readings", "name": "Pipe"})).unwrap();
    assert_eq!(r, "Name\tKind\tMin (°C)\tMax (°C)\tMean (°C)\tMedian (°C)\tStd dev (°C)\nPipe\tspot\t23.0\t23.0\t23.0\t23.0\t0.00\n");
    s.run("view.unit", &json!({"unit": "f"})).unwrap();
    let all = s.run("edit.copy", &json!({"what": "readings"})).unwrap();
    assert_eq!(all.lines().count(), 1 + labels(&s).len());
    assert!(all.starts_with("Name\tKind\tMin (°F)") && all.contains("\nPipe\tspot\t73.4\t73.4\t73.4\t73.4\t0.00\n"), "{all}");
    assert_eq!(s.run("edit.copy", &json!({"what": "temperature", "x": 3.5, "y": 4})).unwrap(), "73.4 °F");
    assert!(s.run("edit.copy", &json!({"what": "temperature", "x": 40, "y": 4})).is_err(), "off the image");
    assert!(s.run("edit.copy", &json!({"what": "temperature", "x": 3})).is_err(), "y missing");
    assert!(s.run("edit.copy", &json!({"what": "range", "index": 0})).is_err(), "nothing more");
    assert!(s.run("edit.copy", &json!({"what": "colours"})).is_err());

    // Only parameters, measurements and a range are pasted: not readings, other commands or other text.
    let n = labels(&s).len();
    let out = dir.join("out.png");
    for text in [all.clone(), format!(r#"{{"cmd":"export.render","params":{{"path":{:?}}}}}"#, out.display()), "hello".to_owned(), String::new()] {
        assert!(s.run("edit.paste", &json!({ "text": text })).is_err(), "{text}");
    }
    assert!(!out.exists());
    assert_eq!(labels(&s).len(), n);
    // Parameters need a file that takes them.
    assert!(s.run("edit.paste", &json!({ "text": params })).is_err());
    assert!(s.run("edit.copy", &json!({"what": "parameters"})).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The distinct colours of the opened file's picture.
fn colours_shown(s: &mut Session) -> std::collections::HashSet<[u8; 4]> {
    s.update_picture().unwrap();
    let c = s.doc().unwrap().composite().unwrap();
    c.rgba.as_chunks::<4>().0.iter().copied().collect()
}

#[test]
fn colours_step_evenly_or_at_breaks_placed_by_hand() {
    let dir = temp_dir("colours");
    let a = dir.join("a.tiff");
    tiff(&a, 40, 4, 0.0); // 0 … 39 °C across
    let mut s = opened(&a);
    assert!(s.breaks().is_empty() && colours_shown(&mut s).len() > 30, "smooth by default");
    // Even: as many colours as asked, breaks spread over the range and following it.
    s.run("scale.steps", &json!({"n": 4})).unwrap();
    assert_eq!(s.breaks(), vec![9.75, 19.5, 29.25]);
    assert_eq!(colours_shown(&mut s).len(), 4);
    assert!(!s.breaks_placed());
    s.run("range.set", &json!({"low": 0, "high": 80})).unwrap();
    assert_eq!(s.breaks(), vec![20.0, 40.0, 60.0]);
    // Placed by hand: they stay when the range changes, and the colours are one more.
    s.run("scale.breaks", &json!({"breaks": [10, 15, 30]})).unwrap();
    assert!(s.breaks_placed());
    s.run("range.fit", &Value::Null).unwrap();
    assert_eq!(s.breaks(), vec![10.0, 15.0, 30.0]);
    assert_eq!(s.view().colours, 4);
    // One colour more splits the widest band (15 … 30) and keeps the others; one fewer merges the narrowest.
    s.run("scale.steps", &json!({"n": 5})).unwrap();
    assert_eq!(s.breaks(), vec![10.0, 15.0, 22.5, 30.0]);
    s.run("scale.steps", &json!({"n": 4})).unwrap();
    assert_eq!(s.breaks(), vec![10.0, 22.5, 30.0]);
    // Even again; smooth forgets the breaks placed.
    s.run("scale.even", &Value::Null).unwrap();
    assert!(!s.breaks_placed());
    assert_eq!(s.breaks(), vec![9.75, 19.5, 29.25]);
    s.run("scale.breaks", &json!({"breaks": [10]})).unwrap();
    s.run("scale.steps", &json!({"n": 0})).unwrap();
    assert!(s.breaks().is_empty());
    s.run("scale.steps", &json!({"n": 3})).unwrap();
    assert!(!s.breaks_placed(), "placed breaks don't come back");
    // Refused, and nothing changes.
    for (id, p) in [
        ("scale.steps", json!({"n": 1})),
        ("scale.steps", json!({"n": 65})),
        ("scale.steps", json!({"n": 2.5})),
        ("scale.steps", json!({"n": -2})),
        ("scale.breaks", json!({"breaks": []})),
        ("scale.breaks", json!({"breaks": [20, 10]})),
        ("scale.breaks", json!({"breaks": [10, 10]})),
        ("scale.breaks", json!({"breaks": [10, "x"]})),
        ("scale.breaks", json!({"breaks": [1e300]})),
        ("scale.breaks", json!({"breaks": (0..64).collect::<Vec<i32>>()})),
    ] {
        let before = (s.breaks(), s.view().colours);
        assert!(s.run(id, &p).is_err(), "{id} {p}");
        assert_eq!((s.breaks(), s.view().colours), before, "{id} {p}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reversed_range_steps_too() {
    let dir = temp_dir("colours-reversed");
    let a = dir.join("a.tiff");
    tiff(&a, 40, 4, 0.0);
    let mut s = opened(&a);
    s.run("range.set", &json!({"low": 40, "high": 0})).unwrap();
    s.run("scale.steps", &json!({"n": 4})).unwrap();
    assert_eq!(s.breaks(), vec![10.0, 20.0, 30.0], "ascending temperatures");
    assert_eq!(colours_shown(&mut s).len(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn colours_too_many_for_a_narrow_range_are_refused_and_extreme_ranges_split() {
    let dir = temp_dir("colours-narrow");
    let a = dir.join("a.tiff");
    tiff(&a, 4, 1, 20.0);
    let mut s = opened(&a);
    // A range a few floats wide can't take three more breaks: refused, nothing changes.
    let hi = 20.0f32.next_up().next_up().next_up().next_up();
    s.set_range(20.0, hi).unwrap();
    s.run("scale.breaks", &json!({"breaks": [20.0]})).unwrap();
    assert!(s.run("scale.steps", &json!({"n": 8})).is_err());
    assert_eq!((s.breaks(), s.view().colours), (vec![20.0], 2));
    s.run("scale.even", &Value::Null).unwrap();
    assert!(s.run("scale.steps", &json!({"n": 8})).is_err(), "even breaks too");
    assert_eq!(s.view().colours, 2);
    // Even colours, then the range narrowed to a few floats: the count stays, the breaks ascend inside the range
    // (some equal: empty bands).
    for (lo, floats) in [(20.0f32, 4), (19.999996, 6), (-3.5, 9), (1e7, 2)] {
        for n in [3usize, 8, 15, 64] {
            s.set_range(20.0, 30.0).unwrap();
            s.run("scale.steps", &json!({"n": n})).unwrap();
            let hi = (0..floats).fold(lo, |v, _| v.next_up());
            s.set_range(lo, hi).unwrap();
            let b = s.breaks();
            assert_eq!(b.len() + 1, n);
            assert!(b.iter().all(|&v| lo <= v && v <= hi) && b.windows(2).all(|w| w[0] <= w[1]), "{lo} {hi} {n}: {b:?}");
        }
    }
    // Extreme but finite: split at a finite middle.
    s.set_range(2e38, 3e38).unwrap();
    s.run("scale.breaks", &json!({"breaks": [2.5e38]})).unwrap();
    s.run("scale.steps", &json!({"n": 4})).unwrap();
    let b = s.breaks();
    assert_eq!(b.len(), 3);
    assert!(b.iter().all(|v| v.is_finite()) && b.windows(2).all(|w| w[0] < w[1]), "{b:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn transparency_thresholds_are_set_checked_copied_and_pasted_with_the_whole_scale() {
    let dir = temp_dir("transparent");
    let a = dir.join("a.tiff");
    tiff(&a, 40, 4, 0.0); // 0 … 39 °C across
    let mut s = opened(&a);
    let clear = |s: &mut Session| colours_shown(s).iter().any(|px| px[3] == 0);
    assert!(!clear(&mut s), "off by default");
    // Left out: unchanged; null: off.
    s.run("scale.transparent", &json!({"below": 10})).unwrap();
    s.run("scale.transparent", &json!({"above": 30.5})).unwrap();
    assert_eq!((s.view().below, s.view().above), (Some(10.0), Some(30.5)));
    assert!(clear(&mut s));
    s.update_picture().unwrap();
    let c = s.doc().unwrap().composite().unwrap();
    // Row 0: x °C at x; 9 and 31 clear, 10 and 30 coloured.
    let alpha = |x: usize| c.rgba[x * 4 + 3];
    assert_eq!((alpha(9), alpha(10), alpha(30), alpha(31)), (0, 255, 255, 0));
    // Refused, nothing changed: below not under above, or not a number.
    for bad in [json!({"below": 31}), json!({"above": 10}), json!({"below": "cold"}), json!({"above": 1e39})] {
        assert!(s.run("scale.transparent", &bad).is_err(), "{bad}");
        assert_eq!((s.view().below, s.view().above), (Some(10.0), Some(30.5)));
    }
    // A saved JPEG shows the background there, a PNG keeps it transparent.
    s.set_background([0, 255, 0]);
    s.export_render(&dir.join("r.jpg")).unwrap();
    let jpg = image::open(dir.join("r.jpg")).unwrap().to_rgb8();
    assert!(jpg.get_pixel(0, 0).0[1] > 200 && jpg.get_pixel(0, 0).0[0] < 60, "{:?}", jpg.get_pixel(0, 0));
    s.export_render(&dir.join("r.png")).unwrap();
    assert_eq!(image::open(dir.join("r.png")).unwrap().to_rgba8().get_pixel(0, 0).0[3], 0);

    // Copied with the range and breaks; pasted, the whole scale comes back.
    s.run("range.set", &json!({"low": 5, "high": 35})).unwrap();
    s.run("scale.breaks", &json!({"breaks": [12.5, 20]})).unwrap();
    let copied = s.run("edit.copy", &json!({"what": "range"})).unwrap();
    assert!(copied.starts_with(r#"{"cmd":"scale.set""#), "{copied}");
    s.run("range.fit", &Value::Null).unwrap();
    s.run("scale.steps", &json!({"n": 0})).unwrap();
    s.run("scale.transparent", &json!({"below": null, "above": null})).unwrap();
    assert_eq!(s.run("edit.paste", &json!({ "text": copied })).unwrap(), "Pasted range");
    let v = s.view();
    assert_eq!(
        (v.range, v.colours, v.below, v.above, s.breaks(), s.breaks_placed()),
        ((5.0, 35.0), 3, Some(10.0), Some(30.5), vec![12.5, 20.0], true)
    );
    // Even colours copy as a count, thresholds off as null.
    s.run("scale.steps", &json!({"n": 0})).unwrap();
    s.run("scale.steps", &json!({"n": 5})).unwrap();
    s.run("scale.transparent", &json!({"below": null, "above": null})).unwrap();
    let copied = s.run("edit.copy", &json!({"what": "range"})).unwrap();
    assert!(copied.contains(r#""colours":5"#) && copied.contains(r#""below":null"#), "{copied}");
    s.run("scale.steps", &json!({"n": 0})).unwrap();
    s.run("edit.paste", &json!({ "text": copied })).unwrap();
    assert_eq!((s.view().colours, s.breaks_placed(), s.view().below), (5, false, None));
    // Placed breaks replaced by even ones of the same count: the picture changes too.
    s.run("scale.set", &json!({"low": 0, "high": 40, "breaks": [5, 30]})).unwrap();
    let placed = colours_shown(&mut s);
    s.run("scale.set", &json!({"low": 0, "high": 40, "colours": 3})).unwrap();
    assert!(!s.breaks_placed());
    assert_ne!(colours_shown(&mut s), placed);
    s.run("scale.set", &json!({"low": 0, "high": 40, "colours": 5, "breaks": null})).unwrap();
    // Even colours on a range too narrow for that many distinct breaks: pasted as copied (empty bands, as on screen).
    let hi = (0..4).fold(20.0f32, |v, _| v.next_up());
    s.run("scale.set", &json!({"low": 20.0, "high": hi, "colours": 8})).unwrap();
    assert_eq!((s.view().colours, s.breaks().len()), (8, 7));
    s.run("scale.set", &json!({"low": 0, "high": 40, "colours": 5})).unwrap();
    // A range copied by an earlier planck still pastes, and changes only the range.
    s.run("edit.paste", &json!({ "text": r#"{"cmd":"range.set","params":{"low":1,"high":2}}"# })).unwrap();
    assert_eq!((s.view().range, s.view().colours), ((1.0, 2.0), 5));
    // All or nothing: a part refused (thresholds that leave nothing, breaks out of order, both colours and breaks)
    // leaves the scale as it was.
    let before = (*s.view(), s.breaks());
    for bad in [
        json!({"low": 0, "high": 40, "colours": 4, "below": 30, "above": 20}),
        json!({"low": 0, "high": 40, "breaks": [20, 10]}),
        json!({"low": 0, "high": 40, "colours": 4, "breaks": [20]}),
        json!({"low": 3, "high": 3}),
    ] {
        assert!(s.run("scale.set", &bad).is_err(), "{bad}");
        assert_eq!((*s.view(), s.breaks()), before, "{bad}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn transparency_thresholds_are_kept_as_numbers_or_null() {
    use planck_engine::Prefs;
    let dir = temp_dir("prefs-transparent");
    let path = dir.join("prefs.json");
    std::fs::write(&path, r#"{"transparentBelow": 12.5, "transparentAbove": null}"#).unwrap();
    let mut p = Prefs::load(&path);
    assert_eq!((p.transparent_below, p.transparent_above), (Some(Some(12.5)), Some(None)));
    p.transparent_below = Some(Some(15.1));
    p.transparent_above = Some(Some(40.0));
    p.save(&path).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, json!({"transparentBelow": 15.1, "transparentAbove": 40.0}));
    // Never chosen: not written. Not understood, or a pair that leaves nothing: kept as it was, not used.
    assert_eq!(Prefs::load(&dir.join("none.json")).transparent_below, None);
    for bad in [r#"{"transparentBelow": "cold"}"#, r#"{"transparentBelow": 30, "transparentAbove": 20}"#] {
        std::fs::write(&path, bad).unwrap();
        let p = Prefs::load(&path);
        assert_eq!((p.transparent_below, p.transparent_above), (None, None), "{bad}");
        p.save(&path).unwrap();
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back, serde_json::from_str::<Value>(bad).unwrap(), "kept: {bad}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_default_report_layout_is_kept_as_a_layout_or_null() {
    use planck_engine::Prefs;
    use planck_engine::report::{Layout, Orientation, Paper};
    let dir = temp_dir("prefs-report");
    let path = dir.join("prefs.json");
    let mut p = Prefs::default();
    let layout = Layout::default_for(Paper::Letter, Orientation::Landscape);
    p.report_template = Some(Some(layout.clone()));
    p.save(&path).unwrap();
    assert_eq!(Prefs::load(&path).report_template, Some(Some(layout)));
    p.report_template = Some(None);
    p.save(&path).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, json!({ "reportTemplate": null }));
    assert_eq!(Prefs::load(&path).report_template, Some(None));
    // One this planck can't read (a newer one's): kept as it was, not used.
    let newer = r#"{"reportTemplate": {"blocks": [{"kind": "hologram", "at": [1, 1, 5, 5]}]}}"#;
    std::fs::write(&path, newer).unwrap();
    let p = Prefs::load(&path);
    assert_eq!(p.report_template, None);
    p.save(&path).unwrap();
    let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back, serde_json::from_str::<Value>(newer).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_compare_reports_the_four_measures_against_a_reference() {
    let dir = temp_dir("compare");
    let _cleanup = Cleanup(dir.clone());
    let mut s = opened(&flir());
    let same = dir.join("same.tif");
    s.export_temperatures(&same, None).unwrap();
    let msg = s.run("measure.compare", &json!({"path": same.to_string_lossy()})).unwrap();
    assert!(msg.starts_with("Compared 4800 pixels: mean bias +0.0000 K") && msg.ends_with("(all targets met)"), "{msg}");
    // 1 K warmer in the reference's CSV, in Fahrenheit: the file reads 1 K colder.
    let t = &s.doc().unwrap().t;
    let rows: Vec<String> =
        t.celsius().chunks(t.width()).map(|r| r.iter().map(|c| format!("{:.4}", (c + 1.0) * 1.8 + 32.0)).collect::<Vec<_>>().join(",")).collect();
    let csv = dir.join("warmer.csv");
    std::fs::write(&csv, rows.join("\n")).unwrap();
    let c = s.compare(&csv, Unit::Fahrenheit).unwrap();
    assert!((c.mean_bias_k + 1.0).abs() < 1e-3 && !c.meets_targets(), "{c:?}");
    let msg = s.run("measure.compare", &json!({"path": csv.to_string_lossy(), "unit": "f"})).unwrap();
    assert!(msg.ends_with("(not all targets met)") && msg.contains(" K at ("), "{msg}");
    // Pixels compared on one side only are named.
    let gap = dir.join("gap.csv");
    std::fs::write(&gap, rows.join("\n").replacen(&rows[0][..rows[0].find(',').unwrap()], "", 1)).unwrap();
    let msg = s.run("measure.compare", &json!({"path": gap.to_string_lossy(), "unit": "f"})).unwrap();
    assert!(msg.starts_with("Compared 4799 pixels (0 with a temperature in the reference only, 1 here only)"), "{msg}");
    assert!(s.run("measure.compare", &json!({"path": csv.to_string_lossy(), "unit": "x"})).unwrap_err().contains("unknown unit"));
    assert!(s.run("measure.compare", &json!({"path": dir.join("a.bmp").to_string_lossy()})).is_err());
}

#[cfg(unix)]
#[test]
fn a_reference_that_is_not_a_regular_file_is_refused_unread() {
    let dir = temp_dir("compare-fifo");
    let _cleanup = Cleanup(dir.clone());
    // A pipe without a writer would block a reader forever.
    let fifo = dir.join("ref.csv");
    assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    let s = opened(&flir());
    assert!(s.compare(&fifo, Unit::Celsius).unwrap_err().contains("not a regular file"));
}

#[test]
fn a_reference_that_is_a_folder_or_too_large_is_refused_unread() {
    let dir = temp_dir("compare-limits");
    let _cleanup = Cleanup(dir.clone());
    let s = opened(&flir());
    let folder = dir.join("ref.csv");
    std::fs::create_dir(&folder).unwrap();
    assert!(s.compare(&folder, Unit::Celsius).unwrap_err().contains("not a regular file"));
    // Refused by its size, before reading: the message gives it (a read would stop at the cap). Sparse, so it
    // takes no space.
    let big = std::fs::File::create(dir.join("big.csv")).unwrap();
    big.set_len(1 << 30).unwrap();
    let e = s.compare(&dir.join("big.csv"), Unit::Celsius).unwrap_err();
    assert!(e.ends_with("big.csv: 1073741824 bytes, larger than 536870912 bytes"), "{e}");
}

#[test]
fn uncertainties_are_propagated_kept_while_browsing_and_shown_as_a_map() {
    let dir = temp_dir("uncertainty");
    let _cleanup = Cleanup(dir.clone());
    // A radiometric file made here, with an atmosphere model (so the humidity acts) and a photo.
    let mut b = fixture::Builder::pattern_with_photo(80, 60, 2.0, (0.0, 0.0));
    b.realistic_atmosphere = true;
    let jpg = dir.join("scene.jpg");
    std::fs::write(&jpg, b.jpeg()).unwrap();
    let mut s = opened(&jpg);
    // None at first: nothing propagated, no map.
    assert!(s.doc().unwrap().propagation.is_none());
    assert!(s.run("view.uncertaintyMap", &json!({"on": true})).is_err());
    let msg = s.run("params.uncertainty", &json!({"emissivity": 0.02, "reflected": 2, "humidity": 5})).unwrap();
    assert!(msg.contains("emissivity, reflected temperature, relative humidity"), "{msg}");
    let u = *s.uncertainties();
    assert_eq!((u.emissivity, u.reflected_k, u.humidity, u.distance_m), (0.02, 2.0, 0.05, 0.0));
    // A spot's reading has the uncertainty of its pixel.
    s.run("measure.add", &json!({"items": [{"shape": [40, 30]}]})).unwrap();
    let i = s.doc().unwrap().measurements.len() - 1;
    let r = s.reading_uncertainty(i).unwrap();
    let p = s.doc().unwrap().propagation.as_ref().unwrap();
    assert_eq!(r.mean, p.at(&s.doc().unwrap().t, 40, 30).unwrap());
    assert!(r.mean.combined_k > 0.0);
    // New parameters: propagated again.
    s.run("params.set", &json!({"emissivity": 0.5})).unwrap();
    let after = s.reading_uncertainty(i).unwrap().mean.combined_k;
    assert!(after > r.mean.combined_k, "lower emissivity, less certain: {after} vs {}", r.mean.combined_k);
    // The statistics export carries each reading's uncertainty, and the parameters it was read under.
    let csv = String::from_utf8(s.measurements_bytes(planck_engine::stats::StatsFormat::Csv(Default::default())).unwrap()).unwrap();
    assert!(
        csv.starts_with(
            "name,kind,camera,pixels,min_celsius,max_celsius,mean_celsius,median_celsius,p5_celsius,p95_celsius,std_dev_k,variance_k2,\
             u_min_k,u_max_k,u_mean_k\r\n"
        ),
        "{csv}"
    );
    let row = csv.lines().last().unwrap().to_owned();
    #[allow(clippy::cast_possible_truncation)]
    let short = after as f32;
    assert!(row.ends_with(&format!(",{short}")), "{row}");
    let v: Value = serde_json::from_slice(&s.measurements_bytes(planck_engine::stats::StatsFormat::Json).unwrap()).unwrap();
    let last = v["measurements"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["uncertainty"]["mean"].to_string(), short.to_string());
    assert_eq!(v["parameters"]["emissivity"], json!(0.5));
    // The map: in the Thermal view, as its own picture; another view shows temperatures again.
    s.run("view.uncertaintyMap", &json!({"on": true})).unwrap();
    assert!(s.view().uncertainty_map);
    assert!(s.update_picture().unwrap());
    let (lo, hi) = s.uncertainty_map_range().unwrap();
    assert!(lo == 0.0 && hi > 0.0);
    s.run("view.mode", &json!({"mode": "overlay"})).unwrap();
    assert!(!s.view().uncertainty_map);
    // Saved as a TIFF in kelvin.
    let out = dir.join("u.tif");
    s.run("export.uncertainty", &json!({"path": out.to_string_lossy()})).unwrap();
    // Given to the browser on its own: passed over, and named for what it is; beside a thermogram, the thermogram opens.
    let map = std::fs::read(&out).unwrap();
    let mut b = Session::default();
    let e = b.open_files(vec![("u.tif".to_owned(), map.clone())]).unwrap_err();
    assert!(e.contains("u.tif: planck's uncertainty map"), "{e}");
    let maps: Vec<(String, Vec<u8>)> = (0..4).map(|i| (format!("a{i}.tif"), map.clone())).collect();
    b.open_files([maps, vec![("z.jpg".to_owned(), std::fs::read(&jpg).unwrap())]].concat()).unwrap();
    assert!(b.doc().unwrap().path.ends_with("z.jpg"), "maps don't count as files that failed to open");
    // Marked as an uncertainty map: never opened as temperatures.
    assert!(Thermogram::open(&out).unwrap_err().to_string().contains("uncertainty map"));
    let saved = planck_thermogram::plain::read_uncertainty_tiff(&std::fs::read(&out).unwrap()).unwrap();
    let d = s.doc().unwrap();
    let combined = d.propagation.as_ref().unwrap().map(&d.t);
    assert_eq!(saved.celsius().len(), combined.len());
    assert!(saved.celsius().iter().zip(&combined).all(|(a, b)| a == b || (a.is_nan() && b.is_nan())));
    assert!(s.run("export.uncertainty", &json!({"path": dir.join("u.png").to_string_lossy()})).is_err());
    // Bad values change nothing.
    assert!(s.run("params.uncertainty", &json!({"emissivity": -1})).is_err());
    assert!(s.run("params.uncertainty", &json!({"humidity": 90})).unwrap_err().contains("both ways"));
    assert_eq!(*s.uncertainties(), Uncertainties { emissivity: 0.02, reflected_k: 2.0, humidity: 0.05, ..Default::default() });
    // Kept for the next file; a file of temperatures has none to propagate, and says why.
    let tif = dir.join("plain.tiff");
    tiff(&tif, 4, 3, 20.0);
    let msg = s.open(&tif, false).unwrap();
    assert!(msg.contains("no uncertainties") && s.doc().unwrap().propagation.is_none(), "{msg}");
    assert_eq!(s.uncertainties().emissivity, 0.02);
    s.open(&jpg, false).unwrap();
    assert!(s.doc().unwrap().propagation.is_some());
    // Cleared: nothing propagated.
    s.run("params.uncertaintyClear", &Value::Null).unwrap();
    assert!(s.doc().unwrap().propagation.is_none() && s.uncertainties().is_empty());
}

#[test]
fn the_wand_and_spots_add_polygons_that_read_their_regions() {
    let dir = temp_dir("wand");
    let file = dir.join("w.tiff");
    // 20 °C, with a 4×3 block at 35 °C and a 2×2 block at 45 °C apart, and a cold 3×1 strip at 5 °C.
    let c = |x: usize, y: usize| match (x, y) {
        (2..=5, 2..=4) => 35.0,
        (10..=11, 1..=2) => 45.0,
        (8..=10, 7) => 5.0,
        _ => 20.0,
    };
    let celsius = (0..16 * 10).map(|i| c(i % 16, i / 16)).collect();
    plain::write_tiff(&Thermogram::new(16, 10, celsius, SourceFormat::Tiff).unwrap(), &file).unwrap();
    let mut s = opened(&file);
    let reading = |s: &Session, i: usize| s.doc().unwrap().measurements[i].read(&s.doc().unwrap().t).unwrap();
    // A click in the 35 °C block: the block, a polygon.
    let msg = s.run("measure.wand", &json!({"x": 3.5, "y": 3.2, "name": "Block"})).unwrap();
    assert!(msg.contains("12 pixels"), "{msg}");
    let r = reading(&s, 0);
    assert_eq!((r.min, r.max, r.mean), (35.0, 35.0, 35.0));
    assert!(matches!(s.doc().unwrap().measurements[0].shape, Shape::Polygon { ref points } if points.len() == 4));
    // Wide: the background with the blocks cut out (holes), so its readings are 20 °C only.
    s.run("measure.wand", &json!({"x": 0, "y": 0, "tolerance": 1})).unwrap();
    let r = reading(&s, 1);
    assert_eq!((r.min, r.max), (20.0, 20.0));
    assert_eq!(labels(&s), ["Block", "Pg1"]);
    // Hot spots above 30 °C: the hottest block first; cold below 10 °C.
    s.run("measure.spots", &json!({"kind": "hot", "threshold": 30, "min": 1})).unwrap();
    s.run("measure.spots", &json!({"kind": "cold", "threshold": 10, "min": 1})).unwrap();
    assert_eq!(labels(&s), ["Block", "Pg1", "Hot1", "Hot2", "Cold1"]);
    assert_eq!(reading(&s, 2).max, 45.0);
    assert_eq!(reading(&s, 3).max, 35.0);
    assert_eq!(reading(&s, 4).min, 5.0);
    // Again: the next names.
    s.run("measure.spots", &json!({"kind": "hot", "threshold": 40, "min": 1, "count": 1})).unwrap();
    assert_eq!(labels(&s).last().map(String::as_str), Some("Hot3"));
    // By default at or above the 95th percentile (here 35 °C: 16 of 160 pixels are that warm or warmer), of 4 pixels
    // or more: both blocks; and the 5th percentile (20 °C) for cold spots takes the background, which holds 141.
    let mut t = opened(&file);
    t.run("measure.spots", &json!({"kind": "hot"})).unwrap();
    assert_eq!(labels(&t), ["Hot1", "Hot2"]);
    t.run("measure.spots", &json!({"kind": "cold", "count": 1})).unwrap();
    assert_eq!(labels(&t), ["Hot1", "Hot2", "Cold1"]);
    assert_eq!(reading(&t, 2).min, 5.0);
    t.run("measure.remove", &json!({"name": "Cold1"})).unwrap();
    // Refused: off the image, a bad tolerance or count, nothing beyond the threshold.
    for (id, p) in [
        ("measure.wand", json!({"x": 16, "y": 0})),
        ("measure.wand", json!({"x": -1, "y": 0})),
        ("measure.wand", json!({"x": 1, "y": 1, "tolerance": -1})),
        ("measure.spots", json!({"kind": "warm"})),
        ("measure.spots", json!({"kind": "hot", "count": 0})),
        ("measure.spots", json!({"kind": "hot", "count": 2.5})),
        ("measure.spots", json!({"kind": "hot", "threshold": 100})),
    ] {
        assert!(t.run(id, &p).is_err(), "{id} {p}");
    }
    assert_eq!(labels(&t), ["Hot1", "Hot2"]);
    // Saved and read back as they are.
    s.run("analysis.save", &Value::Null).unwrap();
    let back = opened(&file);
    assert_eq!(back.doc().unwrap().measurements, s.doc().unwrap().measurements);
}

#[test]
fn an_addition_that_would_make_the_analysis_too_large_to_save_is_refused() {
    let dir = temp_dir("too-large");
    let file = dir.join("big.tiff");
    plain::write_tiff(&Thermogram::new(20, 20, vec![20.0; 20 * 20], SourceFormat::Tiff).unwrap(), &file).unwrap();
    let mut s = opened(&file);
    // Polygons of 20 000 corners each, about 22 bytes a corner when saved: a few dozen pass the 16 MiB a sidecar may
    // have, well below the 500 measurements allowed.
    let polygon = |k: usize| {
        let points: Vec<Value> = (0..20_000)
            .map(|i| {
                let a = i as f64 / 20_000.0 * std::f64::consts::TAU;
                let r = 8.0 + k as f64 * 0.001;
                json!([10.123 + r * a.cos(), 10.456 + r * a.sin()])
            })
            .collect();
        json!({"shape": {"polygon": points}})
    };
    // Ten at a time (each is checked for its place on the image, which takes a while here), then one at a time.
    let mut added = 0;
    for batch in [10, 1] {
        let refusal = loop {
            let items: Vec<Value> = (added..added + batch).map(polygon).collect();
            match s.run("measure.add", &json!({ "items": items })) {
                Ok(_) => added += batch,
                Err(e) => break e,
            }
            assert!(added < 200, "never refused");
        };
        assert!(refusal.contains("too large to save"), "{refusal}");
    }
    // Nothing of the refused ones is kept, and what was added can still be saved: refused near the limit, not early.
    assert_eq!(s.doc().unwrap().measurements.len(), added);
    let text = s.analysis_text().unwrap();
    eprintln!("saved {} bytes", text.len());
    assert!(text.len() > (16 << 20) - (1 << 20), "{}", text.len());
    // Reshaping counts too: a small polygon made one of 20 000 corners is refused, one of those made small is taken.
    let small = json!({"polygon": [[2, 2], [6, 2], [6, 6]]});
    s.run("measure.add", &json!({"items": [{"shape": small, "name": "Small"}]})).unwrap();
    let e = s.run("measure.setShape", &json!({"name": "Small", "shape": polygon(999)["shape"]})).unwrap_err();
    assert!(e.contains("too large to save"), "{e}");
    s.run("measure.setShape", &json!({"index": 0, "shape": small})).unwrap();
    s.run("measure.setShape", &json!({"name": "Small", "shape": polygon(999)["shape"]})).unwrap();
    s.analysis_text().unwrap();
    // A drag on the picture likewise: whole corners made fractional take more room.
    let circle = |off: f32| {
        let points = (0..20_000)
            .map(|i| {
                let a = i as f32 / 20_000.0 * std::f32::consts::TAU;
                ((10.0 + 8.0 * a.cos()).round() + off, (10.0 + 8.0 * a.sin()).round() + off)
            })
            .collect();
        Shape::Polygon { points }
    };
    let (whole, longer) = (circle(0.0), circle(0.123_457));
    s.run("measure.setShape", &json!({"index": 0, "shape": small})).unwrap();
    let k = s.doc().unwrap().measurements.len() - 1;
    s.drag_shape(k, whole).unwrap();
    s.drag_shape(0, longer.clone()).unwrap();
    let e = s.drag_shape(k, longer).unwrap_err();
    assert!(e.contains("too large to save"), "{e}");
    s.analysis_text().unwrap();
    // Formulas count too: long ones are added until one is refused, and what was taken can still be saved. An edit
    // that makes one shorter is taken however full the analysis is; one that makes it longer again is not.
    let long = vec!["m[0]"; 500].join(" + ");
    let mut formulas = 0;
    let refusal = loop {
        match s.run("measure.addFormula", &json!({ "formula": long })) {
            Ok(_) => formulas += 1,
            Err(e) => break e,
        }
        assert!(formulas < 500, "never refused");
    };
    assert!(refusal.contains("too large to save") && formulas > 1, "{refusal}");
    s.analysis_text().unwrap();
    // Two shortened make room for another long one (one alone may not: a new formula takes its name and keys too);
    // with that taken, the two can't both grow back (less room is left than the long one refused took).
    s.run("measure.setFormula", &json!({ "index": 0, "formula": "1" })).unwrap();
    s.run("measure.setFormula", &json!({ "index": 1, "formula": "1" })).unwrap();
    s.run("measure.addFormula", &json!({ "formula": long })).unwrap();
    let grown: Vec<_> = (0..2).map(|i| s.run("measure.setFormula", &json!({ "index": i, "formula": long }))).collect();
    let e = grown.into_iter().find_map(Result::err).expect("one refused");
    assert!(e.contains("too large to save"), "{e}");
    s.analysis_text().unwrap();
}

#[test]
fn a_reshape_that_saves_longer_is_checked_however_its_numbers_look() {
    // Corners at x = 1e-7 are saved as "1e-7"; moved to 0.123456 they take twice as much, though the number looks
    // shorter written out in full ("0.0000001"). Polygons of such corners (a rectangle gone round an odd number of
    // times, so it holds its pixels) fill the analysis, then each is moved.
    let dir = temp_dir("saves-longer");
    let file = dir.join("small.tiff");
    plain::write_tiff(&Thermogram::new(8, 8, vec![20.0; 64], SourceFormat::Tiff).unwrap(), &file).unwrap();
    let mut s = opened(&file);
    let rectangle = |left: f32| -> Vec<[f32; 2]> { (0..4 * 4999).map(|i| [[left, 1.0], [5.0, 1.0], [5.0, 5.0], [left, 5.0]][i % 4]).collect() };
    let item = |left: f32| json!({"shape": {"polygon": rectangle(left)}});
    let mut added = 0;
    for batch in [10, 1] {
        loop {
            let items: Vec<Value> = (0..batch).map(|_| item(1e-7)).collect();
            match s.run("measure.add", &json!({ "items": items })) {
                Ok(_) => added += batch,
                Err(e) => {
                    assert!(e.contains("too large to save"), "{e}");
                    break;
                }
            }
            assert!(added < 500, "never refused");
        }
    }
    let mut moved = 0;
    let refusal = loop {
        assert!(moved < added, "every one moved");
        match s.run("measure.setShape", &json!({"index": moved, "shape": item(0.123_456)["shape"]})) {
            Ok(_) => moved += 1,
            Err(e) => break e,
        }
    };
    assert!(refusal.contains("too large to save"), "{refusal}");
    s.analysis_text().unwrap();
    // Moved back, it is taken again however full the analysis is.
    s.run("measure.setShape", &json!({"index": 0, "shape": item(1e-7)["shape"]})).unwrap();
}

#[test]
fn a_large_json_export_is_written_without_spaces_and_can_be_written_over() {
    // Polygons of 20 000 corners: indented, each corner takes a few lines, several times the room it takes without.
    let dir = temp_dir("large-export");
    let file = dir.join("big.tiff");
    plain::write_tiff(&Thermogram::new(20, 20, vec![20.0; 400], SourceFormat::Tiff).unwrap(), &file).unwrap();
    let mut s = opened(&file);
    let polygon = |k: usize| {
        let points: Vec<Value> = (0..20_000)
            .map(|i| {
                let a = i as f64 / 20_000.0 * std::f64::consts::TAU;
                let r = 8.0 + k as f64 * 0.001;
                json!([10.123 + r * a.cos(), 10.456 + r * a.sin()])
            })
            .collect();
        json!({"shape": {"polygon": points}})
    };
    s.run("measure.add", &json!({ "items": (0..16).map(polygon).collect::<Vec<_>>() })).unwrap();
    let analysis = s.analysis_text().unwrap().len();
    let out = dir.join("stats.json");
    s.run("export.measurements", &json!({ "path": out })).unwrap();
    let written = std::fs::read_to_string(&out).unwrap();
    assert!(!written.contains("\n "), "indented: {} bytes, analysis {analysis}", written.len());
    // About as large as the analysis (itself written without spaces then), far below what is looked into before
    // writing over a file.
    assert!(written.len() < analysis + (1 << 20) && written.len() < 16 << 20, "{} against {analysis}", written.len());
    assert_eq!(serde_json::from_str::<Value>(&written).unwrap()["measurements"].as_array().unwrap().len(), 16);
    // Written over again: it is still taken as an export.
    s.run("export.measurements", &json!({ "path": out })).unwrap();
}

#[test]
fn differences_take_what_they_are_given_and_go_with_their_measurements() {
    // 8 × 6, each pixel 20 °C + its column.
    let dir = temp_dir("differences");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    assert!(s.run("measure.addDifference", &Value::Null).unwrap_err().contains("no measurements"));
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1, 3, 2], "name": "Box" }] })).unwrap();
    // One measurement: its maximum less its minimum.
    s.run("measure.addDifference", &Value::Null).unwrap();
    let read = |s: &Session, i: usize| s.doc().unwrap().measurements[i].read(&s.doc().unwrap().t).unwrap();
    let bx = read(&s, 0);
    assert_eq!(s.differences()[0].1, Some(bx.max - bx.min));
    // Whatever it takes first, the same measurement's minimum second.
    s.run("measure.addDifference", &json!({ "ofA": "mean" })).unwrap();
    assert_eq!(s.differences()[1].1, Some(bx.mean - bx.min));
    s.run("measure.removeDifference", &json!({ "index": 1 })).unwrap();
    // From its minimum: less its maximum, not its minimum again.
    s.run("measure.addDifference", &json!({ "ofA": "min" })).unwrap();
    assert_eq!(s.differences()[1].1, Some(bx.min - bx.max));
    s.run("measure.removeDifference", &json!({ "index": 1 })).unwrap();
    s.run("measure.add", &json!({ "items": [{ "shape": [6.5, 2.5], "name": "Hot" }, { "shape": [0.5, 0.5], "name": "Cold" }] })).unwrap();
    // From the measurement given to the first other one, maximum to maximum; by index or name.
    assert_eq!(s.run("measure.addDifference", &json!({ "a": 1 })).unwrap(), "Added the difference Hot − Box max");
    s.run("measure.addDifference", &json!({ "a": "hot", "b": "Cold", "ofB": "mean" })).unwrap();
    let (hot, cold) = (read(&s, 1), read(&s, 2));
    let values: Vec<Option<f32>> = s.differences().iter().map(|(_, v)| *v).collect();
    assert_eq!(values, [Some(bx.max - bx.min), Some(hot.max - bx.max), Some(hot.max - cold.max)]);
    // Changed: only what is given.
    s.run("measure.setDifference", &json!({ "index": 1, "ofB": "min", "a": "Cold" })).unwrap();
    assert_eq!(s.differences()[1].1, Some(cold.max - bx.min));
    // Refused without a trace: a measurement or difference that isn't there, a statistic there is none of.
    let before = s.differences();
    for (id, p) in [
        ("measure.addDifference", json!({ "a": 3 })),
        ("measure.addDifference", json!({ "b": "Nobody" })),
        ("measure.addDifference", json!({ "ofA": "p95" })),
        ("measure.addDifference", json!({ "a": -1 })),
        ("measure.setDifference", json!({ "index": 3, "a": 0 })),
        ("measure.setDifference", json!({ "index": 0, "b": 9 })),
        ("measure.removeDifference", json!({ "index": 3 })),
        ("measure.removeDifference", json!({})),
    ] {
        assert!(s.run(id, &p).is_err(), "{id} {p}");
    }
    assert_eq!(s.differences(), before);
    // The JSON export: each difference by its measurements' names, the value in kelvin.
    let export: Value = serde_json::from_slice(&s.measurements_bytes(planck_engine::stats::StatsFormat::Json).unwrap()).unwrap();
    assert_eq!(export["unit"]["difference"], "kelvin");
    assert_eq!(export["differences"][2]["a"], "Hot");
    assert_eq!(export["differences"][2]["ofB"], "mean");
    assert_eq!(export["differences"][2]["difference"].as_f64().map(|v| v as f32), Some(hot.max - cold.max));
    // Removing a measurement removes its differences; the others keep theirs, wherever they now are in the list.
    assert_eq!(s.run("measure.remove", &json!({ "name": "Box" })).unwrap(), "Removed Box and its 2 differences");
    let left: Vec<String> = s.differences().iter().map(|(d, _)| d.label(&s.doc().unwrap().measurements)).collect();
    assert_eq!(left, ["Hot − Cold"]);
    assert_eq!(s.differences()[0].1, Some(hot.max - cold.max));
    s.run("measure.removeDifference", &json!({ "index": 0 })).unwrap();
    assert!(s.differences().is_empty());
    assert_eq!(s.disabled_reason("measure.removeDifference"), Some("There are no differences"));
    // Without differences, the export has none, nor their unit.
    let export: Value = serde_json::from_slice(&s.measurements_bytes(planck_engine::stats::StatsFormat::Json).unwrap()).unwrap();
    assert!(export.get("differences").is_none() && export["unit"].get("difference").is_none());
}

#[test]
fn formulas_take_names_work_in_the_unit_shown_and_go_with_what_they_use() {
    // 8 × 6, each pixel 20 °C + its column.
    let dir = temp_dir("formulas");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    // Without measurements, a formula can still be a number.
    assert_eq!(s.run("measure.addFormula", &json!({ "formula": "1 + 1" })).unwrap(), "Added the formula F1");
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1, 3, 2], "name": "Box" }, { "shape": [6.5, 2.5], "name": "Hot" }] })).unwrap();
    let read = |s: &Session, i: usize| s.doc().unwrap().measurements[i].read(&s.doc().unwrap().t).unwrap();
    let (bx, hot) = (read(&s, 0), read(&s, 1));
    s.run("measure.addFormula", &json!({ "name": "Spread", "formula": "box.max - BOX.min" })).unwrap();
    s.run("measure.addFormula", &json!({ "name": "Ratio", "formula": "Hot / Spread + f[0]" })).unwrap();
    let values = |s: &Session| s.formulas().iter().map(|f| f.value).collect::<Vec<_>>();
    let spread = f64::from(bx.max) - f64::from(bx.min);
    assert_eq!(values(&s), [Some(2.0), Some(spread), Some(f64::from(hot.max) / spread + 2.0)]);
    let texts: Vec<String> = s.formulas().iter().map(|f| f.text.clone()).collect();
    assert_eq!(texts, ["1 + 1", "Box.max - Box.min", "Hot / Spread + F1"], "shown with the names as they are");
    // In °F: temperatures as temperatures, the spread as a span.
    s.run("view.unit", &json!({ "unit": "f" })).unwrap();
    let f = s.formulas();
    assert!((f[1].value.unwrap() - spread * 1.8).abs() < 1e-9);
    assert!((f[2].value.unwrap() - ((f64::from(hot.max) * 1.8 + 32.0) / (spread * 1.8) + 2.0)).abs() < 1e-9);
    s.run("view.unit", &json!({ "unit": "c" })).unwrap();
    // A file of temperatures has no parameters: no value, not an error.
    s.run("measure.addFormula", &json!({ "formula": "Hot - reflected" })).unwrap();
    assert_eq!(s.formulas()[3].value, None);
    s.run("measure.removeFormula", &json!({ "index": 3 })).unwrap();
    // Renamed: the formulas follow.
    s.run("measure.rename", &json!({ "name": "Hot", "to": "Pipe" })).unwrap();
    assert_eq!(s.formulas()[2].text, "Pipe / Spread + F1");
    // A measurement may take a formula's name (added or renamed later): both are then shown by place.
    s.run("measure.rename", &json!({ "name": "Pipe", "to": "spread" })).unwrap();
    assert_eq!(s.formulas()[2].text, "m[1] / f[1] + F1");
    assert!(s.run("measure.addFormula", &json!({ "formula": "Spread" })).unwrap_err().contains("write m[i] or f[i]"));
    s.run("measure.rename", &json!({ "name": "spread", "to": "Pipe" })).unwrap();
    // Changed: only what is given; a formula reads only those above it.
    s.run("measure.setFormula", &json!({ "index": 1, "name": "Range" })).unwrap();
    assert_eq!(s.formulas()[2].text, "Pipe / Range + F1");
    s.run("measure.setFormula", &json!({ "index": 1, "formula": "Box.max - Box.mean" })).unwrap();
    assert_eq!(s.formulas()[1].value, Some(f64::from(bx.max) - f64::from(bx.mean)));
    let before = s.formulas();
    for (id, p) in [
        ("measure.addFormula", json!({})),
        ("measure.addFormula", json!({ "formula": "Nobody" })),
        ("measure.addFormula", json!({ "formula": "1", "name": "box" })),
        ("measure.addFormula", json!({ "formula": "1", "name": "range" })),
        ("measure.addFormula", json!({ "formula": "1", "name": "Air" })),
        ("measure.addFormula", json!({ "formula": 1 })),
        ("measure.setFormula", json!({ "index": 1, "formula": "Ratio" })),
        ("measure.setFormula", json!({ "index": 0, "formula": "f[0]" })),
        ("measure.setFormula", json!({ "index": 3, "name": "X" })),
        ("measure.setFormula", json!({ "index": 1, "name": "F1" })),
        ("measure.removeFormula", json!({ "index": 3 })),
        ("measure.removeFormula", json!({ "index": -1 })),
    ] {
        assert!(s.run(id, &p).is_err(), "{id} {p}");
    }
    assert_eq!(s.formulas(), before);
    // The JSON export: each by name, with its text and value, and the unit temperatures counted in.
    s.run("view.unit", &json!({ "unit": "k" })).unwrap();
    let export: Value = serde_json::from_slice(&s.measurements_bytes(planck_engine::stats::StatsFormat::Json).unwrap()).unwrap();
    assert_eq!(export["unit"]["formula"], "kelvin");
    assert_eq!(export["formulas"][2]["name"], "Ratio");
    assert_eq!(export["formulas"][2]["formula"], "Pipe / Range + F1");
    assert_eq!(export["formulas"][2]["value"].as_f64(), s.formulas()[2].value);
    // Removing a formula removes those that use it; removing a measurement, those that use it.
    assert_eq!(s.run("measure.removeFormula", &json!({ "index": 0 })).unwrap(), "Removed the formula F1 and the formula that uses it");
    assert_eq!(s.formulas().iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Range"]);
    s.run("measure.addFormula", &json!({ "formula": "Pipe" })).unwrap();
    s.run("measure.addFormula", &json!({ "formula": "Range * 2" })).unwrap();
    s.run("measure.addDifference", &json!({ "a": "Box", "b": "Pipe" })).unwrap();
    assert_eq!(s.run("measure.remove", &json!({ "name": "Box" })).unwrap(), "Removed Box and its difference, and the 2 formulas that use it");
    assert_eq!(s.formulas().iter().map(|f| (f.name.as_str(), f.text.as_str())).collect::<Vec<_>>(), [("F1", "Pipe")]);
    s.run("measure.removeFormula", &json!({ "index": 0 })).unwrap();
    assert_eq!(s.disabled_reason("measure.removeFormula"), Some("There are no formulas"));
    let export: Value = serde_json::from_slice(&s.measurements_bytes(planck_engine::stats::StatsFormat::Json).unwrap()).unwrap();
    assert!(export.get("formulas").is_none() && export["unit"].get("formula").is_none());
}

#[test]
fn parameters_without_a_number_where_unused_are_the_files_and_reuse_what_was_worked_out() {
    // A FLIR file made here whose window's temperature has no number: a window letting everything through, unused.
    let dir = temp_dir("nan-parameters");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.jpg");
    let b = fixture::Builder { window_c_none: true, ..fixture::Builder::gradient(12, 8, 10.0, 40.0) };
    std::fs::write(&file, b.jpeg()).unwrap();
    let mut s = opened(&file);
    let r = s.doc().unwrap().t.metadata.radiometry.unwrap();
    assert!(r.window_c.is_nan() && r.window_transmission == 1.0);
    assert!(s.doc().unwrap().stats.is_some(), "temperatures all the same");
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1, 4, 3] }] })).unwrap();
    // Asked again with nothing changed (every frame, in the viewer): what was worked out, not worked out anew.
    assert!(std::sync::Arc::ptr_eq(&s.readings(), &s.readings()));
    assert!(std::sync::Arc::ptr_eq(&s.histogram(Some(0), 8).unwrap(), &s.histogram(Some(0), 8).unwrap()));
    // The parameters are the file's, and saved and read back as they are.
    assert!(planck_thermogram::Radiometry::same_or_none(s.doc().unwrap().file_radiometry.as_ref(), Some(&r)));
    s.run("analysis.save", &Value::Null).unwrap();
    let again = opened(&file);
    assert_eq!(again.sidecar_state(), planck_engine::analysis::SidecarState::Applied);
    assert!(!again.unsaved());

    // A window that does take its temperature, without a number: no temperatures, but parameters left as the file
    // gave them are still saved (only parameters changed to ones that give none are refused).
    let file = dir.join("b.jpg");
    let b = fixture::Builder { window_c_none: true, stored_window_transmission: Some(0.9), ..fixture::Builder::gradient(12, 8, 10.0, 40.0) };
    std::fs::write(&file, b.jpeg()).unwrap();
    let mut s = opened(&file);
    assert!(s.doc().unwrap().t.metadata.radiometry.unwrap().problem().is_some());
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1, 4, 3] }] })).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
}

#[test]
fn a_histogram_follows_what_it_counts() {
    // 8 × 6, each pixel 20 °C + its column.
    let dir = temp_dir("histogram");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    let image = s.histogram(None, 8).unwrap();
    assert_eq!((image.lo, image.hi, image.counts.clone()), (20.0, 27.0, vec![6; 8]));
    assert!(std::sync::Arc::ptr_eq(&image, &s.histogram(None, 8).unwrap()), "asked again: the same");
    s.run("measure.add", &json!({ "items": [{ "shape": [1, 1, 3, 2], "name": "Box" }] })).unwrap();
    let h = s.histogram(Some(0), 3).unwrap();
    assert_eq!((h.lo, h.hi, h.counts.clone()), (21.0, 23.0, vec![2, 2, 2]));
    // Other bins, the box moved, another file: counted again.
    assert_eq!(s.histogram(Some(0), 1).unwrap().counts, vec![6]);
    s.run("measure.setShape", &json!({ "index": 0, "shape": [4, 1, 2, 2] })).unwrap();
    assert_eq!(s.histogram(Some(0), 3).unwrap().lo, 24.0);
    // The file changed and opened again in the same session: its new temperatures, not those kept from before.
    assert_eq!(s.histogram(None, 8).unwrap().lo, 20.0);
    tiff(&file, 8, 6, 30.0);
    s.open(&file, true).unwrap();
    assert_eq!(s.histogram(None, 8).unwrap().lo, 30.0);
    assert!(s.histogram(Some(5), 8).is_none(), "no such measurement");
}

#[test]
fn measurement_statistics_are_exported_as_csv_and_json() {
    let dir = temp_dir("stats");
    let _cleanup = Cleanup(dir.clone());
    // 8 × 6, each pixel 20 °C + its column.
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    assert!(s.run("export.measurements", &json!({"path": dir.join("none.csv")})).unwrap_err().contains("no measurements"));
    let items = json!([
        {"shape": [1, 1, 3, 2], "name": "Box"},
        {"shape": [5.5, 2.5], "name": "=1+1, \"x\""},
        {"shape": [[0, 0], [7, 0]], "name": "Edge"},
    ]);
    s.run("measure.add", &json!({ "items": items })).unwrap();
    // CSV, by its name: by hand, the box covers columns 1–3 of rows 1–2 (21, 22, 23 °C, twice).
    let csv = dir.join("m.csv");
    s.run("export.measurements", &json!({ "path": csv })).unwrap();
    let text = std::fs::read_to_string(&csv).unwrap();
    let lines: Vec<&str> = text.split("\r\n").collect();
    assert_eq!(lines[0], "name,kind,camera,pixels,min_celsius,max_celsius,mean_celsius,median_celsius,p5_celsius,p95_celsius,std_dev_k,variance_k2");
    // Sorted 21, 21, 22, 22, 23, 23: the median between ranks 2 and 3, the 5th percentile at rank 0.25, the 95th at
    // 4.75; deviations of −1, 0 and 1 twice: variance 4/6.
    assert_eq!(lines[1], "Box,box,false,6,21,23,22,22,21,23,0.8164966,0.6666667");
    // A name like a formula is taken as text, and one with the separator or quotes is quoted.
    assert_eq!(lines[2], "\"'=1+1, \"\"x\"\"\",spot,false,1,25,25,25,25,25,25,0,0");
    assert!(lines[3].starts_with("Edge,line,false,"), "{}", lines[3]);
    assert_eq!(lines.len(), 5, "a header, three rows and an empty end: {text:?}");
    // The same bytes as for a download.
    let bytes = s.measurements_bytes(planck_engine::stats::StatsFormat::Csv(Default::default())).unwrap();
    assert_eq!(std::fs::read(&csv).unwrap(), bytes);
    // A semicolon gives decimal commas; a tab, tabs.
    tiff(&file, 8, 6, 20.5);
    let mut s = opened(&file);
    s.run("measure.add", &json!({ "items": items })).unwrap();
    s.run("export.measurements", &json!({ "path": csv, "separator": "semicolon" })).unwrap();
    assert!(std::fs::read_to_string(&csv).unwrap().contains("\r\nBox;box;false;6;21,5;23,5;22,5;22,5;21,5;23,5;0,8164966;0,6666667\r\n"));
    s.run("export.measurements", &json!({ "path": dir.join("m.txt"), "format": "csv", "separator": "tab" })).unwrap();
    assert!(
        std::fs::read_to_string(dir.join("m.txt"))
            .unwrap()
            .contains("\r\nBox\tbox\tfalse\t6\t21.5\t23.5\t22.5\t22.5\t21.5\t23.5\t0.8164966\t0.6666667\r\n")
    );
    // JSON, by its name.
    let out = dir.join("m.json");
    s.run("export.measurements", &json!({ "path": out })).unwrap();
    let v: Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!(v["planck"], "measurements");
    assert_eq!(v["file"], json!({"name": "a.tiff", "width": 8, "height": 6}));
    assert_eq!(v["parameters"], Value::Null, "a TIFF holds temperatures, not raw values");
    // Its histogram: 21.5, 22.5 and 23.5 °C twice each, in the first, middle and last of 32 bins.
    let mut counts = [0; 32];
    (counts[0], counts[16], counts[31]) = (2, 2, 2);
    assert_eq!(
        v["measurements"][0],
        json!({
            "name": "Box", "kind": "box", "camera": false, "shape": [1.0, 1.0, 3.0, 2.0], "pixels": 6,
            "min": 21.5, "max": 23.5, "mean": 22.5, "median": 22.5, "p5": 21.5, "p95": 23.5, "stdDev": 0.8164966, "variance": 0.6666667,
            "histogram": {"lo": 21.5, "hi": 23.5, "counts": counts}
        })
    );
    // A spot's one temperature: one bin.
    assert_eq!(v["measurements"][1]["histogram"], json!({"lo": 25.5, "hi": 25.5, "counts": [1]}));
    assert_eq!(v["unit"]["stdDev"], "kelvin");
    assert_eq!(v["measurements"][1]["name"], "=1+1, \"x\"", "JSON keeps the name as it is");
    assert!(v["measurements"][0].get("uncertainty").is_none(), "none given");
    // A polygon drawn by hand: its kind, its shape as a saved analysis holds it, and the pixels it reads.
    s.run("measure.add", &json!({ "items": [{ "shape": { "polygon": [[1, 1], [4, 1], [4, 3], [1, 3]] }, "name": "Pg" }] })).unwrap();
    let d = s.doc().unwrap();
    let read = d.measurements.last().unwrap().read(&d.t).unwrap();
    let v: Value = serde_json::from_slice(&s.measurements_bytes(planck_engine::stats::StatsFormat::Json).unwrap()).unwrap();
    let pg = v["measurements"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((pg["kind"].as_str(), pg["pixels"].as_u64()), (Some("polygon"), Some(read.pixels as u64)));
    assert_eq!(pg["shape"], json!({ "polygon": [[1.0, 1.0], [4.0, 1.0], [4.0, 3.0], [1.0, 3.0]] }));
    assert!(read.pixels > 0);
    // Refused: a separator for JSON, an unknown format or name, and anything another export refuses.
    assert!(s.run("export.measurements", &json!({ "path": out, "separator": "tab" })).is_err());
    assert!(s.run("export.measurements", &json!({ "path": dir.join("m.png") })).is_err());
    assert!(s.run("export.measurements", &json!({ "path": out, "format": "xml" })).is_err());
    assert!(s.run("export.measurements", &json!({ "path": file, "format": "csv" })).unwrap_err().contains("open thermogram"));
}

#[test]
fn a_json_export_never_writes_over_a_saved_analysis_or_other_json() {
    let dir = temp_dir("stats-json");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    s.run("measure.add", &json!({"items": [{"shape": [1, 1]}]})).unwrap();
    let export = |s: &mut Session, p: &Path| s.run("export.measurements", &json!({ "path": p, "format": "json" }));
    // Its own saved analysis, before it exists and after, and any other's by its name.
    let sidecar = planck_engine::analysis::sidecar_path(&file);
    assert!(export(&mut s, &sidecar).unwrap_err().contains("saved analysis"));
    s.run("analysis.save", &json!({})).unwrap();
    let saved = std::fs::read(&sidecar).unwrap();
    assert!(export(&mut s, &sidecar).unwrap_err().contains("saved analysis"));
    assert_eq!(std::fs::read(&sidecar).unwrap(), saved);
    assert!(export(&mut s, &dir.join("B.JPG.PLANCK.JSON")).unwrap_err().contains("saved analysis"));
    // One saved under another name, and any other JSON file: only an export of this kind is replaced.
    let elsewhere = dir.join("site-visit.json");
    s.run("analysis.save", &json!({ "path": elsewhere })).unwrap();
    let other = dir.join("package.json");
    std::fs::write(&other, b"{\"name\": \"x\"}").unwrap();
    // One with the marker alone is not taken for an export.
    let marked = dir.join("marked.json");
    std::fs::write(&marked, b"{\"planck\": \"measurements\", \"notes\": \"mine\"}").unwrap();
    // Nor an array that would read as one, field by field.
    let array = dir.join("array.json");
    std::fs::write(&array, b"[\"measurements\", 1, []]").unwrap();
    for p in [&elsewhere, &other, &marked, &array] {
        let before = std::fs::read(p).unwrap();
        assert!(export(&mut s, p).unwrap_err().contains("not a planck measurements export"), "{}", p.display());
        assert_eq!(std::fs::read(p).unwrap(), before);
    }
    let out = dir.join("stats.json");
    export(&mut s, &out).unwrap();
    export(&mut s, &out).unwrap();
    // Nor through a link to a saved analysis, even one not there yet.
    #[cfg(unix)]
    for (link, target) in [("via.json", sidecar.clone()), ("later.json", dir.join("later.planck.json")), ("to-other.json", other.clone())] {
        let link = dir.join(link);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(export(&mut s, &link).is_err(), "{}", link.display());
    }
    assert_eq!(std::fs::read(&sidecar).unwrap(), saved);
    assert!(!dir.join("later.planck.json").exists());
    // Nor under a name without .json (Save Analysis As takes one), whatever the export: by what the file holds.
    let notes = dir.join("notes.txt");
    s.run("analysis.save", &json!({ "path": notes })).unwrap();
    let kept = std::fs::read(&notes).unwrap();
    for (id, params) in [
        ("export.measurements", json!({ "path": notes, "format": "json" })),
        ("export.measurements", json!({ "path": notes, "format": "csv" })),
        ("export.temperatures", json!({ "path": notes, "format": "csv" })),
    ] {
        assert!(s.run(id, &params).unwrap_err().contains("saved analysis"), "{id} {params}");
    }
    assert_eq!(std::fs::read(&notes).unwrap(), kept);
    // Also one edited by hand to give "planck" twice: the last counts, as when it is applied.
    let twice = dir.join("twice.txt");
    let text = String::from_utf8(kept.clone()).unwrap().replacen('{', "{\"planck\": \"x\",", 1);
    std::fs::write(&twice, &text).unwrap();
    assert!(s.run("export.measurements", &json!({ "path": twice, "format": "csv" })).unwrap_err().contains("saved analysis"));
    // Nor a .json link on to a thermogram's name, even one not there yet.
    #[cfg(unix)]
    {
        let link = dir.join("to-thermogram.json");
        std::os::unix::fs::symlink(dir.join("missing.BMT"), &link).unwrap();
        assert!(export(&mut s, &link).unwrap_err().contains("thermogram's name"));
        assert!(!dir.join("missing.BMT").exists());
    }
    // Nor a JSON export under another name linked on to a thermogram.
    #[cfg(unix)]
    {
        let other = dir.join("other.BMT");
        std::fs::write(&other, b"a thermogram").unwrap();
        let alias = dir.join("alias.txt");
        std::os::unix::fs::symlink(&other, &alias).unwrap();
        assert!(s.run("export.measurements", &json!({ "path": alias, "format": "json" })).unwrap_err().contains("thermogram's name"));
        assert_eq!(std::fs::read(&other).unwrap(), b"a thermogram");
    }
    // A file there that can't be read can't be told from a saved analysis: refused, by every export.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = dir.join("locked.csv");
        std::fs::write(&locked, &kept).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o200)).unwrap();
        // (Unless the tests run with the rights to read it anyway.)
        if std::fs::read(&locked).is_err() {
            let locked_json = dir.join("locked.json");
            std::fs::write(&locked_json, b"{}").unwrap();
            std::fs::set_permissions(&locked_json, std::fs::Permissions::from_mode(0o200)).unwrap();
            for (id, params) in [
                ("export.measurements", json!({ "path": locked })),
                ("export.temperatures", json!({ "path": locked })),
                ("export.measurements", json!({ "path": locked_json, "format": "json" })),
            ] {
                assert!(s.run(id, &params).unwrap_err().contains("cannot read"), "{id}");
            }
        }
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(std::fs::read(&locked).unwrap(), kept);
    }
    // Ordinary destinations stay writable: a large file (past what a saved analysis can be) is not read through.
    let big = dir.join("big.tif");
    std::fs::File::create(&big).unwrap().set_len(18 << 20).unwrap();
    s.run("export.temperatures", &json!({ "path": big })).unwrap();
    assert!(std::fs::metadata(&big).unwrap().len() < 18 << 20);
    // A CSV export still refuses every .json name.
    assert!(s.run("export.measurements", &json!({ "path": out, "format": "csv" })).unwrap_err().contains("saved analysis"));
}

#[test]
fn no_export_writes_over_a_camera_thermogram_under_another_name() {
    let dir = temp_dir("camera-alias");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    tiff(&file, 8, 6, 20.0);
    let mut s = opened(&file);
    s.run("measure.add", &json!({"items": [{"shape": [1, 1]}]})).unwrap();
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testfiles");
    // The camera's own formats, under any name: a hard link writes in place, whatever the name says.
    for (sample, alias) in [("flir_c2.jpg", "notes.txt"), ("infratec_varioscan-hr_camera-raw.irb", "render.png"), ("IR000574.BMT", "stats.csv")] {
        let copy = dir.join(sample);
        std::fs::copy(samples.join(sample), &copy).unwrap();
        let before = std::fs::read(&copy).unwrap();
        let alias = dir.join(alias);
        std::fs::hard_link(&copy, &alias).unwrap();
        let mut tries = vec![
            ("export.temperatures", json!({ "path": alias, "format": "csv" })),
            ("export.temperatures", json!({ "path": alias, "format": "tiff" })),
            ("export.measurements", json!({ "path": alias, "format": "json" })),
            ("export.measurements", json!({ "path": alias, "format": "csv" })),
        ];
        if alias.ends_with("render.png") {
            tries.push(("export.render", json!({ "path": alias })));
        }
        for (id, params) in tries {
            // (A JSON export under a thermogram's name is refused by that name first.)
            assert!(s.run(id, &params).unwrap_err().contains("thermogram"), "{sample}: {id} {params}");
        }
        assert_eq!(std::fs::read(&copy).unwrap(), before, "{sample}");
        std::fs::remove_file(&alias).unwrap();
    }
    // Recognised as the reader recognises them, not by the first bytes alone: a FLIR JPEG with many segments before
    // its thermal data, and a testo BMT whose container lies past the first megabyte, both still open, and are
    // both refused.
    let padded = |name: &str, pieces: usize, piece: usize| {
        let data = std::fs::read(samples.join(name)).unwrap();
        let mut out = data[..2].to_vec();
        for _ in 0..pieces {
            let len = u16::try_from(piece + 2).unwrap();
            out.extend_from_slice(&[0xFF, 0xFE]);
            out.extend_from_slice(&len.to_be_bytes());
            out.extend(std::iter::repeat_n(b' ', piece));
        }
        out.extend_from_slice(&data[2..]);
        out
    };
    for (name, bytes) in [("many-segments.txt", padded("flir_c2.jpg", 300, 1)), ("late-container.txt", padded("IR000574.BMT", 20, 60_000))] {
        assert!(Thermogram::from_bytes(&bytes).is_ok(), "{name} opens");
        let path = dir.join(name);
        std::fs::write(&path, &bytes).unwrap();
        assert!(s.run("export.temperatures", &json!({ "path": path, "format": "csv" })).unwrap_err().contains("camera's thermogram"), "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    // An older Testo BMT (a BMP preview and records) is refused under any name; an ordinary BMP is written over.
    for (name, bytes, camera) in
        [("t881.txt", fixture::Bmt881::ramp(4, 3, 10.0, 1.0).bytes(), true), ("plain.bmp.txt", fixture::bmp16(4, 3, false, |_, _| [9, 9, 9]), false)]
    {
        let path = dir.join(name);
        std::fs::write(&path, &bytes).unwrap();
        let r = s.run("export.temperatures", &json!({ "path": path, "format": "csv" }));
        if camera {
            assert!(r.unwrap_err().contains("camera's thermogram"), "{name}");
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        } else {
            r.unwrap();
        }
    }
    // planck's own exports are thermograms too, and are written over again as before.
    for name in ["t.tiff", "t.png"] {
        let out = dir.join(name);
        s.run("export.temperatures", &json!({ "path": out })).unwrap();
        s.run("export.temperatures", &json!({ "path": out })).unwrap();
        assert!(Thermogram::open(&out).is_ok(), "{name}");
    }
    // So is an ordinary photo, and a picture planck rendered.
    let photo = dir.join("photo.jpg");
    std::fs::write(&photo, b"\xFF\xD8\xFF\xE0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00\xFF\xD9").unwrap();
    s.run("export.render", &json!({ "path": photo })).unwrap();
    s.run("export.render", &json!({ "path": photo })).unwrap();
    // A photo whose comment merely holds the Testo marker text (no container a reader could read) stays writable.
    let mentions = dir.join("mentions.jpg");
    std::fs::write(&mentions, b"\xFF\xD8\xFF\xFE\x00\x0B <ToFo x \xFF\xD9").unwrap();
    assert!(Thermogram::from_bytes(&std::fs::read(&mentions).unwrap()).is_err());
    s.run("export.render", &json!({ "path": mentions })).unwrap();
}

#[test]
fn an_isotherm_shows_its_band_in_one_colour_and_goes_with_the_scale() {
    let dir = temp_dir("isotherm");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 40, 4, 0.0); // 0 … 39 °C across
    let mut s = opened(&a);
    let pixel = |s: &mut Session, x: usize| {
        s.update_picture().unwrap();
        let c = s.doc().unwrap().composite().unwrap();
        <[u8; 4]>::try_from(&c.rgba[x * 4..x * 4 + 4]).unwrap()
    };
    let palette = pixel(&mut s, 20);
    assert_eq!(s.view().isotherm, None, "off by default");
    // A band, both ends in it; green unless another colour is chosen.
    s.run("scale.isotherm", &json!({"from": 20, "to": 25})).unwrap();
    let green = [0, 255, 0, 255];
    assert_eq!((pixel(&mut s, 19) == green, pixel(&mut s, 20), pixel(&mut s, 25), pixel(&mut s, 26) == green), (false, green, green, false));
    assert_ne!(palette, green);
    // Left out: unchanged; null: open on that side; a colour as #rrggbb.
    s.run("scale.isotherm", &json!({"to": null, "colour": "#FF0080"})).unwrap();
    let i = s.view().isotherm.unwrap();
    assert_eq!((i.from, i.to, i.colour), (Some(20.0), None, [255, 0, 128]));
    assert_eq!(pixel(&mut s, 39), [255, 0, 128, 255]);
    // Before transparency: shown even past a threshold.
    s.run("scale.transparent", &json!({"above": 30})).unwrap();
    assert_eq!((pixel(&mut s, 35), pixel(&mut s, 5)[3]), ([255, 0, 128, 255], 255));
    s.run("scale.transparent", &json!({"above": null})).unwrap();
    // Refused, nothing changed: no end, an empty band, not a number, a colour not #rrggbb, off with a band.
    let before = s.view().isotherm;
    for bad in [
        json!({"from": null}),
        json!({"to": 10}),
        json!({"from": "warm"}),
        json!({"from": 1e39}),
        json!({"colour": "green"}),
        json!({"colour": "#00ff0"}),
        json!({"on": false, "from": 3}),
        json!({"on": "yes"}),
        json!({"from": 2e6}),
        json!({"to": -1e6}),
    ] {
        assert!(s.run("scale.isotherm", &bad).is_err(), "{bad}");
        assert_eq!(s.view().isotherm, before, "{bad}");
    }
    // Copied with the scale, pasted back; a scale copied without one (or by an earlier planck) switches it off.
    let copied = s.run("edit.copy", &json!({"what": "range"})).unwrap();
    assert!(copied.contains(r##""isotherm":{"colour":"#ff0080","from":20.0,"to":null}"##), "{copied}");
    s.run("scale.isotherm", &json!({"on": false})).unwrap();
    assert_eq!(s.view().isotherm, None);
    let off = s.run("edit.copy", &json!({"what": "range"})).unwrap();
    assert!(!off.contains("isotherm"), "{off}");
    s.run("edit.paste", &json!({ "text": copied })).unwrap();
    assert_eq!(s.view().isotherm, before);
    s.run("edit.paste", &json!({ "text": off })).unwrap();
    assert_eq!(s.view().isotherm, None);
    // All or nothing: a bad isotherm leaves the whole scale as it was.
    let view = *s.view();
    assert!(s.run("scale.set", &json!({"low": 0, "high": 10, "isotherm": {"from": 5, "to": 1}})).is_err());
    assert_eq!(*s.view(), view);
    // Switched on with only a colour (or nothing): 60 % to 80 % up the range, as the inspector's switch does.
    s.run("range.set", &json!({"low": 0, "high": 40})).unwrap();
    s.run("scale.isotherm", &json!({"colour": "#ffffff"})).unwrap();
    let i = s.view().isotherm.unwrap();
    assert_eq!((i.from, i.to, i.colour), (Some(24.0), Some(32.0), [255, 255, 255]));
    s.run("scale.isotherm", &json!({"on": false})).unwrap();
    s.run("scale.isotherm", &json!({})).unwrap();
    assert_eq!(s.view().isotherm.map(|i| (i.from, i.to)), Some((Some(24.0), Some(32.0))));
    s.run("scale.isotherm", &json!({"on": false})).unwrap();
    // Rendered as shown.
    s.run("scale.isotherm", &json!({"to": 0.5})).unwrap();
    s.export_render(&dir.join("r.png")).unwrap();
    assert_eq!(image::open(dir.join("r.png")).unwrap().to_rgba8().get_pixel(0, 0).0, green);
}
