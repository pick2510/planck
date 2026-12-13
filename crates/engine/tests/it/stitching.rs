//! Stitching a panorama through the session: written as a TIFF, opened, and never over what it must not replace.

use std::path::{Path, PathBuf};

use planck_thermogram::plain;
use serde_json::json;

use crate::fixture::{Scene, ypr};
use crate::{Session, flir, settle, temp_dir};

/// Four frames of one scene, 20° apart (30° across), as TIFFs (which hold no field of view).
fn frames(dir: &Path) -> Vec<PathBuf> {
    let scene = Scene::new(21);
    (0..4)
        .map(|k| {
            let path = dir.join(format!("frame{k}.tif"));
            let mut t = scene.frame(96, 72, 30.0, &ypr(20.0 * f64::from(k), 0.5 * f64::from(k), 0.0));
            t.metadata.field_of_view_deg = None;
            plain::write_tiff(&t, &path).unwrap();
            path
        })
        .collect()
}

fn texts(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|p| p.to_string_lossy().into_owned()).collect()
}

#[test]
fn a_panorama_is_written_then_opened() {
    let dir = temp_dir("stitch-run");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let out = dir.join("pano.tif");
    let mut s = Session::default();
    let started = s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    assert_eq!(started, "Stitching 4 frames…");
    settle(&mut s);
    assert!(s.status.starts_with("Stitched 4 of 4 frames into pano.tif"), "{}", s.status);
    assert!(!s.stitching());
    let doc = s.doc().unwrap();
    assert!(planck_thermogram::same_file(&doc.path, &out));
    assert!(
        doc.t.metadata.notes.iter().any(|n| n.starts_with("panorama stitched by planck from 4 frames (frame0.tif")),
        "{:?}",
        doc.t.metadata.notes
    );
    // Its pixels are angles, not a lens's: no field of view, and no sizes measured on it.
    assert_eq!(doc.t.metadata.field_of_view_deg, None);
    let e = s.scale().unwrap().unwrap_err();
    assert!(e.contains("panorama"), "{e}");
    let report = s.stitch_report().unwrap();
    assert_eq!(report.frames.len(), 4);
    assert_eq!((report.width, report.height), (doc.t.width(), doc.t.height()));
    // The frames' bytes given at once (as a browser gives them) make the same file.
    let given: Vec<(String, Vec<u8>)> = paths.iter().map(|p| (planck_engine::file_name(p), std::fs::read(p).unwrap())).collect();
    let opts = planck_thermogram::stitch::Options { fov_deg: Some(30.0), ..Default::default() };
    assert_eq!(s.stitch_bytes(&given, opts).unwrap().tiff, std::fs::read(&out).unwrap());
}

#[test]
fn stitching_never_writes_over_its_frames_a_camera_file_or_the_open_one() {
    let dir = temp_dir("stitch-refuse");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let mut s = Session::default();
    let run = |s: &mut Session, out: &Path| s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0}));
    let e = run(&mut s, &paths[2]).unwrap_err();
    assert!(e.contains("one of its frames"), "{e}");
    assert!(run(&mut s, &dir.join("pano.png")).unwrap_err().contains(".tif"));
    let camera = dir.join("camera.tif");
    std::fs::copy(flir(), &camera).unwrap();
    assert!(run(&mut s, &camera).is_err());
    assert_eq!(std::fs::read(&camera).unwrap(), std::fs::read(flir()).unwrap());
    s.open(&paths[0], false).unwrap();
    let open = dir.join("open.tif");
    std::fs::copy(&paths[0], &open).unwrap();
    s.open(&open, false).unwrap();
    assert!(run(&mut s, &open).unwrap_err().contains("open thermogram"));
    // A frame given twice, too few, and frames whose field of view is unknown.
    let twice = json!({"paths": [&texts(&paths)[0], &texts(&paths)[0]], "path": dir.join("p.tif")});
    assert!(s.run("stitch.run", &twice).unwrap_err().contains("twice"));
    let one = json!({"paths": [&texts(&paths)[0]], "path": dir.join("p.tif")});
    assert!(s.run("stitch.run", &one).unwrap_err().contains("at least two"));
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": dir.join("p.tif")})).unwrap();
    settle(&mut s);
    assert!(s.status.starts_with("error: ") && s.status.contains("fov"), "{}", s.status);
    assert!(!dir.join("p.tif").exists());
}

#[test]
fn stitching_runs_one_at_a_time_and_stops_when_asked() {
    let dir = temp_dir("stitch-stop");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let out = dir.join("pano.tif");
    let mut s = Session::default();
    let params = json!({"paths": texts(&paths), "path": out, "fov": 30.0});
    assert_eq!(s.run("stitch.stop", &json!({})), Err("No panorama is being stitched".to_owned()));
    s.run("stitch.run", &params).unwrap();
    // In a browser's build (and under WASI) the work is done already; on the desktop it runs on.
    if s.stitching() {
        assert_eq!(s.run("stitch.run", &params), Err("A panorama is being stitched".to_owned()));
    }
    assert_eq!(s.run("stitch.stop", &json!({})).unwrap(), "Stitching stopped");
    settle(&mut s);
    assert!(!s.stitching());
    assert!(!out.exists());
    assert!(s.doc().is_none());
    // Started again once the stopped worker has let go of its frames (one worker at a time).
    let started = std::time::Instant::now();
    loop {
        match s.run("stitch.run", &params) {
            Ok(_) => break,
            Err(e) if e.contains("still finishing") && started.elapsed().as_secs() < 30 => std::thread::sleep(std::time::Duration::from_millis(10)),
            Err(e) => panic!("{e}"),
        }
    }
    settle(&mut s);
    assert!(out.is_file(), "{}", s.status);
}

#[test]
fn a_panorama_never_replaces_an_open_file_with_changes_not_saved() {
    let dir = temp_dir("stitch-unsaved");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let open = dir.join("open.tif");
    crate::tiff(&open, 20, 10, 20.0);
    let mut s = Session::default();
    s.open(&open, true).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": "1,1"}]})).unwrap();
    let out = dir.join("pano.tif");
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    settle(&mut s);
    assert!(s.status.ends_with("; not opened, as the open file has changes not saved"), "{}", s.status);
    assert!(out.is_file());
    assert!(planck_thermogram::same_file(&s.doc().unwrap().path, &open));
    assert_eq!(crate::labels(&s), ["Sp1"]);
}

#[test]
fn a_file_put_at_the_output_while_stitching_is_never_written_over() {
    let dir = temp_dir("stitch-appeared");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let out = dir.join("pano.tif");
    let mut s = Session::default();
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    // Before the stitching is taken in (`poll`): a file appears where the panorama goes (on Windows, a frame moved
    // there keeps no identity planck can follow; this is that case on every system).
    std::fs::write(&out, b"someone else's").unwrap();
    settle(&mut s);
    assert!(s.status.starts_with("error: ") && s.status.contains("changed while the panorama was stitched"), "{}", s.status);
    assert_eq!(std::fs::read(&out).unwrap(), b"someone else's");
}

#[test]
fn a_panorama_never_replaces_a_file_opened_while_it_was_stitched() {
    let dir = temp_dir("stitch-opened");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let other = dir.join("other.tif");
    crate::tiff(&other, 20, 10, 20.0);
    let out = dir.join("pano.tif");
    let mut s = Session::default();
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    s.open(&other, true).unwrap();
    settle(&mut s);
    assert!(s.status.ends_with("; not opened, as another file was opened meanwhile"), "{}", s.status);
    assert!(out.is_file());
    assert!(planck_thermogram::same_file(&s.doc().unwrap().path, &other));
}

#[test]
fn frames_given_as_bytes_holding_too_many_pixels_are_refused() {
    let dir = temp_dir("stitch-bytes-large");
    let _cleanup = crate::Cleanup(dir.clone());
    let path = dir.join("big.tif");
    crate::tiff(&path, 4100, 4100, 20.0);
    let bytes = std::fs::read(&path).unwrap();
    let given = vec![("a.tif".to_owned(), bytes.clone()), ("b.tif".to_owned(), bytes)];
    let opts = planck_thermogram::stitch::Options { fov_deg: Some(30.0), ..Default::default() };
    let e = Session::default().stitch_bytes(&given, opts).unwrap_err();
    assert!(e.contains("million pixels together"), "{e}");
}

#[test]
fn a_panorama_opens_when_the_file_was_only_closed_meanwhile() {
    let dir = temp_dir("stitch-closed");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let other = dir.join("other.tif");
    crate::tiff(&other, 20, 10, 20.0);
    let out = dir.join("pano.tif");
    let mut s = Session::default();
    s.open(&other, true).unwrap();
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    s.run("file.close", &json!({})).unwrap();
    settle(&mut s);
    assert!(s.status.starts_with("Stitched 4 of 4 frames into pano.tif"), "{}", s.status);
    assert!(planck_thermogram::same_file(&s.doc().unwrap().path, &out));
}

#[test]
fn a_frame_moved_over_an_existing_output_is_never_written_over() {
    let dir = temp_dir("stitch-moved-over");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let out = dir.join("pano.tif");
    // What was there: a file of the same size and time as the frame moved over it (where a file's identity doesn't
    // follow a rename, Windows, only the frame being gone tells them apart).
    let frame = std::fs::read(&paths[2]).unwrap();
    std::fs::write(&out, &frame).unwrap();
    let time = std::fs::metadata(&paths[2]).unwrap().modified().unwrap();
    std::fs::File::options().write(true).open(&out).unwrap().set_modified(time).unwrap();
    let mut s = Session::default();
    // Once the third frame is read (as the fourth is about to be), it is moved over the output.
    let (moved_from, moved_to, last) = (paths[2].clone(), out.clone(), paths[3].clone());
    let moved = std::sync::atomic::AtomicBool::new(false);
    s.set_read_guard(Some(std::sync::Arc::new(move |p: &Path| {
        if p.file_name() == last.file_name() && !moved.swap(true, std::sync::atomic::Ordering::SeqCst) {
            std::fs::rename(&moved_from, &moved_to).unwrap();
        }
        true
    })));
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    settle(&mut s);
    assert!(s.status.starts_with("error: ") && s.status.contains("frame2.tif is no longer there"), "{}", s.status);
    assert_eq!(std::fs::read(&out).unwrap(), frame);
}

#[test]
fn the_panorama_opened_is_the_one_written_not_a_file_put_there_after() {
    let dir = temp_dir("stitch-replaced-after");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let out = dir.join("pano.tif");
    let mut s = Session::default();
    // As the panorama written is opened, another thermogram is put in its place.
    let (put, other) = (out.clone(), paths[0].clone());
    let done = std::sync::atomic::AtomicBool::new(false);
    s.set_read_guard(Some(std::sync::Arc::new(move |p: &Path| {
        if p.file_name() == put.file_name() && !done.swap(true, std::sync::atomic::Ordering::SeqCst) {
            std::fs::copy(&other, &put).unwrap();
        }
        true
    })));
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    settle(&mut s);
    assert!(s.status.starts_with("Stitched 4 of 4 frames into pano.tif"), "{}", s.status);
    let report = s.stitch_report().unwrap();
    let doc = s.doc().unwrap();
    assert_eq!((doc.t.width(), doc.t.height()), (report.width, report.height));
    assert!(planck_thermogram::stitch::is_panorama(&doc.t));
    assert_eq!(s.stitch_opened(), Some(s.generation()));
}

#[test]
fn a_panorama_exported_as_a_tiff_is_still_a_panorama() {
    let dir = temp_dir("stitch-export");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let out = dir.join("pano.tif");
    let mut s = Session::default();
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    settle(&mut s);
    let copy = dir.join("copy.tif");
    s.export_temperatures(&copy, None).unwrap();
    s.open(&copy, false).unwrap();
    // Still known for one: no sizes measured on it.
    assert!(planck_thermogram::stitch::is_panorama(&s.doc().unwrap().t));
    let e = s.scale().unwrap().unwrap_err();
    assert!(e.contains("panorama"), "{e}");
}

#[test]
fn an_analysis_saved_for_another_image_where_the_panorama_goes_is_said_not_applied() {
    let dir = temp_dir("stitch-sidecar");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let out = dir.join("pano.tif");
    // A frame's analysis put where the panorama's goes: for another image.
    let mut s = Session::default();
    s.open(&paths[0], false).unwrap();
    s.run("analysis.save", &serde_json::Value::Null).unwrap();
    let side = planck_engine::analysis::sidecar_path(&paths[0]);
    std::fs::copy(&side, planck_engine::analysis::sidecar_path(&out)).unwrap();
    std::fs::remove_file(&side).unwrap();
    s.run("file.close", &serde_json::Value::Null).ok();

    let mut s = Session::default();
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    settle(&mut s);
    // Opened, and the status says the analysis there wasn't applied, not only that the stitching worked.
    assert!(s.status.starts_with("Stitched 4 of 4 frames") && s.status.contains("pano.tif.planck.json not applied"), "{}", s.status);
    assert_eq!(s.stitch_news(), Some(s.status.as_str()));

    // The panorama's own analysis saved, and the same panorama stitched there again: applied, and said.
    s.run("analysis.save", &json!({ "replace": true })).unwrap();
    let mut s = Session::default();
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    settle(&mut s);
    assert!(s.status.starts_with("Stitched 4 of 4 frames") && s.status.ends_with("; analysis from pano.tif.planck.json"), "{}", s.status);
}

#[test]
fn a_file_being_opened_is_never_replaced_under_it_by_the_panorama() {
    let dir = temp_dir("stitch-opening");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let other = dir.join("other.tif");
    crate::tiff(&other, 20, 10, 20.0);
    // An image of planck's own where the panorama goes: replaceable, as long as it isn't what is shown.
    let out = dir.join("pano.tif");
    crate::tiff(&out, 12, 8, 25.0);
    let mut s = Session::default();
    s.open(&other, true).unwrap();
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    // The stitching done but not taken in (nothing polled yet), then the file chosen in the folder: read in the
    // background while the stitching's result waits.
    std::thread::sleep(std::time::Duration::from_secs(3));
    let index = s.folder().iter().position(|p| planck_thermogram::same_file(p, &out)).unwrap();
    s.open_at(index).unwrap();
    assert!(s.searching().is_some());
    settle(&mut s);
    // Whichever came first, what is shown under the panorama's name is what the file holds.
    let doc = s.doc().unwrap();
    assert!(planck_thermogram::same_file(&doc.path, &out), "{}", s.status);
    let on_disk = planck_thermogram::Thermogram::open(&out).unwrap();
    assert_eq!((doc.t.width(), doc.t.height()), (on_disk.width(), on_disk.height()), "{}", s.status);
    // Shown before the panorama was written: so the panorama wasn't written over it.
    assert!(s.stitch_news().is_some_and(|n| n.contains("refusing to overwrite the open thermogram")), "{:?}", s.stitch_news());
    assert_eq!((on_disk.width(), on_disk.height()), (12, 8));
}
