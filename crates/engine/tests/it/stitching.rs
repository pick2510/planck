//! Stitching a panorama through the session: written as a TIFF, opened, and never over what it must not replace.

use std::path::{Path, PathBuf};

use planck_engine::stitching::{self, BURST_GAP_S, Shot};
use planck_thermogram::{plain, stitch};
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
fn an_earlier_stitching_s_news_goes_when_another_begins() {
    let dir = temp_dir("stitch-news");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let out = dir.join("pano.tif");
    let mut s = Session::default();
    // A frame that is no thermogram fails the stitching: its error is the news.
    let broken = dir.join("broken.tif");
    std::fs::write(&broken, b"not a thermogram").unwrap();
    let mut with_broken = paths.clone();
    with_broken.push(broken);
    let begun = s.stitches_begun();
    s.run("stitch.run", &json!({"paths": texts(&with_broken), "path": out, "fov": 30.0})).unwrap();
    settle(&mut s);
    assert!(s.stitch_news().is_some_and(|n| n.starts_with("error: ")), "{:?}", s.stitch_news());
    assert!(s.stitches_begun() > begun);
    // Refused before it begins: nothing begun, the news stays.
    let begun = s.stitches_begun();
    assert!(s.run("stitch.run", &json!({"paths": texts(&paths), "path": dir.join("pano.png"), "fov": 30.0})).is_err());
    assert_eq!(s.stitches_begun(), begun);
    assert!(s.stitch_news().is_some_and(|n| n.starts_with("error: ")));
    // Begun again, then stopped: the earlier failure is not what this one said.
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": out, "fov": 30.0})).unwrap();
    assert!(s.stitches_begun() > begun);
    assert_eq!(s.stitch_news(), None);
    s.run("stitch.stop", &json!({})).unwrap();
    settle(&mut s);
    assert_eq!(s.stitch_news(), None);
    assert!(s.stitch_report().is_none());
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

#[test]
fn frames_given_together_stitch_into_a_panorama_added_to_them() {
    let dir = temp_dir("stitch-given");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let given: Vec<(String, Vec<u8>)> = paths.iter().map(|p| (planck_engine::file_name(p), std::fs::read(p).unwrap())).collect();
    let names: Vec<PathBuf> = given.iter().map(|(n, _)| PathBuf::from(n)).collect();
    let opts = planck_thermogram::stitch::Options { fov_deg: Some(30.0), ..Default::default() };
    let mut s = Session::default();
    // Files on disk are stitched in the background.
    assert!(s.stitch_given(&paths, opts).unwrap_err().contains("stitch.run"));
    s.open_files(given.clone()).unwrap();
    let (name, tiff) = s.stitch_given(&names, opts).unwrap();
    assert_eq!(name, "frame0-panorama.tif");
    // The bytes stitching on disk writes, opened and listed with the frames.
    assert_eq!(tiff, s.stitch_bytes(&given, opts).unwrap().tiff);
    assert!(s.status.starts_with("Stitched 4 of 4 frames into frame0-panorama.tif"), "{}", s.status);
    assert_eq!(s.stitch_news(), Some(s.status.as_str()));
    assert_eq!(s.doc().unwrap().path, PathBuf::from(&name));
    assert_eq!(s.stitch_report().unwrap().frames.len(), 4);
    assert_eq!(s.folder().len(), names.len() + 1);
    assert!(names.iter().all(|n| s.folder().contains(n)));
    // A frame is reached as before; the panorama is not a frame.
    let at = s.folder().iter().position(|p| *p == names[1]).unwrap();
    s.run("file.openAt", &json!({ "index": at })).unwrap();
    settle(&mut s);
    assert_eq!(s.doc().unwrap().path, names[1]);
    let mut with_pano = names.clone();
    with_pano.push(PathBuf::from(&name));
    assert!(s.stitch_given(&with_pano, opts).is_err());
    // Again: a name of its own. With changes not saved, not opened (nor added).
    let (again, _) = s.stitch_given(&names, opts).unwrap();
    assert_eq!(again, "frame0-panorama (2).tif");
    s.run("measure.addSpot", &json!(null)).unwrap();
    let before = s.folder().len();
    let (third, _) = s.stitch_given(&names, opts).unwrap();
    assert!(s.status.ends_with("not opened, as the open file has changes not saved"), "{}", s.status);
    assert_eq!(third, "frame0-panorama (3).tif");
    // Still added, as on the desktop it is in the folder; the file and its changes stay.
    assert_eq!(s.folder().len(), before + 1);
    assert!(s.folder().contains(&PathBuf::from(&third)));
    assert_eq!(s.doc().unwrap().path, PathBuf::from(&again));
    assert!(s.unsaved());
    // Only files given, each once. A failure takes the earlier report away and is the stitching's news.
    assert!(s.stitch_report().is_some());
    assert!(s.stitch_given(&[names[0].clone(), PathBuf::from("other.tif")], opts).unwrap_err().contains("not among"));
    assert!(s.stitch_report().is_none());
    assert!(s.stitch_news().is_some_and(|n| n.starts_with("error: ") && n.contains("not among")));
    assert!(s.stitch_given(&[names[0].clone(), names[0].clone()], opts).unwrap_err().contains("twice"));
}

#[test]
fn stitch_run_takes_refine_fov_as_the_core_does() {
    let dir = temp_dir("stitch-refine");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let mut s = Session::default();
    let e = s.run("stitch.run", &json!({"paths": texts(&paths), "path": dir.join("a.tif"), "fov": 30.0, "refineFov": "yes"})).unwrap_err();
    assert!(e.contains("refineFov"), "{e}");
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": dir.join("b.tif"), "fov": 30.0, "refineFov": true})).unwrap();
    settle(&mut s);
    // As the core stitches the same frames with the same options: four frames 60° round close no circle.
    let given: Vec<(String, Vec<u8>)> = paths.iter().map(|p| (planck_engine::file_name(p), std::fs::read(p).unwrap())).collect();
    let opts = stitch::Options { fov_deg: Some(30.0), refine_fov: true, ..Default::default() };
    let core = s.stitch_bytes(&given, opts).unwrap();
    let report = s.stitch_report().unwrap();
    assert_eq!(report.notes, core.report.notes);
    assert!(report.fov_refined.is_none());
    assert!(report.notes.iter().any(|n| n.contains("not refined")), "{:?}", report.notes);
}

/// Files shot at `times` (seconds), all by capture time.
fn shots(times: &[i64]) -> Vec<Shot> {
    times.iter().map(|&t| Shot { captured: Some(t), modified: None }).collect()
}

fn burst_of(shots: &[Shot], at: usize) -> std::ops::Range<usize> {
    stitching::burst(shots.len(), at, |i| Some(shots.get(i).copied())).unwrap()
}

#[test]
fn a_burst_is_the_run_of_files_each_shot_soon_after_the_one_before() {
    let gap = BURST_GAP_S;
    // Two bursts, a pause longer than the gap between them; the second's frames each at the gap from the last, so
    // it spans far more than the gap in all.
    let s = shots(&[0, 5, 10, 10 + gap + 1, 10 + 2 * gap + 1, 10 + 3 * gap + 1]);
    for at in 0..3 {
        assert_eq!(burst_of(&s, at), 0..3, "from file {at}");
    }
    for at in 3..6 {
        assert_eq!(burst_of(&s, at), 3..6, "from file {at}");
    }
    // Files named out of the order shot still join (the gap counts either way).
    let s = shots(&[10, 0, 5]);
    assert_eq!(burst_of(&s, 1), 0..3);
    // A file that is not a thermogram ends the run.
    let s = shots(&[0, 5, 10]);
    assert_eq!(stitching::burst(3, 2, |i| Some((i != 1).then(|| s[i]))).unwrap(), 2..3);
    // At most as many frames as a panorama joins.
    #[allow(clippy::cast_possible_wrap)]
    let many: Vec<i64> = (0..stitch::MAX_FRAMES as i64 + 10).collect();
    assert_eq!(burst_of(&shots(&many), 5).len(), stitch::MAX_FRAMES);
}

#[test]
fn a_camera_s_clock_is_never_compared_with_when_a_file_was_written() {
    let camera = Shot { captured: Some(1_000), modified: None };
    let written = Shot { captured: None, modified: Some(1_000) };
    assert!(!stitching::same_burst(camera, written));
    assert!(!stitching::same_burst(Shot::default(), Shot::default()));
    // When both record the capture time it decides, whenever they were written.
    let a = Shot { captured: Some(0), modified: Some(0) };
    let b = Shot { captured: Some(BURST_GAP_S + 1), modified: Some(0) };
    assert!(!stitching::same_burst(a, b));
    let b = Shot { captured: Some(BURST_GAP_S), modified: Some(10 * BURST_GAP_S) };
    assert!(stitching::same_burst(a, b));
    // Neither records it: when they were written decides.
    let a = Shot { captured: None, modified: Some(0) };
    assert!(stitching::same_burst(a, Shot { captured: None, modified: Some(BURST_GAP_S) }));
    assert!(!stitching::same_burst(a, Shot { captured: None, modified: Some(BURST_GAP_S + 1) }));
}

#[test]
fn a_burst_asks_only_for_the_files_it_needs_nearest_first() {
    let gap = BURST_GAP_S;
    let s = shots(&[0, 10 + gap, 20 + gap, 30 + gap, 40 + 3 * gap]);
    let mut asked = Vec::new();
    let mut read = std::collections::HashSet::from([2]);
    // Only the open file read: its neighbours are asked for.
    let r = stitching::burst(s.len(), 2, |i| {
        asked.push(i);
        read.contains(&i).then(|| Some(s[i]))
    });
    assert_eq!(r, Err(vec![1, 3]));
    // Those read: the next ones out; the one past the gap on each side is read and ends it, none further.
    read.extend([1, 3, 0, 4]);
    asked.clear();
    let r = stitching::burst(s.len(), 2, |i| {
        asked.push(i);
        read.contains(&i).then(|| Some(s[i]))
    });
    assert_eq!(r, Ok(1..4));
    asked.sort_unstable();
    assert_eq!(asked, [0, 1, 2, 3, 4]);
}

#[test]
fn a_thumbnail_tells_when_its_file_was_written_on_disk_only() {
    use planck_engine::thumbs::Thumb;
    use std::time::{Duration, Instant, SystemTime};
    let dir = temp_dir("stitch-burst-times");
    let paths = frames(&dir);
    let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    std::fs::File::options().write(true).open(&paths[1]).unwrap().set_modified(when).unwrap();
    let shot_of = |s: &mut Session, p: &Path| {
        let start = Instant::now();
        loop {
            s.poll();
            match s.thumbnail(p) {
                Some(Thumb::Ready { shot, .. }) => return shot,
                Some(Thumb::Failed(e)) => panic!("{e}"),
                None => assert!(start.elapsed() < Duration::from_secs(60), "thumbnail not made"),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let mut s = Session::default();
    s.open(&paths[0], true).unwrap();
    // A TIFF records no capture time.
    assert_eq!(shot_of(&mut s, &paths[1]), Shot { captured: None, modified: Some(1_700_000_000) });
    // Given in a browser, a file has no time of its own.
    let mut s = Session::default();
    s.open_files(paths.iter().map(|p| (planck_engine::file_name(p), std::fs::read(p).unwrap())).collect()).unwrap();
    let given = s.folder()[1].clone();
    assert_eq!(shot_of(&mut s, &given), Shot::default());
}

#[test]
fn stitch_run_takes_the_distortion_as_the_core_does() {
    let dir = temp_dir("stitch-distortion");
    let _cleanup = crate::Cleanup(dir.clone());
    let paths = frames(&dir);
    let mut s = Session::default();
    for (bad, key) in [(json!({"distortion": "much"}), "distortion"), (json!({"estimateDistortion": 1}), "estimateDistortion")] {
        let mut p = json!({"paths": texts(&paths), "path": dir.join("a.tif"), "fov": 30.0});
        p.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        let e = s.run("stitch.run", &p).unwrap_err();
        assert!(e.contains(key), "{e}");
    }
    s.run("stitch.run", &json!({"paths": texts(&paths), "path": dir.join("b.tif"), "fov": 30.0, "distortion": -0.04})).unwrap();
    settle(&mut s);
    let given: Vec<(String, Vec<u8>)> = paths.iter().map(|p| (planck_engine::file_name(p), std::fs::read(p).unwrap())).collect();
    let opts = stitch::Options { fov_deg: Some(30.0), distortion: Some(-0.04), ..Default::default() };
    let core = s.stitch_bytes(&given, opts).unwrap();
    let report = s.stitch_report().unwrap();
    assert_eq!(report.notes, core.report.notes);
    assert!((report.distortion + 0.04).abs() < 1e-6);
    assert!(report.notes.iter().any(|n| n.starts_with("lens distortion corrected (as given)")), "{:?}", report.notes);
}
