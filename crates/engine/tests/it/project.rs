//! Analysis projects (`NAME.planck-project.json`): made from a folder, opened, saved into, added to and closed.

use std::path::Path;

use planck_engine::Session;
use planck_engine::analysis::{SidecarState, sidecar_path};
use serde_json::{Value, json};

use super::{Cleanup, opened, temp_dir, tiff};

fn labels(s: &Session) -> Vec<String> {
    s.doc().unwrap().measurements.iter().map(|m| m.display_label()).collect()
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn a_project_holds_its_files_analyses_in_one_file() {
    let dir = temp_dir("project");
    let _cleanup = Cleanup(dir.clone());
    let images = dir.join("images");
    std::fs::create_dir_all(&images).unwrap();
    let (a, b, c) = (images.join("a.tiff"), images.join("b.tiff"), images.join("c.tiff"));
    for (p, base) in [(&a, 10.0), (&b, 20.0), (&c, 30.0)] {
        tiff(p, 8, 6, base);
    }
    // b has a sidecar: the project takes it in.
    let mut s = opened(&b);
    s.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "FromSidecar"}]})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    let b_sidecar = std::fs::read(sidecar_path(&b)).unwrap();

    // A new project from a's folder, with a's analysis as it is now (not saved anywhere yet).
    let mut s = opened(&a);
    s.run("measure.add", &json!({"items": [{"shape": [2, 2], "name": "Unsaved"}]})).unwrap();
    let project = dir.join("survey.planck-project.json");
    let msg = s.run("project.new", &json!({"path": project})).unwrap();
    assert_eq!(msg, "Saved the project survey.planck-project.json (3 files)");
    assert_eq!(s.project().and_then(Path::file_name), project.file_name());
    assert!(!s.unsaved(), "a's analysis is in the project now");
    assert!(!sidecar_path(&a).exists(), "no sidecar written");
    let v = read(&project);
    assert_eq!((v["planck"].as_str(), v["version"].as_u64()), (Some("project"), Some(1)));
    let paths: Vec<&str> = v["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["images/a.tiff", "images/b.tiff", "images/c.tiff"], "relative, with /");
    assert_eq!(v["files"][0]["analysis"]["measurements"][0]["name"], "Unsaved");
    assert_eq!(v["files"][1]["analysis"]["measurements"][0]["name"], "FromSidecar");
    assert_eq!(v["files"][2]["analysis"], Value::Null);
    assert_eq!(s.folder().len(), 3);

    // Saving goes into the project; the sidecars stay as they were.
    s.run("file.openAt", &json!({"index": 1})).unwrap();
    settled(&mut s);
    assert_eq!(labels(&s), ["FromSidecar"]);
    s.run("measure.rename", &json!({"name": "FromSidecar", "to": "InProject"})).unwrap();
    assert_eq!(s.run("analysis.save", &Value::Null).unwrap(), "Saved the analysis to the project survey.planck-project.json");
    assert_eq!(std::fs::read(sidecar_path(&b)).unwrap(), b_sidecar, "b's sidecar untouched");
    assert_eq!(read(&project)["files"][1]["analysis"]["measurements"][0]["name"], "InProject");

    // Opened again, by a new session, from another folder: the first file, with the project's analyses.
    let mut again = Session::default();
    let msg = again.run("project.open", &json!({"path": project})).unwrap();
    assert!(msg.starts_with("Project survey.planck-project.json: Opened a.tiff"), "{msg}");
    assert!(msg.ends_with("; analysis from the project survey.planck-project.json"), "{msg}");
    assert_eq!(labels(&again), ["Unsaved"]);
    assert_eq!(again.sidecar_state(), SidecarState::Applied);
    assert!(!again.unsaved());
    // c has none: it opens as it is.
    again.open(&c, false).unwrap();
    assert!(again.project().is_some(), "still in the project");
    assert!(labels(&again).is_empty());

    // Added and taken out (not the open one); the project is saved each time.
    let d = images.join("d.tiff");
    tiff(&d, 8, 6, 40.0);
    assert_eq!(again.run("project.add", &json!({"paths": [d, a]})).unwrap(), "Added 1 file to survey.planck-project.json");
    assert_eq!(again.folder().len(), 4);
    assert!(again.run("project.remove", &json!({"path": c})).unwrap_err().contains("open"));
    again.run("project.remove", &json!({"path": a})).unwrap();
    let paths: Vec<String> = read(&project)["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().to_owned()).collect();
    assert_eq!(paths, ["images/b.tiff", "images/c.tiff", "images/d.tiff"]);

    // A file opened from elsewhere leaves the project; so does closing it, after which saving writes the sidecar.
    again.open(&a, true).unwrap();
    assert_eq!(again.project(), None);
    let mut s = Session::default();
    s.run("project.open", &json!({"path": project})).unwrap();
    assert_eq!(s.run("project.close", &Value::Null).unwrap(), "Closed the project survey.planck-project.json");
    assert_eq!(s.project(), None);
    assert_eq!(s.folder().len(), 4, "b's folder, listed");
    assert!(s.run("project.add", &json!({"paths": [d]})).is_err(), "no project");
    // b's sidecar was not read: kept unless replaced.
    assert!(s.run("analysis.save", &Value::Null).unwrap_err().contains("planck keeps it"));
}

#[test]
fn a_project_is_written_only_where_it_may_be_and_read_only_if_it_is_one() {
    let dir = temp_dir("project-refused");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let mut s = opened(&a);
    // Not its name, not over another file, not over the thermogram.
    let other = dir.join("notes.planck-project.json");
    std::fs::write(&other, "{\"planck\": \"analysis\"}").unwrap();
    for (path, why) in [(dir.join("p.json"), "planck-project.json"), (other.clone(), "can't read it as a project")] {
        let e = s.run("project.new", &json!({"path": path})).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "{\"planck\": \"analysis\"}");
    // Refused when opened: not a project, a newer one, unknown keys, a file named twice, an analysis not an object,
    // none of its files opening. The open file and project stay.
    let p = dir.join("p.planck-project.json");
    s.run("project.new", &json!({"path": p, "files": [a]})).unwrap();
    for (bad, why) in [
        (json!({"planck": "analysis", "version": 1, "files": []}), "not a planck project"),
        (json!({"planck": "project", "version": 2, "files": []}), "newer planck"),
        (json!({"planck": "project", "version": 1, "files": [], "extra": 1}), "unknown key"),
        (json!({"planck": "project", "version": 1, "files": [{"path": "a.tiff"}, {"path": "./a.tiff"}]}), "listed twice"),
        (json!({"planck": "project", "version": 1, "files": [{"path": "a.tiff", "analysis": [1]}]}), "an object"),
        (json!({"planck": "project", "version": 1, "files": [{"path": "gone.tiff"}]}), "none of"),
        (json!({"planck": "project", "version": 1, "files": []}), "no thermograms"),
    ] {
        let q = dir.join("q.planck-project.json");
        std::fs::write(&q, bad.to_string()).unwrap();
        let e = s.run("project.open", &json!({"path": q})).unwrap_err();
        assert!(e.contains(why), "{bad}: {e}");
        assert_eq!(s.project().and_then(Path::file_name), p.file_name(), "{bad}");
    }
    // An analysis the project holds that this image refuses: said, and the file opens as it is.
    let mut v = read(&p);
    v["files"][0]["analysis"] = json!({"planck": "analysis", "version": 99});
    std::fs::write(&p, v.to_string()).unwrap();
    let mut s = Session::default();
    let msg = s.run("project.open", &json!({"path": p})).unwrap();
    assert!(msg.contains("the project's analysis not applied"), "{msg}");
    assert!(matches!(s.sidecar_state(), SidecarState::Refused(_)));
}

#[test]
fn a_file_named_through_dot_dot_is_the_projects_own() {
    let dir = temp_dir("project-dots");
    let _cleanup = Cleanup(dir.clone());
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let (a, b) = (dir.join("a.tiff"), dir.join("b.tiff"));
    tiff(&a, 8, 6, 10.0);
    tiff(&b, 8, 6, 20.0);
    let via = |name: &str| dir.join("sub").join("..").join(name);
    let mut s = opened(&via("a.tiff"));
    s.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "Kept"}]})).unwrap();
    let p = dir.join("sub").join("..").join("p.planck-project.json");
    s.run("project.new", &json!({"path": p})).unwrap();
    assert_eq!(s.position(), Some((0, 2)), "the open file is found among the project's");
    assert_eq!(s.run("analysis.save", &Value::Null).unwrap(), "Saved the analysis to the project p.planck-project.json");
    let mut s = Session::default();
    s.use_project(&p).unwrap();
    s.open(&via("a.tiff"), false).unwrap();
    assert!(s.project().is_some());
    assert_eq!(labels(&s), ["Kept"]);
    assert_eq!(s.position(), Some((0, 2)));
}

/// Waits for a background open or folder search to end.
fn settled(s: &mut Session) {
    let start = std::time::Instant::now();
    while s.searching().is_some() {
        assert!(start.elapsed() < std::time::Duration::from_secs(60), "the background open or search never ended");
        std::thread::sleep(std::time::Duration::from_millis(2));
        s.poll();
    }
}

#[test]
fn arrows_go_through_the_projects_files_in_its_order() {
    let dir = temp_dir("project-step");
    let _cleanup = Cleanup(dir.clone());
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let (a, b, c, d) = (dir.join("a.tiff"), dir.join("b.tiff"), dir.join("c.tiff"), other.join("d.tiff"));
    for (p, base) in [(&a, 10.0), (&b, 20.0), (&c, 30.0), (&d, 40.0)] {
        tiff(p, 8, 6, base);
    }
    // c, then d in another folder, then a; b (in c's folder) is left out.
    let mut s = opened(&c);
    s.run("project.new", &json!({"path": dir.join("p.planck-project.json"), "files": [c, d, a]})).unwrap();
    let shown = |s: &Session| s.doc().unwrap().path.file_name().unwrap().to_string_lossy().into_owned();
    s.run("file.next", &Value::Null).unwrap();
    settled(&mut s);
    assert_eq!((shown(&s), s.position()), ("d.tiff".to_owned(), Some((1, 3))));
    s.run("file.next", &Value::Null).unwrap();
    settled(&mut s);
    assert_eq!(shown(&s), "a.tiff");
    s.run("file.next", &Value::Null).unwrap();
    settled(&mut s);
    assert_eq!(shown(&s), "a.tiff", "the last stays");
    s.run("file.previous", &Value::Null).unwrap();
    settled(&mut s);
    assert_eq!(shown(&s), "d.tiff");
    assert!(s.project().is_some(), "still in the project");
    assert_eq!(s.folder().len(), 3);
}

#[test]
fn a_new_project_keeps_what_is_shown_and_never_replaces_one_unasked() {
    let dir = temp_dir("project-new");
    let _cleanup = Cleanup(dir.clone());
    let (a, b) = (dir.join("a.tiff"), dir.join("b.tiff"));
    tiff(&a, 8, 6, 10.0);
    tiff(&b, 8, 6, 20.0);
    let mut s = opened(&a);
    s.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "Shown"}]})).unwrap();
    let p = dir.join("p.planck-project.json");
    // Without the open file: refused, nothing written, the changes still there.
    let e = s.run("project.new", &json!({"path": p, "files": [b]})).unwrap_err();
    assert!(e.contains("must hold the open file"), "{e}");
    assert!(!p.exists() && s.unsaved() && s.project().is_none());
    s.run("project.new", &json!({"path": p, "files": [a, b]})).unwrap();
    // b's analysis, saved only in the project.
    s.run("file.next", &Value::Null).unwrap();
    settled(&mut s);
    s.run("measure.add", &json!({"items": [{"shape": [2, 2], "name": "OnlyInProject"}]})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    // Over the open project, or over another unasked: refused.
    let e = s.run("project.new", &json!({"path": p, "replace": true})).unwrap_err();
    assert!(e.contains("is the project open"), "{e}");
    let q = dir.join("q.planck-project.json");
    std::fs::write(&q, r#"{"planck":"project","version":1,"files":[]}"#).unwrap();
    let e = s.run("project.new", &json!({"path": q})).unwrap_err();
    assert!(e.contains("planck keeps it"), "{e}");
    // Replaced when asked, its files keeping the analyses the open project holds (not their sidecars).
    s.run("project.new", &json!({"path": q, "replace": true})).unwrap();
    let v = read(&q);
    assert_eq!(v["files"][0]["analysis"]["measurements"][0]["name"], "Shown");
    assert_eq!(v["files"][1]["analysis"]["measurements"][0]["name"], "OnlyInProject");
    assert_eq!(s.project().and_then(Path::file_name), q.file_name());
    // The open file isn't taken out.
    let e = s.run("project.remove", &json!({"path": b})).unwrap_err();
    assert!(e.contains("open"), "{e}");
}

#[test]
fn a_project_changed_elsewhere_or_holding_a_refused_analysis_is_kept() {
    let dir = temp_dir("project-kept");
    let _cleanup = Cleanup(dir.clone());
    let (a, b) = (dir.join("a.tiff"), dir.join("b.tiff"));
    tiff(&a, 8, 6, 10.0);
    tiff(&b, 8, 6, 20.0);
    let p = dir.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": p, "files": [a, b]})).unwrap();
    // Another session (a second window, planck-cli) saves into it: this one's next save is refused, nothing lost.
    let mut other = Session::default();
    other.use_project(&p).unwrap();
    other.open(&b, false).unwrap();
    other.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "Elsewhere"}]})).unwrap();
    // A later time stamp, even on a coarse clock.
    std::thread::sleep(std::time::Duration::from_millis(20));
    other.run("analysis.save", &Value::Null).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": [2, 2], "name": "Here"}]})).unwrap();
    let e = s.run("analysis.save", &Value::Null).unwrap_err();
    assert!(e.contains("changed since planck read it"), "{e}");
    assert_eq!(read(&p)["files"][1]["analysis"]["measurements"][0]["name"], "Elsewhere");
    assert!(s.unsaved());
    // Opened again, it saves.
    let mut s = Session::default();
    s.run("project.open", &json!({"path": p})).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": [2, 2], "name": "Here"}]})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    // An analysis this file refuses: a plain save keeps it; Save as… to the project, or replace, writes over it.
    let mut v = read(&p);
    v["files"][0]["analysis"] = json!({"planck": "analysis", "version": 99});
    std::fs::write(&p, v.to_string()).unwrap();
    let mut s = Session::default();
    s.run("project.open", &json!({"path": p})).unwrap();
    let e = s.run("analysis.save", &Value::Null).unwrap_err();
    assert!(e.contains("planck keeps it"), "{e}");
    assert_eq!(read(&p)["files"][0]["analysis"]["version"], 99);
    s.run("analysis.save", &json!({"path": p})).unwrap();
    assert_eq!(read(&p)["files"][0]["analysis"]["version"], 1);
    assert_eq!(read(&p)["planck"], "project", "still a project");
    // An analysis is never saved over a project (not the open one either way).
    let q = dir.join("q.planck-project.json");
    std::fs::copy(&p, &q).unwrap();
    let e = s.run("analysis.save", &json!({"path": q})).unwrap_err();
    assert!(e.contains("is a planck project"), "{e}");
    assert_eq!(read(&q)["planck"], "project");
}

#[test]
fn a_project_of_a_folder_leaves_out_ordinary_images() {
    let dir = temp_dir("project-photos");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    std::fs::write(dir.join("holiday.jpg"), b"\xff\xd8\xff\xe0 not a thermogram").unwrap();
    let mut s = opened(&a);
    assert_eq!(s.folder().len(), 2);
    s.run("project.new", &json!({"path": dir.join("p.planck-project.json")})).unwrap();
    assert_eq!(s.folder().len(), 1);
    assert_eq!(s.position(), Some((0, 1)));
}

#[test]
fn a_refused_analysis_in_the_project_outlives_what_is_done_to_the_sidecar() {
    let dir = temp_dir("project-refused-kept");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let p = dir.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": p})).unwrap();
    let mut v = read(&p);
    v["files"][0]["analysis"] = json!({"planck": "analysis", "version": 99});
    std::fs::write(&p, v.to_string()).unwrap();
    let mut s = Session::default();
    s.run("project.open", &json!({"path": p})).unwrap();
    // Saved as a sidecar beside it, then that sidecar applied: the project's entry is still kept on a plain save.
    let side = sidecar_path(&a);
    s.run("analysis.save", &json!({"path": side})).unwrap();
    s.run("analysis.apply", &json!({"path": side})).unwrap();
    let e = s.run("analysis.save", &Value::Null).unwrap_err();
    assert!(e.contains("planck keeps it"), "{e}");
    assert_eq!(read(&p)["files"][0]["analysis"]["version"], 99);
    // A new project from here holds the file's analysis as it is now: its plain save works.
    let q = dir.join("q.planck-project.json");
    let mut t = Session::default();
    t.run("project.open", &json!({"path": p})).unwrap();
    t.run("project.new", &json!({"path": q})).unwrap();
    t.run("analysis.save", &Value::Null).unwrap();
    // Saved with replace: gone, and a plain save works from then on.
    s.run("analysis.save", &json!({"replace": true})).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "After"}]})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    assert_eq!(read(&p)["files"][0]["analysis"]["measurements"][0]["name"], "After");
}

#[test]
fn an_analysis_is_never_saved_over_a_project_or_a_file_too_large_to_tell() {
    let dir = temp_dir("project-not-over");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let mut s = opened(&a);
    // A project where the sidecar would go: not written over, even with replace.
    let side = sidecar_path(&a);
    let project = r#"{"planck":"project","version":1,"files":[]}"#;
    std::fs::write(&side, project).unwrap();
    let e = s.run("analysis.save", &json!({"replace": true})).unwrap_err();
    assert!(e.contains("is a planck project"), "{e}");
    assert_eq!(std::fs::read_to_string(&side).unwrap(), project);
    // Larger than any analysis: planck can't tell what it is, so it stays.
    let big = dir.join("big.json");
    std::fs::write(&big, vec![b' '; (planck_engine::analysis::MAX_LEN + 1) as usize]).unwrap();
    let e = s.run("analysis.save", &json!({"path": big})).unwrap_err();
    assert!(e.contains("larger than any analysis"), "{e}");
    assert_eq!(std::fs::metadata(&big).unwrap().len(), planck_engine::analysis::MAX_LEN + 1);
}

#[test]
fn a_projects_file_the_folder_probe_passes_over_is_still_reached() {
    let dir = temp_dir("project-probe");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    // A Testo file named as a photo: the probe passes it over (only .bmt names are searched), opening reads it.
    let odd = dir.join("odd.jpg");
    std::fs::write(&odd, super::fixture::Bmt::ramp(4, 3, 8000, 9000).bytes()).unwrap();
    assert!(!planck_thermogram::probe(&odd) && planck_thermogram::Thermogram::open(&odd).is_ok());
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": dir.join("p.planck-project.json"), "files": [a, odd]})).unwrap();
    s.run("file.next", &Value::Null).unwrap();
    settled(&mut s);
    assert_eq!(s.position(), Some((1, 2)));
}

#[test]
fn a_name_a_project_cant_read_back_is_refused_before_writing() {
    let dir = temp_dir("project-nul");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let p = dir.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": p})).unwrap();
    let before = std::fs::read(&p).unwrap();
    let e = s.run("project.add", &json!({"paths": ["b\u{0}.tiff"]})).unwrap_err();
    assert!(e.contains("can't hold"), "{e}");
    assert_eq!(std::fs::read(&p).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn links_keep_the_files_and_the_project_they_name() {
    let dir = temp_dir("project-links");
    let _cleanup = Cleanup(dir.clone());
    let (survey, archive) = (dir.join("survey"), dir.join("archive"));
    std::fs::create_dir_all(archive.join("sub")).unwrap();
    std::fs::create_dir_all(&survey).unwrap();
    tiff(&survey.join("a.tiff"), 8, 6, 10.0);
    tiff(&archive.join("a.tiff"), 8, 6, 30.0);
    std::os::unix::fs::symlink(archive.join("sub"), survey.join("link")).unwrap();
    // `survey/link/../a.tiff` is the archive's a.tiff, not the survey's.
    let via = survey.join("link").join("..").join("a.tiff");
    let mut s = opened(&via);
    let p = dir.join("p.planck-project.json");
    s.run("project.new", &json!({"path": p, "files": [via]})).unwrap();
    let mut other = Session::default();
    other.use_project(&p).unwrap();
    other.open(&survey.join("a.tiff"), false).unwrap();
    assert!(other.project().is_none(), "the survey's a.tiff is not in the project");
    // A project opened through a link is saved to the file linked to.
    let link = dir.join("linked.planck-project.json");
    std::os::unix::fs::symlink(&p, &link).unwrap();
    let mut s = Session::default();
    s.run("project.open", &json!({"path": link})).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "ThroughLink"}]})).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link stays a link");
    assert_eq!(read(&p)["files"][0]["analysis"]["measurements"][0]["name"], "ThroughLink");
}

#[cfg(unix)]
#[test]
fn a_project_in_a_linked_folder_names_its_files_so_they_read_back() {
    let dir = temp_dir("project-linked-folder");
    let _cleanup = Cleanup(dir.clone());
    let (survey, archive) = (dir.join("survey"), dir.join("archive"));
    std::fs::create_dir_all(archive.join("sub")).unwrap();
    std::fs::create_dir_all(&survey).unwrap();
    tiff(&survey.join("a.tiff"), 8, 6, 10.0);
    tiff(&archive.join("a.tiff"), 8, 6, 30.0);
    std::os::unix::fs::symlink(archive.join("sub"), survey.join("link")).unwrap();
    // The project in survey/link (really archive/sub): `../a.tiff` would read back as the archive's.
    let p = survey.join("link").join("p.planck-project.json");
    let mut s = opened(&survey.join("a.tiff"));
    s.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "Survey"}]})).unwrap();
    s.run("project.new", &json!({"path": p, "files": [survey.join("a.tiff")]})).unwrap();
    let mut again = Session::default();
    again.run("project.open", &json!({"path": p})).unwrap();
    assert_eq!(labels(&again), ["Survey"], "the survey's a.tiff, with its analysis");
}

#[test]
fn a_difference_between_measurements_goes_into_the_project_and_back() {
    let dir = temp_dir("project-difference");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let p = dir.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "One"}, {"shape": [5, 4], "name": "Two"}]})).unwrap();
    s.run("measure.addDifference", &json!({"a": "One", "b": "Two"})).unwrap();
    let before = format!("{:?}", s.differences());
    s.run("project.new", &json!({"path": p})).unwrap();
    assert!(read(&p)["files"][0]["analysis"]["differences"].is_array());
    let mut again = Session::default();
    again.run("project.open", &json!({"path": p})).unwrap();
    assert_eq!(format!("{:?}", again.differences()), before);
    assert!(!again.differences().is_empty());
}

#[test]
fn a_project_replaced_with_the_same_length_and_time_is_still_noticed() {
    let dir = temp_dir("project-same-stamp");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let p = dir.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": p})).unwrap();
    // Another revision of the same length, its time put back as a sync or a restore may.
    let text = std::fs::read_to_string(&p).unwrap();
    let time = std::fs::metadata(&p).unwrap().modified().unwrap();
    let other = text.replacen("planck 0.", "planck 9.", 1);
    assert_eq!(other.len(), text.len());
    assert_ne!(other, text);
    std::fs::write(&p, &other).unwrap();
    std::fs::File::options().write(true).open(&p).unwrap().set_modified(time).unwrap();
    let e = s.run("analysis.save", &Value::Null).unwrap_err();
    assert!(e.contains("changed since planck read it"), "{e}");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), other);
}

#[test]
fn a_folder_or_a_missing_file_is_named_so_it_reads_back() {
    let dir = temp_dir("project-entries");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let p = dir.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": p})).unwrap();
    let before = std::fs::read(&p).unwrap();
    // The project's own folder: refused, the project as it was.
    let e = s.run("project.add", &json!({"paths": [dir]})).unwrap_err();
    assert!(e.contains("is a folder"), "{e}");
    assert_eq!(std::fs::read(&p).unwrap(), before);
    // A missing file above the project's folder: written absolute (it can't be checked), and the project reads back.
    let gone = dir.parent().unwrap().join("gone-planck-test.tiff");
    s.run("project.add", &json!({"paths": [gone]})).unwrap();
    let v = read(&p);
    let written = v["files"][1]["path"].as_str().unwrap();
    assert!(!written.starts_with(".."), "{written}");
    let mut again = Session::default();
    again.run("project.open", &json!({"path": p})).unwrap();
    assert_eq!(again.folder().len(), 2);
    // A project is taken before its file opens, not under an analysis already on screen.
    assert!(again.use_project(&p).unwrap_err().contains("before its file opens"));
}

#[cfg(unix)]
#[test]
fn a_new_project_through_link_dot_dot_goes_where_the_link_leads() {
    let dir = temp_dir("project-new-link");
    let _cleanup = Cleanup(dir.clone());
    let (survey, archive) = (dir.join("survey"), dir.join("archive"));
    std::fs::create_dir_all(archive.join("sub")).unwrap();
    std::fs::create_dir_all(&survey).unwrap();
    let a = survey.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    std::os::unix::fs::symlink(archive.join("sub"), survey.join("link")).unwrap();
    // A project already in survey: not the one `survey/link/../p` names.
    let mine = survey.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": mine})).unwrap();
    let kept = std::fs::read(&mine).unwrap();
    s.run("project.close", &Value::Null).unwrap();
    s.run("project.new", &json!({"path": survey.join("link").join("..").join("p.planck-project.json"), "replace": true})).unwrap();
    assert_eq!(std::fs::read(&mine).unwrap(), kept, "survey's project untouched");
    assert!(archive.join("p.planck-project.json").is_file());
}

#[cfg(unix)]
#[test]
fn a_project_named_with_dot_dot_inside_a_linked_folder_finds_its_files() {
    let dir = temp_dir("project-dotdot-linked");
    let _cleanup = Cleanup(dir.clone());
    let real = dir.join("real");
    std::fs::create_dir_all(real.join("proj").join("sub")).unwrap();
    std::os::unix::fs::symlink(&real, dir.join("lnk")).unwrap();
    let sub = dir.join("lnk").join("proj").join("sub");
    let a = sub.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let p = sub.join("..").join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": p})).unwrap();
    assert_eq!(read(&dir.join("lnk").join("proj").join("p.planck-project.json"))["files"][0]["path"], "sub/a.tiff");
    let mut again = Session::default();
    again.use_project(&p).unwrap();
    again.open(&a, false).unwrap();
    assert!(again.project().is_some(), "a.tiff through the link is the project's");
}

/// A project reads and lists the files it names past a read guard: under one, none is made, opened or taken.
#[test]
fn no_project_under_a_read_guard() {
    let dir = temp_dir("project-guard");
    let _cleanup = Cleanup(dir.clone());
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let p = dir.join("p.planck-project.json");
    opened(&a).run("project.new", &json!({"path": p})).unwrap();
    let guard = |s: &mut Session| s.set_read_guard(Some(std::sync::Arc::new(|_: &Path| true)));
    let mut s = Session::default();
    guard(&mut s);
    assert!(s.use_project(&p).unwrap_err().contains("limited to a folder"));
    assert!(s.run("project.open", &json!({"path": p})).unwrap_err().contains("limited to a folder"));
    let mut s = Session::default();
    guard(&mut s);
    s.open(&a, false).unwrap();
    let other = dir.join("q.planck-project.json");
    assert!(s.run("project.new", &json!({"path": other})).unwrap_err().contains("limited to a folder"));
    assert!(!other.exists() && s.project().is_none());
}

/// A project takes in only saved analyses: other JSON beside a file, or one nested deeper than a project can hold,
/// is left out (the file is then held as it is), and the project still opens.
#[test]
fn a_project_takes_in_saved_analyses_only() {
    let dir = temp_dir("project-takes");
    let _cleanup = Cleanup(dir.clone());
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b, c) = (dir.join("a.tiff"), dir.join("b.tiff"), dir.join("c.tiff"));
    for f in [&a, &b, &c] {
        tiff(f, 8, 6, 10.0);
    }
    std::fs::write(sidecar_path(&b), r#"{"note": "survey"}"#).unwrap();
    let deep = format!(r#"{{"planck": "analysis", "x": {}1{}}}"#, "[".repeat(126), "]".repeat(126));
    std::fs::write(sidecar_path(&c), deep).unwrap();
    let p = dir.join("p.planck-project.json");
    opened(&a).run("project.new", &json!({"path": p})).unwrap();
    let saved = read(&p);
    assert_eq!(saved["files"][1]["analysis"], Value::Null, "not an analysis");
    assert_eq!(saved["files"][2]["analysis"], Value::Null, "too deep for a project");
    let mut s = Session::default();
    s.run("project.open", &json!({"path": p})).unwrap();
    let mut s = Session::default();
    s.use_project(&p).unwrap();
    s.open(&b, false).unwrap();
    assert!(matches!(s.sidecar_state(), SidecarState::None), "b opens as it is");
}

/// `replace` writes over a planck project, not over any JSON marked as one.
#[test]
fn replace_writes_only_over_a_project_planck_reads() {
    let dir = temp_dir("project-replace-check");
    let _cleanup = Cleanup(dir.clone());
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let p = dir.join("p.planck-project.json");
    let notes = r#"{"planck": "project", "notes": "survey notes"}"#;
    std::fs::write(&p, notes).unwrap();
    let e = opened(&a).run("project.new", &json!({"path": p, "replace": true})).unwrap_err();
    assert!(e.contains("can't read it as a project"), "{e}");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), notes);
}

/// A read guard closes an open project: its list and analyses would reach past it.
#[test]
fn a_read_guard_closes_the_project() {
    let dir = temp_dir("project-guard-closes");
    let _cleanup = Cleanup(dir.clone());
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.tiff"), dir.join("b.tiff"));
    tiff(&a, 8, 6, 10.0);
    tiff(&b, 8, 6, 20.0);
    let p = dir.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": p})).unwrap();
    assert_eq!(s.position(), Some((0, 2)));
    // A guard that lets a.tiff be read, not b.tiff.
    s.set_read_guard(Some(std::sync::Arc::new(|p: &Path| p.file_name().is_some_and(|n| n == "a.tiff"))));
    assert!(s.project().is_none());
    assert_eq!(s.position(), Some((0, 1)), "the folder listed again, as the guard lets it");
    // As a closed project leaves it: the sidecar wasn't read, so a plain save doesn't write over one there.
    assert!(matches!(s.sidecar_state(), SidecarState::None));
    std::fs::write(sidecar_path(&a), "{}").unwrap();
    let e = s.run("analysis.save", &Value::Null).unwrap_err();
    assert!(e.contains("opened without it"), "{e}");
    assert_eq!(std::fs::read_to_string(sidecar_path(&a)).unwrap(), "{}");
}

/// Opening a project tries at most as many files that are there but don't open as ←/→ would.
#[test]
fn opening_a_project_gives_up_after_as_many_failed_reads_as_the_arrows() {
    let dir = temp_dir("project-open-bound");
    let _cleanup = Cleanup(dir.clone());
    std::fs::create_dir_all(&dir).unwrap();
    let good = dir.join("z.tiff");
    tiff(&good, 8, 6, 10.0);
    let mut files: Vec<String> = (0..planck_engine::folder::MAX_FAILED_OPENS).map(|i| format!("bad{i:02}.tiff")).collect();
    for f in &files {
        std::fs::write(dir.join(f), b"not a thermogram").unwrap();
    }
    // Missing files cost nothing and aren't counted.
    files.insert(0, "gone.tiff".to_owned());
    let p = dir.join("p.planck-project.json");
    let list = |names: &[String]| -> Vec<Value> { names.iter().map(|n| json!({"path": n, "analysis": null})).collect() };
    let mut all = files.clone();
    all.push("z.tiff".to_owned());
    std::fs::write(&p, json!({"planck": "project", "version": 1, "files": list(&all)}).to_string()).unwrap();
    let e = Session::default().run("project.open", &json!({"path": p})).unwrap_err();
    assert!(e.contains("weren't tried"), "{e}");
    // One failed read fewer, and the good file is reached.
    let mut fewer = files.clone();
    fewer.pop();
    fewer.push("z.tiff".to_owned());
    std::fs::write(&p, json!({"planck": "project", "version": 1, "files": list(&fewer)}).to_string()).unwrap();
    let msg = Session::default().run("project.open", &json!({"path": p})).unwrap();
    assert!(msg.contains("z.tiff"), "{msg}");
}

/// A missing file named through a linked folder's `..` stays apart from the file of its name elsewhere, so the
/// project still opens.
#[cfg(unix)]
#[test]
fn a_missing_file_through_a_link_is_not_taken_for_another() {
    let dir = temp_dir("project-missing-link");
    let _cleanup = Cleanup(dir.clone());
    let (survey, archive) = (dir.join("survey"), dir.join("archive"));
    std::fs::create_dir_all(archive.join("sub")).unwrap();
    std::fs::create_dir_all(&survey).unwrap();
    tiff(&survey.join("a.tiff"), 8, 6, 10.0);
    tiff(&archive.join("a.tiff"), 8, 6, 30.0);
    std::os::unix::fs::symlink(archive.join("sub"), survey.join("link")).unwrap();
    let via = survey.join("link").join("..").join("a.tiff");
    let p = dir.join("p.planck-project.json");
    opened(&survey.join("a.tiff")).run("project.new", &json!({"path": p, "files": [survey.join("a.tiff"), via]})).unwrap();
    std::fs::remove_file(archive.join("a.tiff")).unwrap();
    let mut s = Session::default();
    let msg = s.run("project.open", &json!({"path": p})).unwrap();
    assert!(msg.contains("a.tiff"), "{msg}");
    assert_eq!(s.position(), Some((0, 2)));
}

/// A project reached through a linked folder is saved where it was read from: if the link is pointed elsewhere
/// meanwhile, even at an identical project, nothing is written.
#[cfg(unix)]
#[test]
fn a_save_never_follows_a_link_changed_since() {
    let dir = temp_dir("project-retarget");
    let _cleanup = Cleanup(dir.clone());
    let (one, two) = (dir.join("one"), dir.join("two"));
    for d in [&one, &two] {
        std::fs::create_dir_all(d).unwrap();
        tiff(&d.join("a.tiff"), 8, 6, 10.0);
    }
    let link = dir.join("survey");
    std::os::unix::fs::symlink(&one, &link).unwrap();
    let p = link.join("p.planck-project.json");
    opened(&link.join("a.tiff")).run("project.new", &json!({"path": p})).unwrap();
    std::fs::copy(one.join("p.planck-project.json"), two.join("p.planck-project.json")).unwrap();
    let before = std::fs::read(two.join("p.planck-project.json")).unwrap();
    let mut s = Session::default();
    s.run("project.open", &json!({"path": p})).unwrap();
    // The link now points at the other survey, whose project is byte for byte the same.
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&two, &link).unwrap();
    s.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "One"}]})).unwrap();
    let e = s.run("analysis.save", &Value::Null).unwrap_err();
    assert!(e.contains("another file"), "{e}");
    assert_eq!(std::fs::read(two.join("p.planck-project.json")).unwrap(), before, "the other survey's project is untouched");
    // With the link as it was, the save goes through.
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&one, &link).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
}

/// A file added through a folder that isn't there yet (`pending/../b.tiff`) is still the project's once the folder
/// appears.
#[test]
fn a_file_named_through_a_folder_made_later_stays_the_projects() {
    let dir = temp_dir("project-pending");
    let _cleanup = Cleanup(dir.clone());
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let p = dir.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": p})).unwrap();
    let pending = dir.join("pending").join("..").join("b.tiff");
    s.run("project.add", &json!({"paths": [pending]})).unwrap();
    std::fs::create_dir_all(dir.join("pending")).unwrap();
    tiff(&dir.join("b.tiff"), 8, 6, 20.0);
    s.open(&dir.join("b.tiff"), false).unwrap();
    assert!(s.project().is_some(), "b.tiff is the project's");
    s.open(&a, false).unwrap();
    s.run("project.remove", &json!({"path": dir.join("b.tiff")})).unwrap();
    assert_eq!(read(&p)["files"].as_array().unwrap().len(), 1);
}

/// A file named through `..` is one entry however it was named (its key holds no `..`), also through a folder made
/// later; and a path written twice by hand, `../` included, is refused.
#[test]
fn a_file_is_one_entry_however_it_is_named() {
    let dir = temp_dir("project-one-entry");
    let _cleanup = Cleanup(dir.clone());
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.tiff"), dir.join("b.tiff"));
    tiff(&a, 8, 6, 10.0);
    let p = dir.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": p})).unwrap();
    s.run("project.add", &json!({"paths": [dir.join("pending").join("..").join("b.tiff")]})).unwrap();
    tiff(&b, 8, 6, 20.0);
    s.run("project.add", &json!({"paths": [b]})).unwrap();
    assert_eq!(read(&p)["files"].as_array().unwrap().len(), 2, "b.tiff once");
    std::fs::create_dir_all(dir.join("pending")).unwrap();
    let mut other = Session::default();
    other.run("project.open", &json!({"path": p})).unwrap();
    assert_eq!(other.position(), Some((0, 2)));
    std::fs::create_dir_all(dir.join("sib")).unwrap();
    let sib = dir.join("sib").join("q.planck-project.json");
    std::fs::write(&sib, json!({"planck": "project", "version": 1, "files": [{"path": "../a.tiff"}, {"path": "../a.tiff"}]}).to_string()).unwrap();
    let e = Session::default().run("project.open", &json!({"path": sib})).unwrap_err();
    assert!(e.contains("listed twice"), "{e}");
}

/// A `..` after a link is resolved where the link points, also past a folder not there yet; and a path through a
/// dangling link is left as given, so nothing is written where the user didn't name.
#[cfg(unix)]
#[test]
fn a_dot_dot_after_a_link_never_names_another_file() {
    let dir = temp_dir("project-link-missing");
    let _cleanup = Cleanup(dir.clone());
    let (survey, archive) = (dir.join("survey"), dir.join("archive"));
    std::fs::create_dir_all(archive.join("sub")).unwrap();
    std::fs::create_dir_all(&survey).unwrap();
    let a = survey.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    tiff(&archive.join("a.tiff"), 8, 6, 30.0);
    std::os::unix::fs::symlink(archive.join("sub"), survey.join("link")).unwrap();
    let p = survey.join("p.planck-project.json");
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": p})).unwrap();
    // survey/link/missing/../../a.tiff is the archive's a.tiff once `missing` is made: not the survey's.
    let via = survey.join("link").join("missing").join("..").join("..").join("a.tiff");
    s.run("project.add", &json!({"paths": [via]})).unwrap();
    let files = read(&p)["files"].as_array().unwrap().clone();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files[1]["path"].as_str().unwrap().contains("archive"), "{files:?}");
    // Through a dangling link: no file is taken in through it (it could come to name one listed already).
    std::os::unix::fs::symlink(dir.join("nowhere"), survey.join("dangling")).unwrap();
    let e = s.run("project.add", &json!({"paths": [survey.join("dangling").join("..").join("a.tiff")]})).unwrap_err();
    assert!(e.contains("can't be followed"), "{e}");
    // Out of a name not there and back into a link: followed again (survey/missing/../link/.. is the archive), so
    // the survey's project is not replaced for it.
    let back = survey.join("missing").join("..").join("link").join("..").join("p.planck-project.json");
    let before = std::fs::read(&p).unwrap();
    s.run("project.close", &Value::Null).unwrap();
    s.run("project.new", &json!({"path": back, "replace": true})).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), before, "the survey's project untouched");
    assert!(archive.join("p.planck-project.json").exists(), "written where the path leads");
    s.run("project.close", &Value::Null).unwrap();
    // A project path through the dangling link: as given, so the survey's project isn't taken for it.
    let through = survey.join("dangling").join("..").join("p.planck-project.json");
    assert!(s.run("project.new", &json!({"path": through, "replace": true})).is_err());
    assert!(Session::default().run("project.open", &json!({"path": through})).is_err());
    assert_eq!(std::fs::read(&p).unwrap(), before);
}

/// Formulas are part of the analysis a project keeps for each file: saved into it and back when it is opened again.
#[test]
fn a_projects_analyses_keep_their_formulas() {
    let dir = temp_dir("project-formulas");
    let _cleanup = Cleanup(dir.clone());
    let a = dir.join("a.tiff");
    tiff(&a, 8, 6, 10.0);
    let mut s = opened(&a);
    s.run("measure.add", &json!({"items": [{"shape": [1, 1], "name": "Spot"}]})).unwrap();
    s.run("measure.addFormula", &json!({"name": "Hotter", "formula": "Spot + 1"})).unwrap();
    let project = dir.join("p.planck-project.json");
    s.run("project.new", &json!({"path": project})).unwrap();
    assert!(!s.unsaved(), "the formulas are in the project now");
    assert_eq!(read(&project)["files"][0]["analysis"]["formulas"][0]["formula"], "m[0] + 1", "by place");
    let mut again = Session::default();
    again.run("project.open", &json!({"path": project})).unwrap();
    let shown = again.formulas();
    assert_eq!(shown.len(), 1);
    assert_eq!((shown[0].name.as_str(), shown[0].text.as_str()), ("Hotter", "Spot + 1"));
    assert_eq!(shown[0].value, s.formulas()[0].value);
    assert!(!again.unsaved());
    // A formula changed is an unsaved change, saved into the project.
    again.run("measure.setFormula", &json!({"index": 0, "of": "Hotter", "formula": "Spot * 2"})).unwrap();
    assert!(again.unsaved());
    again.run("analysis.save", &Value::Null).unwrap();
    assert!(!again.unsaved());
    assert_eq!(read(&project)["files"][0]["analysis"]["formulas"][0]["formula"], "m[0] * 2");
}

#[test]
fn closing_the_file_shows_nothing_ends_a_search_and_keeps_the_project() {
    let dir = temp_dir("close-file");
    let _cleanup = Cleanup(dir.clone());
    let (a, b) = (dir.join("a.tiff"), dir.join("b.tiff"));
    for (p, base) in [(&a, 10.0), (&b, 20.0)] {
        tiff(p, 8, 6, base);
    }
    // Alone: closed, nothing is shown and no folder browsed; again, nothing to close.
    let mut s = opened(&a);
    let generation = s.generation();
    assert_eq!(s.run("file.close", &Value::Null).unwrap(), "Closed a.tiff");
    assert!(s.doc().is_none());
    assert_eq!(s.position(), None);
    assert!(s.folder().is_empty());
    assert_ne!(s.generation(), generation);
    assert!(s.run("file.close", &Value::Null).is_err());
    // A folder search going on ends with it.
    let mut s = opened(&a);
    s.run("file.next", &Value::Null).unwrap();
    s.run("file.close", &Value::Null).unwrap();
    assert!(s.searching().is_none());
    settled(&mut s);
    assert!(s.doc().is_none(), "the search opened nothing afterwards");
    // In a project: the project stays, and its file opens into it again.
    let mut s = opened(&a);
    s.run("project.new", &json!({"path": dir.join("p.planck-project.json"), "files": [a, b]})).unwrap();
    s.run("file.close", &Value::Null).unwrap();
    assert!(s.project().is_some());
    s.run("file.open", &json!({"path": b})).unwrap();
    settled(&mut s);
    assert!(s.project().is_some());
    assert_eq!(s.position(), Some((1, 2)));
}
