//! The analysis saved beside a thermogram (`<file>.planck.json`): saved, reopened, refused.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use planck_engine::Session;
use planck_engine::analysis::{SidecarState, sidecar_path};
use planck_thermogram::measure::Shape;
use serde_json::{Value, json};

use super::{fixture, opened, temp_dir};

/// A radiometric file made here: a photo with its alignment, an atmosphere model, and two camera tools (a spot and
/// a box).
fn radiometric(dir: &Path, name: &str) -> PathBuf {
    let mut b = fixture::Builder::pattern_with_photo(40, 30, 2.0, (0.0, 0.0));
    b.realistic_atmosphere = true;
    b.tools = vec![
        fixture::Tool { shown: true, kind: 1, params: vec![5, 6], label: "1".into() },
        fixture::Tool { shown: true, kind: 2, params: vec![2, 2, 10, 8], label: "Box A".into() },
    ];
    let path = dir.join(name);
    std::fs::write(&path, b.jpeg()).unwrap();
    path
}

/// Everything a reader of the analysis compares: names, shapes and readings (bit for bit), the parameters, and the
/// colour scale and alignment.
fn state(s: &Session) -> Value {
    let d = s.doc().unwrap();
    let ms: Vec<Value> = d
        .measurements
        .iter()
        .map(|m| {
            let r = m.read(&d.t);
            json!([m.display_label(), format!("{:?}", m.shape), r.map(|r| [r.min.to_bits(), r.max.to_bits(), r.mean.to_bits()])])
        })
        .collect();
    let v = s.view();
    json!({
        "measurements": ms,
        "radiometry": format!("{:?}", d.t.metadata.radiometry),
        "celsius": d.t.celsius().iter().map(|c| c.to_bits()).collect::<Vec<_>>(),
        "view": format!(
            "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
            v.palette, v.auto_range, v.range, v.colours, v.below, v.above, v.isotherm, v.auto_align, v.shift
        ),
        "breaks": s.breaks(),
    })
}

#[test]
fn an_analysis_saved_comes_back_with_the_same_numbers() {
    let dir = temp_dir("analysis-round-trip");
    let path = radiometric(&dir, "wall.jpg");
    let mut s = opened(&path);
    assert!(!s.unsaved(), "nothing changed yet");
    let file_state = state(&s);
    for (id, p) in [
        (
            "measure.add",
            json!({"items": [
                {"shape": "20,20", "name": "Pipe"},
                {"shape": "3,3,12,9"},
                {"shape": "1,1;30,20"},
                {"shape": [[2, 2], [10, 20], [35, 25]], "name": "Path"},
            ]}),
        ),
        ("measure.setShape", json!({"name": "Sp1", "shape": "7,8"})),
        ("measure.rename", json!({"name": "Box A", "to": "Window"})),
        ("params.set", json!({"emissivity": 0.82, "reflected": 4.5, "distance": 3, "air": 12, "humidity": 70})),
        ("view.palette", json!({"palette": "inferno"})),
        ("range.set", json!({"low": 5.5, "high": 33.25})),
        ("scale.breaks", json!({"breaks": [10, 15.5, 30]})),
        ("scale.transparent", json!({"below": 6})),
        ("scale.isotherm", json!({"from": 25.5, "colour": "#FF00ff"})),
        ("align.auto", json!({"on": false})),
        ("align.shift", json!({"x": 2.5, "y": -1})),
    ] {
        s.run(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert!(s.unsaved(), "{id} changes the analysis");
    }
    let saved = state(&s);
    assert_ne!(saved, file_state);
    let msg = s.run("analysis.save", &Value::Null).unwrap();
    assert_eq!(msg, "Saved the analysis to wall.jpg.planck.json");
    assert!(!s.unsaved());
    assert!(sidecar_path(&path).is_file());
    // The thermogram itself is untouched (it would no longer match its fingerprint otherwise, too).
    assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(radiometric(&temp_dir("analysis-pristine"), "wall.jpg")).unwrap());

    // Opened again, by a new session: the same names, shapes, readings, parameters and colour scale.
    let mut again = Session::default();
    let status = again.open(&path, true).unwrap();
    assert!(status.ends_with("; analysis from wall.jpg.planck.json"), "{status}");
    assert_eq!(again.sidecar_state(), SidecarState::Applied);
    assert_eq!(state(&again), saved);
    assert!(!again.unsaved(), "as saved");
    // Saved again unchanged: the same text.
    let text = std::fs::read_to_string(sidecar_path(&path)).unwrap();
    assert_eq!(again.analysis_text().unwrap(), text);

    // Back to the file's own; the sidecar stays until saved again.
    again.run("analysis.revert", &Value::Null).unwrap();
    assert_eq!(state(&again), file_state);
    assert!(again.unsaved(), "differs from what was saved");
    assert_eq!(std::fs::read_to_string(sidecar_path(&path)).unwrap(), text);

    // Without sidecars, the file as read.
    let mut plain = Session::default();
    plain.set_read_sidecars(false);
    plain.open(&path, false).unwrap();
    assert_eq!(state(&plain), file_state);
}

#[test]
fn the_camera_measurements_are_marked_while_unchanged() {
    let dir = temp_dir("analysis-camera");
    let path = radiometric(&dir, "a.jpg");
    let mut s = opened(&path);
    s.run("measure.setShape", &json!({"name": "Box A", "shape": "3,3,10,8"})).unwrap();
    let v = s.analysis_json().unwrap();
    let ms = v["measurements"].as_array().unwrap();
    let camera: Vec<bool> = ms.iter().map(|m| m.get("camera") == Some(&Value::Bool(true))).collect();
    assert_eq!(camera, [true, false], "the spot as stored, the box moved: {ms:?}");
    // Removed, a camera measurement stays removed.
    s.run("measure.remove", &json!({"name": "Sp1"})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    let again = opened(&path);
    let names: Vec<String> = again.doc().unwrap().measurements.iter().map(|m| m.display_label()).collect();
    assert_eq!(names, ["Box A"]);
}

#[test]
fn a_range_following_the_image_still_follows_it() {
    let dir = temp_dir("analysis-auto");
    let path = radiometric(&dir, "a.jpg");
    let mut s = opened(&path);
    s.run("params.set", &json!({"emissivity": 0.6})).unwrap();
    assert!(s.view().auto_range);
    s.run("analysis.save", &Value::Null).unwrap();
    let again = opened(&path);
    assert!(again.view().auto_range);
    let st = again.doc().unwrap().stats.unwrap();
    assert_eq!(again.view().range, (st.min, st.max), "fitted to the recomputed temperatures");
}

/// The file's own state, after a sidecar was refused.
fn refused(path: &Path, why: &str) {
    let file_state = {
        let mut s = Session::default();
        s.set_read_sidecars(false);
        s.open(path, false).unwrap();
        state(&s)
    };
    let mut s = Session::default();
    let status = s.open(path, false).unwrap();
    match s.sidecar_state() {
        SidecarState::Refused(e) => assert!(e.contains(why), "{e:?} should say {why:?}"),
        other => panic!("{other:?}: {why}"),
    }
    assert!(status.contains("not applied"), "{status}");
    assert_eq!(state(&s), file_state, "nothing applied");
    assert!(!s.unsaved());
    // Not written over unless asked.
    let before = std::fs::read(sidecar_path(path)).unwrap();
    assert!(s.run("analysis.save", &Value::Null).unwrap_err().contains("Save analysis as… to that name"));
    assert_eq!(std::fs::read(sidecar_path(path)).unwrap(), before);
    s.run("analysis.save", &json!({"replace": true})).unwrap();
    assert_eq!(opened(path).sidecar_state(), SidecarState::Applied);
}

#[test]
fn an_analysis_for_another_image_or_version_is_refused_and_kept() {
    let dir = temp_dir("analysis-refused");
    let a = radiometric(&dir, "a.jpg");
    let mut s = opened(&a);
    s.run("measure.add", &json!({"items": [{"shape": "4,4"}]})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    let text = std::fs::read_to_string(sidecar_path(&a)).unwrap();

    // Another image (other temperatures), with this one's sidecar.
    let mut b = fixture::Builder::gradient(40, 30, 0.0, 50.0);
    b.realistic_atmosphere = true;
    let other = dir.join("b.jpg");
    std::fs::write(&other, b.jpeg()).unwrap();
    std::fs::write(sidecar_path(&other), &text).unwrap();
    refused(&other, "saved for another image");

    // A newer version; then one that isn't an analysis.
    for (name, t, why) in [
        ("v2.jpg", text.replace("\"version\": 1", "\"version\": 2"), "version 2"),
        ("junk.jpg", "{\"cmd\":\"params.set\"}".to_owned(), "not a planck analysis"),
        ("trunc.jpg", text.get(..text.len() / 2).unwrap().to_owned(), "not a planck analysis"),
        ("key.jpg", text.replace("\"scale\"", "\"scales\""), "unknown key"),
    ] {
        let p = dir.join(name);
        std::fs::copy(&a, &p).unwrap();
        std::fs::write(sidecar_path(&p), t).unwrap();
        refused(&p, why);
    }

    // Parameters for a file of finished temperatures.
    let tiff = dir.join("plain.tiff");
    super::tiff(&tiff, 40, 30, 10.0);
    let mut s = opened(&tiff);
    s.run("analysis.save", &Value::Null).unwrap();
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(sidecar_path(&tiff)).unwrap()).unwrap();
    v["parameters"] = json!({"emissivity": 0.5});
    std::fs::write(sidecar_path(&tiff), v.to_string()).unwrap();
    refused(&tiff, "finished temperatures");
}

#[test]
fn hostile_sidecars_are_refused_without_a_crash() {
    let dir = temp_dir("analysis-hostile");
    let path = radiometric(&dir, "a.jpg");
    let mut s = opened(&path);
    s.run("measure.add", &json!({"items": [{"shape": "4,4,5,5"}, {"shape": [[1, 1], [2, 9], [30, 3]]}]})).unwrap();
    s.run("scale.breaks", &json!({"breaks": [12, 18]})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    let good: Value = serde_json::from_str(&std::fs::read_to_string(sidecar_path(&path)).unwrap()).unwrap();
    let file_state = {
        let mut f = Session::default();
        f.set_read_sidecars(false);
        f.open(&path, false).unwrap();
        state(&f)
    };
    // The good sidecar with one value replaced, or added where missing.
    let set = |pointer: &str, v: Value| {
        let mut g = good.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        match g.pointer_mut(parent).unwrap() {
            Value::Object(o) => {
                o.insert(key.to_owned(), v);
            }
            Value::Array(a) => a[key.parse::<usize>().unwrap()] = v,
            _ => unreachable!(),
        }
        g.to_string()
    };
    // A risk setting, with a climate for it to go with.
    let with_climate = |risk: Value| {
        let mut g: Value = serde_json::from_str(&set("/climate", json!({ "air": 20, "humidity": 50, "outside": 0 }))).unwrap();
        g["risk"] = risk;
        g.to_string()
    };
    let many: Vec<Value> = (0..600).map(|i| json!({"name": format!("S{i}"), "shape": [1, 1]})).collect();
    // An emissivity image of the file's size, its values as given (each a 32-bit float), packed as an analysis holds
    // them; `bytes` packs any bytes.
    let (w, h) = (good["file"]["width"].as_u64().unwrap() as usize, good["file"]["height"].as_u64().unwrap() as usize);
    let bytes = |b: &[u8]| base64(&miniz_oxide::deflate::compress_to_vec_zlib(b, 6));
    let floats = |v: f32| bytes(&(0..w * h).flat_map(|_| v.to_le_bytes()).collect::<Vec<u8>>());
    let image = |values: String| json!({ "name": "e.tif", "width": w, "height": h, "values": values });
    let deep = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
    let cases = [
        set("/measurements/0/shape", json!([1e300, 2, 3, 4])),
        set("/measurements/0/shape", json!(["NaN", 1])),
        set("/measurements/0/shape", json!([500, 500])),
        set("/measurements/0/shape", json!({"ellipse": [500, 500, 505, 505]})),
        set("/measurements/0/shape", json!({"ellipse": [1, 1, 5]})),
        set("/measurements/0/shape", json!({"ellipse": [5, 5, 5, 10]})),
        set("/measurements/0/shape", json!({"ellipse": [-0.25, -0.25, 0.25, 0.25]})),
        set("/measurements/0/shape", json!({"polygon": [[1, 1], [5, 1], [3, 1]]})),
        set("/measurements/0/shape", json!({"ellipse": [1, 1, 5, 5], "polygon": [[1, 1], [5, 1], [3, 4]]})),
        set("/measurements/0/shape", json!({"polygon": [[1, 1], [5, 1]]})),
        set("/measurements/0/shape", json!({"polygon": [[1, 1], [5, 1], ["x", 4]]})),
        set("/measurements/0/shape", json!({"polygon": [[500, 500], [505, 500], [503, 504]]})),
        set("/measurements/0/shape", json!({"polygon": Value::Array((0..25000).map(|i| json!([i % 30, 1 + i % 3])).collect())})),
        set("/measurements/0/shape", json!({"circle": [1, 1, 5]})),
        set("/measurements/0/name", json!("")),
        set("/measurements/0/name", json!("A\u{0}B")),
        set("/measurements/1/name", good["measurements"][0]["name"].clone()),
        set("/measurements", Value::Array(many)),
        set("/measurements/1/shape", Value::Array((0..5000).map(|i| json!([i % 30, 1])).collect())),
        set("/scale/breaks", json!([30, 10])),
        set("/scale/breaks", Value::Array((0..100).map(|i| json!(i)).collect())),
        set("/scale/colours", json!(3)),
        set("/scale/palette", json!("no-such")),
        set("/scale/below", json!("warm")),
        set("/scale/auto", json!("yes")),
        set("/parameters/emissivity", json!(7)),
        set("/parameters/emissivity", json!("0.5")),
        set("/parameters/reflected", json!(-500)),
        set("/alignment/shift", json!([1])),
        set("/file/width", json!(41)),
        set("/version", json!(-1)),
        set("/climate", json!({ "air": 20 })),
        set("/climate", json!({ "air": 20, "humidity": 0 })),
        set("/climate", json!({ "air": 20, "humidity": 1e300 })),
        set("/climate", json!({ "air": -1e300, "humidity": 50 })),
        set("/climate", json!({ "air": "20", "humidity": 50 })),
        set("/climate", json!({ "air": 20, "humidity": 50, "extra": 1 })),
        set("/climate", json!([20, 50])),
        set("/climate", json!({ "air": 20, "humidity": 50, "outside": 19.5 })),
        set("/climate", json!({ "air": 20, "humidity": 50, "outside": -60 })),
        set("/climate", json!({ "air": 20, "humidity": 50, "outside": "0" })),
        set("/risk", json!({ "humidity": 80 })),
        with_climate(json!({ "humidity": 40 })),
        with_climate(json!({ "humidity": 1e300 })),
        with_climate(json!({ "frsi": 1 })),
        with_climate(json!({ "frsi": 0 })),
        with_climate(json!({ "frsi": "0.7" })),
        with_climate(json!({ "show": "yes" })),
        with_climate(json!({ "show": true, "colour": "#00ffff" })),
        with_climate(json!(80)),
        set("/emissivityImage", image("not base64!".to_owned())),
        set("/emissivityImage", image(base64(b"not zlib at all"))),
        set("/emissivityImage", image(bytes(&[0; 7]))),
        set("/emissivityImage", image(bytes(&vec![0; w * h * 4 + 4]))),
        set("/emissivityImage", image(floats(f32::NAN))),
        set("/emissivityImage", image(floats(1.5))),
        set("/emissivityImage", image(floats(0.001))),
        set("/emissivityImage", image(floats(f32::INFINITY))),
        set("/emissivityImage", json!({ "name": "e.tif", "width": 1u64 << 40, "height": 1u64 << 40, "values": floats(0.5) })),
        set("/emissivityImage", json!({ "name": "e.tif", "width": w, "height": h, "values": floats(0.5), "colour": 1 })),
        set("/emissivityImage", json!([0.5])),
        deep,
        "null".to_owned(),
        "\u{feff}{}".to_owned(),
    ];
    for (i, text) in cases.iter().enumerate() {
        std::fs::write(sidecar_path(&path), text).unwrap();
        let r = catch_unwind(AssertUnwindSafe(|| {
            let mut s = Session::default();
            s.open(&path, false).unwrap();
            (s.sidecar_state(), state(&s))
        }));
        let (st, got) = r.unwrap_or_else(|_| panic!("case {i} panicked"));
        assert!(matches!(st, SidecarState::Refused(_)), "case {i}: {st:?}");
        assert_eq!(got, file_state, "case {i}: nothing applied");
    }
    // Too large to read.
    std::fs::write(sidecar_path(&path), vec![b' '; (planck_engine::analysis::MAX_LEN + 1) as usize]).unwrap();
    let mut s = Session::default();
    s.open(&path, false).unwrap();
    assert!(matches!(s.sidecar_state(), SidecarState::Refused(e) if e.contains("too large")));
}

#[test]
fn files_given_as_bytes_take_their_sidecar_and_save_as_a_download() {
    let dir = temp_dir("analysis-bytes");
    let path = radiometric(&dir, "a.jpg");
    let mut s = opened(&path);
    s.run("measure.add", &json!({"items": [{"shape": "9,9", "name": "Here"}]})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    let saved = state(&s);
    let (data, side) = (std::fs::read(&path).unwrap(), std::fs::read(sidecar_path(&path)).unwrap());

    let mut web = Session::default();
    web.open_files(vec![("a.jpg.planck.json".into(), side.clone()), ("a.jpg".into(), data.clone())]).unwrap();
    assert_eq!(web.sidecar_state(), SidecarState::Applied);
    assert_eq!(state(&web), saved);
    assert_eq!(web.position(), Some((0, 1)), "a sidecar is not a file to browse");
    // Saved as a download: the bytes a file gets; there is no folder to write to.
    web.run("measure.remove", &json!({"name": "Here"})).unwrap();
    assert!(web.unsaved());
    assert!(web.run("analysis.save", &Value::Null).is_err());
    let (name, bytes) = web.analysis_download().unwrap();
    assert_eq!(name, "a.jpg.planck.json");
    assert_eq!(String::from_utf8(bytes).unwrap(), web.analysis_text().unwrap());
    assert!(!web.unsaved());

    // Without its sidecar, the file as read.
    let mut alone = Session::default();
    alone.open_files(vec![("a.jpg".into(), data)]).unwrap();
    assert_eq!(alone.sidecar_state(), SidecarState::None);
    assert!(alone.doc().unwrap().measurements.iter().all(|m| !matches!(m.shape, Shape::Spot { x, .. } if x == 9.0)));
}

#[test]
fn an_analysis_saved_elsewhere_is_applied_by_hand() {
    let dir = temp_dir("analysis-elsewhere");
    let other = temp_dir("analysis-elsewhere-out");
    let path = radiometric(&dir, "a.jpg");
    let mut s = opened(&path);
    s.run("measure.add", &json!({"items": [{"shape": "9,9", "name": "Here"}]})).unwrap();
    let saved = state(&s);
    let to = other.join("kept.planck.json");
    s.run("analysis.save", &json!({"path": to.to_str().unwrap()})).unwrap();
    assert!(!s.unsaved(), "saved, if elsewhere");
    assert!(!sidecar_path(&path).exists(), "nothing written beside the file");
    // Not found when the file opens; applied by hand.
    let mut again = opened(&path);
    assert_eq!(again.sidecar_state(), SidecarState::None);
    again.run("analysis.apply", &json!({"path": to.to_str().unwrap()})).unwrap();
    assert_eq!(state(&again), saved);

    // A sidecar that wasn't applied, written over when its place is chosen by name: what the folder holds now.
    std::fs::write(sidecar_path(&path), "not json").unwrap();
    let mut s = opened(&path);
    assert!(matches!(s.sidecar_state(), SidecarState::Refused(_)));
    s.run("analysis.save", &json!({"path": sidecar_path(&path).to_str().unwrap()})).unwrap();
    assert_eq!(s.sidecar_state(), SidecarState::Applied);
    assert_eq!(opened(&path).sidecar_state(), SidecarState::Applied);
}

#[test]
fn a_sidecar_renamed_by_a_browser_finds_its_image() {
    let dir = temp_dir("analysis-renamed");
    let a = radiometric(&dir, "a.jpg");
    let mut s = opened(&a);
    s.run("measure.add", &json!({"items": [{"shape": "9,9", "name": "Here"}]})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    let saved = state(&s);
    let side = std::fs::read(sidecar_path(&a)).unwrap();
    // Another image, given with it.
    let mut b = fixture::Builder::gradient(40, 30, 0.0, 50.0);
    b.realistic_atmosphere = true;
    let b = b.jpeg();
    let given = |name: &str| {
        vec![("a.jpg.planck (1).json".to_owned(), side.clone()), (name.to_owned(), std::fs::read(&a).unwrap()), ("b.jpg".to_owned(), b.clone())]
    };
    let mut web = Session::default();
    web.open_files(given("a.jpg")).unwrap();
    assert_eq!(web.sidecar_state(), SidecarState::Applied);
    assert_eq!(state(&web), saved);
    // The other file isn't given it.
    web.run("file.next", &Value::Null).unwrap();
    super::settle(&mut web);
    assert_eq!(planck_engine::file_name(&web.doc().unwrap().path), "b.jpg");
    assert_eq!(web.sidecar_state(), SidecarState::None);
    // Renamed image too: the fingerprint still pairs them.
    let mut web = Session::default();
    web.open_files(given("copy.jpg")).unwrap();
    assert_eq!(planck_engine::file_name(&web.doc().unwrap().path), "b.jpg", "first by name");
    web.run("file.next", &Value::Null).unwrap();
    super::settle(&mut web);
    assert_eq!(planck_engine::file_name(&web.doc().unwrap().path), "copy.jpg");
    assert_eq!(web.sidecar_state(), SidecarState::Applied);
}

#[test]
fn an_analysis_stays_with_its_file() {
    let dir = temp_dir("analysis-scale");
    let (a, b) = (dir.join("a.tiff"), dir.join("b.tiff"));
    super::tiff(&a, 20, 10, 10.0);
    super::tiff(&b, 20, 10, 15.0);
    // a.tiff's analysis has a range and colours of its own.
    let mut s = opened(&a);
    s.run("range.set", &json!({"low": 12, "high": 14})).unwrap();
    s.run("scale.steps", &json!({"n": 4})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();

    let mut s = opened(&a);
    assert_eq!((s.view().range, s.view().colours), ((12.0, 14.0), 4));
    // The next file, without one, shows the session's scale, not a.tiff's; its own is that.
    s.run("file.next", &Value::Null).unwrap();
    super::settle(&mut s);
    assert_eq!(planck_engine::file_name(&s.doc().unwrap().path), "b.tiff");
    assert!(s.view().auto_range && s.view().colours == 0, "{:?}", s.view());
    s.run("analysis.revert", &Value::Null).unwrap();
    assert!(s.view().auto_range && s.view().colours == 0);
    // A choice made after the analysis was applied goes on to the next file; what it set and nobody changed
    // doesn't.
    let mut s = opened(&a);
    s.run("view.palette", &json!({"palette": "inferno"})).unwrap();
    s.run("file.next", &Value::Null).unwrap();
    super::settle(&mut s);
    assert_eq!(format!("{:?}", s.view().palette), "Inferno");
    assert!(s.view().auto_range && s.view().colours == 0);

    // A range set by hand, then a file whose analysis follows the image, whose range then moves with new
    // parameters: the range by hand comes back on the next file.
    let r = radiometric(&dir, "r.jpg");
    let mut s = opened(&r);
    s.run("analysis.save", &Value::Null).unwrap();
    let mut s = opened(&b);
    s.run("range.set", &json!({"low": 20, "high": 30})).unwrap();
    s.run("file.open", &json!({"path": r.to_str().unwrap()})).unwrap();
    super::settle(&mut s);
    assert!(s.view().auto_range, "the analysis follows the image");
    s.run("params.set", &json!({"emissivity": 0.5})).unwrap();
    s.run("file.open", &json!({"path": a.to_str().unwrap()})).unwrap();
    super::settle(&mut s);
    s.run("analysis.revert", &Value::Null).unwrap();
    s.run("file.next", &Value::Null).unwrap();
    super::settle(&mut s);
    assert_eq!(planck_engine::file_name(&s.doc().unwrap().path), "b.tiff");
    assert!(!s.view().auto_range && s.view().range == (20.0, 30.0), "{:?}", s.view());
}

#[test]
fn a_change_made_while_another_file_is_read_is_kept() {
    let dir = temp_dir("analysis-while-reading");
    let (a, b) = (dir.join("a.tiff"), dir.join("b.tiff"));
    super::tiff(&a, 20, 10, 10.0);
    super::tiff(&b, 20, 10, 15.0);
    let mut s = opened(&a);
    // Nothing to save when the next file is asked for; a spot added while it is read.
    s.run("file.next", &Value::Null).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": "3,3", "name": "Here"}]})).unwrap();
    super::settle(&mut s);
    assert_eq!(planck_engine::file_name(&s.doc().unwrap().path), "a.tiff", "{}", s.status);
    assert!(s.status.contains("b.tiff not opened"), "{}", s.status);
    assert!(s.unsaved());
}

#[test]
fn saving_never_writes_a_thermogram_or_a_file_already_there() {
    let dir = temp_dir("analysis-safe-save");
    let path = radiometric(&dir, "a.jpg");
    let mut s = opened(&path);
    // Another thermogram by name, or the open one: refused, untouched.
    let other = radiometric(&dir, "b.jpg");
    let before = std::fs::read(&other).unwrap();
    for to in [&other, &path] {
        assert!(s.run("analysis.save", &json!({"path": to.to_str().unwrap()})).is_err());
    }
    assert_eq!(std::fs::read(&other).unwrap(), before);
    // Nor a BMP under a sidecar's name: an older Testo BMT, or an ordinary picture.
    for (name, bytes) in
        [("t881.planck.json", fixture::Bmt881::ramp(4, 3, 10.0, 1.0).bytes()), ("plain.planck.json", fixture::bmp16(4, 3, false, |_, _| [9, 9, 9]))]
    {
        let to = dir.join(name);
        std::fs::write(&to, &bytes).unwrap();
        let e = s.run("analysis.save", &json!({"path": to.to_str().unwrap()})).unwrap_err();
        assert!(e.contains("it is a thermogram or an image"), "{name}: {e}");
        assert_eq!(std::fs::read(&to).unwrap(), bytes, "{name}");
        std::fs::remove_file(&to).unwrap();
    }
    // A file by the old temporary name stays as it was; nothing else is left beside the sidecar.
    let lookalike = dir.join("a.jpg.planck.json.tmp");
    std::fs::write(&lookalike, b"mine").unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    assert_eq!(std::fs::read(&lookalike).unwrap(), b"mine");
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["a.jpg", "a.jpg.planck.json", "a.jpg.planck.json.tmp", "b.jpg"]);
}

#[test]
fn a_humidity_typed_comes_back_bit_for_bit() {
    let dir = temp_dir("analysis-humidity");
    let path = radiometric(&dir, "a.jpg");
    for h in [33.33333333333, 12.3456789, 37.0, 0.1, 99.99999999] {
        let mut s = opened(&path);
        s.run("params.set", &json!({"humidity": h})).unwrap();
        let shown = state(&s);
        s.run("analysis.save", &Value::Null).unwrap();
        assert_eq!(state(&opened(&path)), shown, "humidity {h}");
    }
}

#[test]
fn moved_ellipses_and_camera_names_alike_come_back() {
    let dir = temp_dir("analysis-ellipse");
    let mut b = fixture::Builder::pattern_with_photo(40, 30, 2.0, (0.0, 0.0));
    b.tools = vec![
        fixture::Tool { shown: true, kind: 1, params: vec![5, 6], label: "1".into() },
        fixture::Tool { shown: true, kind: 1, params: vec![20, 15], label: "1".into() },
        fixture::Tool { shown: true, kind: 3, params: vec![0, 0, 4, 4, 14, 12], label: "1".into() },
    ];
    let path = dir.join("e.jpg");
    std::fs::write(&path, b.jpeg()).unwrap();
    let mut s = opened(&path);
    let shapes = |s: &Session| s.doc().unwrap().measurements.iter().map(|m| format!("{} {:?}", m.display_label(), m.shape)).collect::<Vec<_>>();
    assert_eq!(shapes(&s).len(), 3, "{:?}", shapes(&s));
    let i = s.doc().unwrap().measurements.iter().position(|m| matches!(m.shape, Shape::Ellipse { .. })).unwrap();
    s.drag_shape(i, Shape::Ellipse { x1: 6.0, y1: 5.0, x2: 16.0, y2: 13.0 }).unwrap();
    let before = shapes(&s);
    s.run("analysis.save", &Value::Null).unwrap();
    let s = opened(&path);
    assert_eq!(s.sidecar_state(), SidecarState::Applied, "{}", s.status);
    assert_eq!(shapes(&s), before);
    // A camera spot of a name the file uses twice, dragged: still read back.
    let mut s = opened(&path);
    let i = s.doc().unwrap().measurements.iter().position(|m| matches!(m.shape, Shape::Spot { .. })).unwrap();
    s.drag_shape(i, Shape::Spot { x: 8.5, y: 9.5 }).unwrap();
    let before = shapes(&s);
    s.run("analysis.save", &Value::Null).unwrap();
    let s = opened(&path);
    assert_eq!(s.sidecar_state(), SidecarState::Applied, "{}", s.status);
    assert_eq!(shapes(&s), before);
    // A name used no more often than the file uses it: El1 once, Sp1 twice.
    let side = sidecar_path(&path);
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&side).unwrap()).unwrap();
    let named = |n: &str| saved["measurements"].as_array().unwrap().iter().find(|m| m["name"] == json!(n)).unwrap().clone();
    let (el, sp) = (named("El1"), named("Sp1"));
    let mine = json!({"name": "El1", "shape": [9.0, 9.0]});
    for list in [vec![mine.clone(), el.clone()], vec![el, mine], vec![sp.clone(), sp.clone(), sp]] {
        let mut v = saved.clone();
        v["measurements"] = Value::Array(list);
        std::fs::write(&side, v.to_string()).unwrap();
        let s = opened(&path);
        assert!(matches!(s.sidecar_state(), SidecarState::Refused(ref why) if why.contains("two measurements")), "{:?}", s.sidecar_state());
    }
}

#[cfg(unix)]
#[test]
fn a_sidecar_that_is_no_file_is_refused_without_waiting() {
    let dir = temp_dir("analysis-fifo");
    let path = radiometric(&dir, "f.jpg");
    let side = sidecar_path(&path);
    assert!(std::process::Command::new("mkfifo").arg(&side).status().unwrap().success());
    let s = opened(&path);
    assert!(matches!(s.sidecar_state(), SidecarState::Refused(ref why) if why.contains("not a file")), "{:?}", s.sidecar_state());
}

#[test]
fn what_planck_could_not_read_back_or_must_not_replace_is_not_saved() {
    let dir = temp_dir("analysis-not-saved");
    let (a, b) = (dir.join("a.tiff"), dir.join("b.tiff"));
    super::tiff(&a, 20, 10, 10.0);
    super::tiff(&b, 20, 10, 15.0);
    // A range end the reader refuses: not saved, still unsaved.
    let mut s = opened(&a);
    s.run("range.set", &json!({"low": 0, "high": 1_000_000})).unwrap();
    let e = s.run("analysis.save", &Value::Null).unwrap_err();
    assert!(e.contains("couldn't read this analysis back"), "{e}");
    assert!(s.unsaved() && !sidecar_path(&a).exists());
    // Another thermogram under a sidecar's kind of name is never replaced, even when asked to.
    let disguised = dir.join("archive.json");
    std::fs::copy(&b, &disguised).unwrap();
    let mut s = opened(&a);
    s.run("measure.add", &json!({"items": [{"shape": "3,3"}]})).unwrap();
    let e = s.run("analysis.save", &json!({"path": disguised.to_str().unwrap(), "replace": true})).unwrap_err();
    assert!(e.contains("thermogram"), "{e}");
    assert_eq!(std::fs::read(&disguised).unwrap(), std::fs::read(&b).unwrap());
    // A sidecar this session never read (opened without sidecars) is kept by a plain save; replace writes it.
    std::fs::write(sidecar_path(&a), "{}").unwrap();
    let mut s = Session::default();
    s.set_read_sidecars(false);
    s.open(&a, false).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": "3,3"}]})).unwrap();
    let e = s.run("analysis.save", &Value::Null).unwrap_err();
    assert!(e.contains("opened without it"), "{e}");
    assert_eq!(std::fs::read_to_string(sidecar_path(&a)).unwrap(), "{}");
    s.run("analysis.save", &json!({"replace": true})).unwrap();
    assert_eq!(opened(&a).sidecar_state(), SidecarState::Applied);
    // Its own sidecar applied by hand counts as read.
    let mut s = Session::default();
    s.set_read_sidecars(false);
    s.open(&a, false).unwrap();
    s.run("analysis.apply", &json!({"path": sidecar_path(&a).to_str().unwrap()})).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": "4,4"}]})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
}

#[test]
fn a_refusal_quotes_little_of_a_sidecar() {
    let dir = temp_dir("analysis-quote");
    let path = radiometric(&dir, "a.jpg");
    let mut s = opened(&path);
    s.run("analysis.save", &Value::Null).unwrap();
    let good: Value = serde_json::from_str(&std::fs::read_to_string(sidecar_path(&path)).unwrap()).unwrap();
    let long = "x".repeat(1_000_000);
    let mut cases = Vec::new();
    let mut v = good.clone();
    v["file"]["name"] = json!(long);
    v["file"]["width"] = json!(1);
    cases.push(v);
    let mut v = good.clone();
    v[long.as_str()] = json!(1);
    cases.push(v);
    let mut v = good.clone();
    v["measurements"] = json!([{"name": long, "shape": [-5, -5]}]);
    cases.push(v);
    let mut v = good.clone();
    v["scale"]["palette"] = json!(long);
    cases.push(v);
    // Not refused for their size: out of range, or of the wrong type.
    for (key, value) in [("low", json!(1e39)), ("below", json!(5e9))] {
        let mut v = good.clone();
        v["scale"]["auto"] = json!(false);
        v["scale"]["low"] = json!(0);
        v["scale"]["high"] = json!(10);
        v["scale"][key] = value;
        cases.push(v);
    }
    let mut v = good.clone();
    v["savedBy"] = json!(5);
    cases.push(v);
    for (i, v) in cases.iter().enumerate() {
        std::fs::write(sidecar_path(&path), v.to_string()).unwrap();
        let mut s = Session::default();
        let status = s.open(&path, false).unwrap();
        assert!(matches!(s.sidecar_state(), SidecarState::Refused(_)), "case {i}");
        assert!(status.len() < 400, "case {i}: {} bytes", status.len());
    }
}

#[test]
fn uncertainties_follow_an_analysis_and_a_refused_one_leaves_the_map_on() {
    let dir = temp_dir("analysis-uncertainty");
    let path = radiometric(&dir, "u.jpg");
    let to = dir.join("low.planck.json");
    let mut s = opened(&path);
    s.run("params.set", &json!({"emissivity": 0.5})).unwrap();
    s.run("analysis.save", &json!({"path": to.to_str().unwrap()})).unwrap();
    let mut s = opened(&path);
    s.run("params.uncertainty", &json!({"emissivity": 0.02})).unwrap();
    s.run("view.uncertaintyMap", &json!({"on": true})).unwrap();
    let u = |s: &Session| {
        let d = s.doc().unwrap();
        d.propagation.as_ref().unwrap().at(&d.t, 20, 15).unwrap().combined_k
    };
    let before = u(&s);
    // Applied: the uncertainties are propagated under its parameters (a lower emissivity, less certain).
    s.run("analysis.apply", &json!({"path": to.to_str().unwrap()})).unwrap();
    assert!(u(&s) > before, "{} vs {before}", u(&s));
    assert!(s.view().uncertainty_map);
    // Refused part way (parameters that leave no temperatures): all as it was, the map too.
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&to).unwrap()).unwrap();
    v["parameters"]["emissivity"] = json!(0.01);
    v["parameters"]["distance"] = json!(5000.0);
    v["parameters"]["humidity"] = json!(100.0);
    let bad = dir.join("bad.planck.json");
    std::fs::write(&bad, v.to_string()).unwrap();
    let was = u(&s);
    let e = s.run("analysis.apply", &json!({"path": bad.to_str().unwrap()})).unwrap_err();
    assert!(e.contains("emperatures"), "{e}");
    assert_eq!(u(&s), was);
    assert!(s.view().uncertainty_map, "the map stays on");
}

#[test]
fn the_uncertainty_map_stays_on_when_a_sidecar_makes_the_uncertainties_apply() {
    // Only the window's temperature is uncertain: the file has no window, its sidecar has one.
    let dir = temp_dir("analysis-uncertainty-window");
    let path = radiometric(&dir, "w.jpg");
    let mut s = opened(&path);
    s.run("params.set", &json!({"window": 0.8})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    s.run("params.uncertainty", &json!({"windowTemperature": 2})).unwrap();
    s.run("view.uncertaintyMap", &json!({"on": true})).unwrap();
    // Opened again: the file's own parameters (no window) don't take it, the sidecar's do, and the map stays.
    let status = s.open(&path, true).unwrap();
    assert!(s.doc().unwrap().propagation.is_some(), "{status}");
    assert!(!status.contains("no uncertainties"), "{status}");
    assert!(s.view().uncertainty_map, "{status}");
    // Back to the file's own (no window): the map goes, and the status says why.
    let msg = s.run("analysis.revert", &Value::Null).unwrap();
    assert!(msg.contains("no uncertainties: the window temperature changes nothing"), "{msg}");
    assert!(!s.view().uncertainty_map && s.doc().unwrap().propagation.is_none());
}

#[test]
fn drawn_ellipses_and_polygons_are_added_moved_saved_and_copied() {
    let dir = temp_dir("analysis-drawn-shapes");
    let path = radiometric(&dir, "d.jpg");
    let mut s = opened(&path);
    let shapes = |s: &Session| s.doc().unwrap().measurements.iter().map(|m| format!("{} {:?}", m.display_label(), m.shape)).collect::<Vec<_>>();
    let before = s.doc().unwrap().measurements.len();
    s.run(
        "measure.add",
        &json!({"items": [
            {"shape": {"ellipse": [4, 4, 20, 14]}},
            {"shape": {"polygon": [[22, 3], [36, 5], [30, 20]]}, "name": "Roof"},
        ]}),
    )
    .unwrap();
    s.run("measure.addEllipse", &Value::Null).unwrap();
    let d = s.doc().unwrap();
    let names: Vec<String> = d.measurements.iter().skip(before).map(|m| m.display_label()).collect();
    assert_eq!(names, ["El1", "Roof", "El2"]);
    assert!(d.measurements.iter().skip(before).all(|m| m.read(&d.t).is_some()), "each reads pixels");
    // Off the image, or holding no pixel's centre: refused.
    for bad in [
        json!({"ellipse": [30, 20, 45, 25]}),
        json!({"ellipse": [3.6, 3.6, 4.4, 4.4]}),
        json!({"ellipse": [5, 5, 5, 10]}),
        json!({"polygon": [[1, 1], [39, 1], [20, 40]]}),
        json!({"polygon": [[1.6, 1.6], [2.4, 1.6], [2.0, 2.4]]}),
        json!({"polygon": [[1, 1], [5, 1]]}),
        json!({"ellipse": [1, 1, 5, 5], "polygon": [[1, 1], [5, 1], [3, 3]]}),
    ] {
        assert!(s.run("measure.add", &json!({"items": [{"shape": bad}]})).is_err(), "{bad}");
    }
    // A corner dragged onto the line of the others: refused, the polygon stays.
    let roof = s.doc().unwrap().measurements.iter().position(|m| m.display_label() == "Roof").unwrap();
    let held = s.doc().unwrap().measurements[roof].shape.clone();
    assert!(s.drag_shape(roof, Shape::Polygon { points: vec![(0.0, 10.0), (0.0, 20.0), (0.0, 25.0)] }).is_err());
    assert_eq!(s.doc().unwrap().measurements[roof].shape, held);
    // An ellipse moved where it holds no pixel's centre: refused too.
    s.run("measure.add", &json!({"items": [{"shape": {"ellipse": [4.4, 4.4, 4.6, 4.6]}, "name": "Dot"}]})).unwrap();
    let dot = s.doc().unwrap().measurements.len() - 1;
    assert!(s.drag_shape(dot, Shape::Ellipse { x1: 5.0, y1: 5.0, x2: 5.2, y2: 5.2 }).is_err());
    // Or made flat, though its half-pixel radius still holds a centre: a saved analysis would refuse it.
    assert!(s.drag_shape(dot, Shape::Ellipse { x1: 5.5, y1: 4.0, x2: 5.5, y2: 7.0 }).unwrap_err().contains("width and a height"));
    s.run("measure.remove", &json!({"name": "Dot"})).unwrap();
    // The readings follow a change of shape and of parameters.
    let before = s.readings()[roof].0;
    s.drag_shape(roof, Shape::Polygon { points: vec![(2.0, 2.0), (10.0, 2.0), (6.0, 9.0)] }).unwrap();
    let moved = s.readings()[roof].0;
    assert_ne!(before, moved);
    assert_eq!(moved, s.doc().unwrap().measurements[roof].read(&s.doc().unwrap().t));
    s.run("params.set", &json!({"emissivity": 0.5})).unwrap();
    assert_eq!(s.readings()[roof].0, s.doc().unwrap().measurements[roof].read(&s.doc().unwrap().t));
    assert_ne!(s.readings()[roof].0, moved);
    s.run("params.reset", &Value::Null).unwrap();
    s.drag_shape(roof, held).unwrap();
    // Moved or reshaped, staying what it is.
    s.run("measure.setShape", &json!({"name": "Roof", "shape": {"polygon": [[20, 3], [34, 5], [28, 20], [21, 12]]}})).unwrap();
    assert!(s.run("measure.setShape", &json!({"name": "Roof", "shape": {"ellipse": [4, 4, 8, 8]}})).unwrap_err().contains("is a polygon"));
    // Saved and read back as they are.
    let shown = shapes(&s);
    s.run("analysis.save", &Value::Null).unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(sidecar_path(&path)).unwrap()).unwrap();
    let roof = saved["measurements"].as_array().unwrap().iter().find(|m| m["name"] == "Roof").unwrap();
    assert_eq!(roof["shape"], json!({"polygon": [[20.0, 3.0], [34.0, 5.0], [28.0, 20.0], [21.0, 12.0]]}));
    let back = opened(&path);
    assert_eq!(back.sidecar_state(), SidecarState::Applied, "{}", back.status);
    assert_eq!(shapes(&back), shown);
    // Copied and pasted onto another file: the same shapes, renamed where taken.
    let text = s.run("edit.copy", &json!({"what": "measurements"})).unwrap();
    let other = radiometric(&dir, "e.jpg");
    let mut t = opened(&other);
    t.run("edit.paste", &json!({"text": text})).unwrap();
    let pasted: Vec<String> = shapes(&t).into_iter().filter(|m| m.contains("Ellipse") || m.contains("Polygon")).collect();
    assert_eq!(pasted, shown.into_iter().filter(|m| m.contains("Ellipse") || m.contains("Polygon")).collect::<Vec<_>>());
}

#[test]
fn differences_are_saved_reopened_refused_when_broken_and_go_back_with_the_file() {
    let dir = temp_dir("analysis-differences");
    let path = radiometric(&dir, "wall.jpg");
    let mut s = opened(&path);
    // Without differences, an analysis has no such key: one saved so stays as an older planck reads it.
    assert!(s.analysis_json().unwrap().get("differences").is_none());
    s.run("measure.add", &json!({"items": [{"shape": "20,20", "name": "Pipe"}]})).unwrap();
    s.run("measure.addDifference", &json!({"a": "Box A", "ofA": "median", "b": "Pipe"})).unwrap();
    assert!(s.unsaved());
    let taken = s.differences();
    assert_eq!(taken.len(), 1);
    s.run("analysis.save", &Value::Null).unwrap();
    assert!(!s.unsaved());
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(sidecar_path(&path)).unwrap()).unwrap();
    let names: Vec<&str> = saved["measurements"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap();
    assert_eq!(saved["differences"], json!([{ "a": at("Box A"), "ofA": "median", "b": at("Pipe"), "ofB": "max" }]));

    // Opened again: the same difference, and the same value bit for bit.
    let mut again = opened(&path);
    assert_eq!(again.sidecar_state(), SidecarState::Applied);
    assert_eq!(again.differences(), taken);
    assert!(!again.unsaved());
    // A change to it is a change to the analysis.
    again.run("measure.setDifference", &json!({"index": 0, "ofA": "max"})).unwrap();
    assert!(again.unsaved());
    again.run("measure.setDifference", &json!({"index": 0, "ofA": "median"})).unwrap();
    assert!(!again.unsaved());
    // Back to the file's own: its measurements have none.
    again.run("analysis.revert", &Value::Null).unwrap();
    assert!(again.differences().is_empty());

    // A difference naming a measurement the analysis hasn't, a statistic there is none of, or a key planck doesn't
    // know: the whole sidecar is refused.
    let text = std::fs::read_to_string(sidecar_path(&path)).unwrap();
    for (bad, why) in [
        (json!([{ "a": names.len(), "ofA": "max", "b": 0, "ofB": "max" }]), "a measurement's place in the list"),
        (json!([{ "a": 0, "ofA": "p95", "b": 0, "ofB": "max" }]), "max, min, mean or median"),
        (json!([{ "a": 0, "ofA": "max", "b": 0 }]), "ofB is max, min, mean or median"),
        (json!([{ "a": 0, "ofA": "max", "b": 0, "ofB": "min", "unit": "k" }]), "unknown key"),
        (json!({ "a": 0 }), "a list is required"),
    ] {
        let mut v: Value = serde_json::from_str(&text).unwrap();
        v["differences"] = bad;
        std::fs::write(sidecar_path(&path), serde_json::to_string(&v).unwrap()).unwrap();
        refused(&path, why);
    }
}

#[test]
fn formulas_are_saved_by_place_reopened_refused_when_broken_and_go_back_with_the_file() {
    let dir = temp_dir("analysis-formulas");
    let path = radiometric(&dir, "wall.jpg");
    let mut s = opened(&path);
    assert!(s.analysis_json().unwrap().get("formulas").is_none());
    s.run("measure.add", &json!({"items": [{"shape": "20,20", "name": "Pipe"}]})).unwrap();
    s.run("measure.addFormula", &json!({"name": "Index", "formula": "(Pipe - reflected) / (\"Box A\".max - reflected)"})).unwrap();
    s.run("measure.addFormula", &json!({"formula": "Index * emissivity"})).unwrap();
    assert!(s.unsaved());
    let taken = s.formulas();
    assert!(taken.iter().all(|f| f.value.is_some()), "{taken:?}");
    s.run("analysis.save", &Value::Null).unwrap();
    assert!(!s.unsaved());
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(sidecar_path(&path)).unwrap()).unwrap();
    let names: Vec<&str> = saved["measurements"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap();
    let index = format!("(m[{}] - reflected) / (m[{}].max - reflected)", at("Pipe"), at("Box A"));
    assert_eq!(saved["formulas"], json!([{ "name": "Index", "formula": index }, { "name": "F1", "formula": "f[0] * emissivity" }]));

    // Opened again: the same formulas, the same values bit for bit.
    let mut again = opened(&path);
    assert_eq!(again.sidecar_state(), SidecarState::Applied);
    assert_eq!(again.formulas(), taken);
    assert!(!again.unsaved());
    again.run("measure.setFormula", &json!({"index": 1, "name": "Scaled"})).unwrap();
    assert!(again.unsaved());
    again.run("measure.setFormula", &json!({"index": 1, "name": "F1"})).unwrap();
    assert!(!again.unsaved());
    // Renamed and saved: still by place, so nothing to rewrite.
    again.run("measure.rename", &json!({"name": "Pipe", "to": "Valve"})).unwrap();
    assert_eq!(again.formulas()[0].text, "(Valve - reflected) / (\"Box A\".max - reflected)");
    again.run("analysis.revert", &Value::Null).unwrap();
    assert!(again.formulas().is_empty());

    // A formula with a name taken, using a measurement or formula the analysis hasn't, or a key planck doesn't know:
    // the whole sidecar is refused.
    let text = std::fs::read_to_string(sidecar_path(&path)).unwrap();
    for (bad, why) in [
        (json!([{ "name": "A", "formula": format!("m[{}]", names.len()) }]), "there is no measurement"),
        (json!([{ "name": "A", "formula": "f[0]" }]), "no formula above"),
        (json!([{ "name": "A", "formula": "1" }, { "name": "a", "formula": "2" }]), "already a formula's name"),
        (json!([{ "name": "Air", "formula": "1" }]), "a parameter's name"),
        (json!([{ "name": "A" }]), "A has no formula"),
        (json!([{ "formula": "1" }]), "each has a name"),
        (json!([{ "name": "A", "formula": "1 +" }]), "formulas: A: the formula ends"),
        (json!([{ "name": "A", "formula": "1", "unit": "k" }]), "unknown key"),
        (json!({ "name": "A" }), "a list is required"),
    ] {
        let mut v: Value = serde_json::from_str(&text).unwrap();
        v["formulas"] = bad;
        std::fs::write(sidecar_path(&path), serde_json::to_string(&v).unwrap()).unwrap();
        refused(&path, why);
    }
}

#[test]
fn a_saved_isotherm_is_checked_and_goes_back_when_the_next_file_is_shown() {
    let dir = temp_dir("analysis-isotherm");
    let path = radiometric(&dir, "wall.jpg");
    let other = radiometric(&dir, "zz.jpg");
    let mut s = opened(&path);
    s.run("scale.isotherm", &json!({"from": 30, "colour": "#ff00ff"})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    let text = std::fs::read_to_string(sidecar_path(&path)).unwrap();
    assert!(text.contains(r##""isotherm": {"##) && text.contains(r##""colour": "#ff00ff""##), "{text}");
    // Applied when opened; on to the next file it goes back to what it was before (none), as transparency does.
    let mut again = Session::default();
    again.set_isotherm(None).unwrap();
    again.open(&path, true).unwrap();
    assert_eq!(again.view().isotherm.map(|i| (i.from, i.to, i.colour)), Some((Some(30.0), None, [255, 0, 255])));
    again.open(&other, true).unwrap();
    assert_eq!(again.view().isotherm, None);
    // Refused in a sidecar: no end, an empty band, a colour not #rrggbb, an unknown key, a temperature too large.
    let v: Value = serde_json::from_str(&text).unwrap();
    for bad in [
        json!({}),
        json!({"from": 5, "to": 1}),
        json!({"from": 5, "colour": "pink"}),
        json!({"from": 5, "width": 2}),
        json!({"from": 2e6}),
        json!([5, 6]),
    ] {
        let mut v = v.clone();
        v["scale"]["isotherm"] = bad.clone();
        std::fs::write(sidecar_path(&path), serde_json::to_string(&v).unwrap()).unwrap();
        let mut s = Session::default();
        s.open(&path, true).unwrap();
        assert_ne!(s.sidecar_state(), SidecarState::Applied, "{bad}");
        assert_eq!(s.view().isotherm, None, "{bad}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn alarms_are_saved_by_place_reopened_and_refused_when_broken() {
    let dir = temp_dir("analysis-alarms");
    let path = radiometric(&dir, "wall.jpg");
    let mut s = opened(&path);
    assert!(s.analysis_json().unwrap().get("thresholds").is_none());
    s.run("measure.add", &json!({"items": [{"shape": "20,20", "name": "Pipe"}]})).unwrap();
    s.run("measure.addThreshold", &json!({"name": "Hot", "above": 60.5, "only": ["Pipe"]})).unwrap();
    s.run("measure.addThreshold", &json!({"below": -5, "of": "mean"})).unwrap();
    assert!(s.unsaved());
    let taken = s.alarms();
    s.run("analysis.save", &Value::Null).unwrap();
    assert!(!s.unsaved());
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(sidecar_path(&path)).unwrap()).unwrap();
    let pipe = saved["measurements"].as_array().unwrap().iter().position(|m| m["name"] == "Pipe").unwrap();
    assert_eq!(
        saved["thresholds"],
        json!([{ "name": "Hot", "above": 60.5, "of": "max", "only": [pipe] }, { "name": "T1", "below": -5.0, "of": "mean" }])
    );

    // Opened again: the same alarms and verdicts; a change is unsaved until changed back.
    let mut again = opened(&path);
    assert_eq!(again.sidecar_state(), SidecarState::Applied);
    assert_eq!(again.alarms(), taken);
    assert!(!again.unsaved());
    again.run("measure.setThreshold", &json!({"index": 1, "below": -4})).unwrap();
    assert!(again.unsaved());
    again.run("measure.setThreshold", &json!({"index": 1, "below": -5})).unwrap();
    assert!(!again.unsaved());
    again.run("analysis.revert", &Value::Null).unwrap();
    assert!(again.alarms().is_empty());

    // A threshold without a side or with both, a limit out of bounds, a measurement the analysis hasn't, a name
    // taken, or a key planck doesn't know: the whole sidecar is refused.
    let text = std::fs::read_to_string(sidecar_path(&path)).unwrap();
    let n = saved["measurements"].as_array().unwrap().len();
    for (bad, why) in [
        (json!([{ "name": "A" }]), "above or below is required"),
        (json!([{ "name": "A", "above": 1, "below": 2 }]), "not both"),
        (json!([{ "name": "A", "above": 1e6 }]), "a limit is a number"),
        (json!([{ "name": "A", "above": "1" }]), "above: a number"),
        (json!([{ "name": "A", "above": 1, "on": "kelvin" }]), "on is \"temperature\""),
        (json!([{ "name": "A", "above": 1, "on": null }]), "on is \"temperature\""),
        (json!([{ "name": "A", "above": 1, "on": 1 }]), "on is \"temperature\""),
        (json!([{ "name": "A", "above": 1, "of": "p95" }]), "of is max, min, mean or median"),
        (json!([{ "name": "A", "above": 1, "only": [n] }]), "a measurement's place in the list"),
        (json!([{ "name": "A", "above": 1, "only": [] }]), "at least one measurement"),
        (json!([{ "name": "A", "above": 1 }, { "name": "a", "below": 2 }]), "already an alarm"),
        (json!([{ "above": 1 }]), "name is required"),
        (json!([{ "name": "A", "above": 1, "unit": "k" }]), "unknown key"),
        (json!({ "name": "A" }), "a list is required"),
    ] {
        let mut v: Value = serde_json::from_str(&text).unwrap();
        v["thresholds"] = bad;
        std::fs::write(sidecar_path(&path), serde_json::to_string(&v).unwrap()).unwrap();
        refused(&path, why);
    }
}

/// Standard base64, padded: an emissivity image's values as an analysis holds them.
fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            out.push(if i <= chunk.len() { char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]) } else { '=' });
        }
    }
    out
}
