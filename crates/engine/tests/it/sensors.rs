//! A sensor log: each file opened without a climate takes the log's at its capture time; saved with the analysis,
//! naming the log.

use chrono::{DateTime, Duration, FixedOffset, TimeZone};
use planck_engine::Session;
use planck_thermogram::sensors::{Column, Columns};
use serde_json::{Value, json};

use super::{Cleanup, fixture, opened, temp_dir};

/// The fixture's capture time, and its camera's zone (+01:00).
const CAPTURED: u32 = 1_700_000_000;
const ZONE_MIN: i16 = 60;

fn captured(after_s: u32) -> DateTime<FixedOffset> {
    FixedOffset::east_opt(i32::from(ZONE_MIN) * 60).unwrap().timestamp_opt(i64::from(CAPTURED + after_s), 0).unwrap()
}

/// A file captured `after_s` seconds after the fixture's time.
fn shot(dir: &std::path::Path, name: &str, after_s: u32) -> std::path::PathBuf {
    let path = dir.join(name);
    let b = fixture::Builder { captured: (CAPTURED + after_s, ZONE_MIN), ..fixture::Builder::gradient(40, 30, 5.0, 25.0) };
    std::fs::write(&path, b.jpeg()).unwrap();
    path
}

/// Readings every 10 minutes on the camera's wall clock (no offsets), from an hour before the fixture's time to two
/// after: warming inside, cooling outside.
fn log_text() -> String {
    let start = captured(0).naive_local() - Duration::hours(1);
    let mut s = "Zeit;Raum °C;Raum %rF;Aussen °C\n".to_owned();
    for i in 0..19 {
        let at = start + Duration::minutes(10 * i);
        let i = i as f64;
        s += &format!("{};{};{};{}\n", at.format("%d.%m.%Y %H:%M"), 20.0 + i * 0.1, 50.0 + i * 0.5, 3.0 - i * 0.2).replace('.', ",");
        // The dates' dots came back as commas: put them back.
        s = s.replace(&at.format("%d,%m,%Y").to_string(), &at.format("%d.%m.%Y").to_string());
    }
    s
}

fn columns() -> Value {
    json!({ "time": "zeit", "air": "Raum °C", "humidity": 3, "outside": "Aussen °C" })
}

fn load(s: &mut Session, dir: &std::path::Path, extra: Value) -> Result<String, String> {
    let path = dir.join("logger.csv");
    std::fs::write(&path, log_text()).unwrap();
    let mut p = columns();
    p["path"] = json!(path);
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    s.run("climate.loadLog", &p)
}

/// The climate the log gives at a capture time, as the format layer works it out.
fn expected(after_s: u32) -> (f64, f64, Option<f64>) {
    let cols = Columns {
        time: Column::Named("zeit".into()),
        air: Column::Named("Raum °C".into()),
        humidity: Column::Number(3),
        outside: Some(Column::Named("Aussen °C".into())),
    };
    let log = planck_thermogram::sensors::read(log_text().as_bytes(), &cols).unwrap();
    let s = log.at(captured(after_s), Duration::zero(), Duration::minutes(30)).unwrap();
    (s.air_c, s.humidity_pct, s.outside_c)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.005 + 1e-9
}

#[test]
fn a_file_without_a_climate_takes_the_logs_at_its_capture_time() {
    let dir = temp_dir("sensors-open");
    let (a, b) = (shot(&dir, "a.jpg", 0), shot(&dir, "b.jpg", 37 * 60));
    let mut s = Session::default();
    let msg = load(&mut s, &dir, json!({})).unwrap();
    assert!(msg.contains("19 readings"), "{msg}");
    let info = s.sensor_log_info().unwrap();
    assert!(info.has_outside && info.first < info.last);
    for (path, after) in [(&a, 0), (&b, 37 * 60)] {
        let msg = s.open(path, true).unwrap();
        assert!(msg.contains("from the sensor log logger.csv"), "{msg}");
        let (air, rh, out) = expected(after);
        let c = s.climate().unwrap();
        assert!(near(c.air_c, air) && near(c.humidity_pct, rh), "{c:?} vs {air}, {rh}");
        assert!(near(s.building().unwrap().outside_c.unwrap(), out.unwrap()));
        assert_eq!(s.climate_from(), Some("the sensor log logger.csv"));
        // The log gives it again: nothing to save.
        assert!(!s.unsaved());
    }
    // Later is warmer inside and colder outside in this log.
    let later = s.building().unwrap();
    s.open(&a, true).unwrap();
    let earlier = s.building().unwrap();
    assert!(later.climate.air_c > earlier.climate.air_c && later.outside_c < earlier.outside_c);
}

#[test]
fn a_climate_of_its_own_stays_until_taken_from_the_log() {
    let dir = temp_dir("sensors-own");
    let path = shot(&dir, "own.jpg", 0);
    let mut s = opened(&path);
    s.run("climate.set", &json!({ "air": 23, "humidity": 40 })).unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    // Loaded with a climate given: it stays.
    load(&mut s, &dir, json!({})).unwrap();
    assert_eq!((s.climate().unwrap().air_c, s.climate_from()), (23.0, None));
    // Its sidecar's climate on opening: it stays too.
    s.open(&path, true).unwrap();
    assert_eq!((s.climate().unwrap().air_c, s.climate_from()), (23.0, None));
    // Taken from the log by command: replaced.
    s.run("climate.fromLog", &Value::Null).unwrap();
    assert!(near(s.climate().unwrap().air_c, expected(0).0) && s.climate_from().is_some());
    assert!(s.unsaved());
    // Given by hand again: by hand.
    s.run("climate.set", &json!({ "air": 22, "humidity": 45 })).unwrap();
    assert_eq!(s.climate_from(), None);
}

#[test]
fn the_climate_from_the_log_is_saved_naming_it() {
    let dir = temp_dir("sensors-save");
    let path = shot(&dir, "saved.jpg", 0);
    let mut s = Session::default();
    load(&mut s, &dir, json!({})).unwrap();
    s.open(&path, true).unwrap();
    let taken = s.building().unwrap();
    s.run("analysis.save", &Value::Null).unwrap();
    let saved: Value = serde_json::from_slice(&std::fs::read(dir.join("saved.jpg.planck.json")).unwrap()).unwrap();
    assert_eq!(saved["climate"]["from"], "the sensor log logger.csv");
    // Read back without the log: the same climate, still naming where it came from, in the report too.
    let mut t = opened(&path);
    assert!(t.sensor_log_info().is_none());
    assert_eq!(t.building().unwrap(), taken);
    assert_eq!(t.climate_from(), Some("the sensor log logger.csv"));
    let line = planck_engine::climate::report_text(&taken.climate, planck_thermogram::Unit::Celsius, t.climate_from());
    assert!(line.contains("(from the sensor log logger.csv)") && !line.contains("by hand"), "{line}");
    // Refused: a source that isn't a name on one line.
    for from in [json!(""), json!("a\nb"), json!(7), json!("x".repeat(301))] {
        let mut v = saved.clone();
        v["climate"]["from"] = from.clone();
        assert!(t.apply_analysis(&v.to_string()).is_err(), "{from}");
    }
    // Given by hand: saved without, as before.
    t.run("climate.set", &json!({ "air": 21, "humidity": 50 })).unwrap();
    assert!(t.analysis_json().unwrap()["climate"].get("from").is_none());
}

#[test]
fn without_a_reading_near_the_capture_time_the_file_gets_no_climate_and_says_why() {
    let dir = temp_dir("sensors-miss");
    // Five hours later: past the log's end.
    let late = shot(&dir, "late.jpg", 5 * 3600);
    let mut s = Session::default();
    load(&mut s, &dir, json!({})).unwrap();
    let msg = s.open(&late, true).unwrap();
    assert!(msg.contains("no climate from the sensor log") && msg.contains("runs from"), "{msg}");
    assert!(s.climate().is_none());
    assert!(s.run("climate.fromLog", &Value::Null).is_err());
    // Readings 10 minutes apart, but only 5 allowed: none between them.
    let mid = shot(&dir, "mid.jpg", 4 * 60);
    load(&mut s, &dir, json!({ "maxGap": 5 })).unwrap();
    let msg = s.open(&mid, true).unwrap();
    assert!(msg.contains("10 min apart"), "{msg}");
    // The log's minutes drop the fixture's 20 seconds: a reading lies 20 s before its capture time. With the
    // logger's clock 4 minutes behind, that reading is the one 3 min 40 s after the fixture's time.
    load(&mut s, &dir, json!({ "maxGap": 5, "offset": 4 })).unwrap();
    let on = shot(&dir, "on.jpg", 220);
    let msg = s.open(&on, true).unwrap();
    // Named as the camera's clock has it: the log's 23:13 is 23:17 there, the capture time.
    let at = captured(220).format("%H:%M:%S").to_string();
    assert!(msg.contains(&format!("the reading at {at}")), "{msg}");
}

#[test]
fn outside_air_the_formula_cant_use_is_left_out_and_said() {
    let dir = temp_dir("sensors-warm-outside");
    let path = dir.join("warm.csv");
    let start = captured(0).naive_local() - Duration::minutes(10);
    let text = format!(
        "t,in,rh,out\n{},20,50,25\n{},20,50,25\n",
        start.format("%Y-%m-%dT%H:%M:%S"),
        (start + Duration::minutes(20)).format("%Y-%m-%dT%H:%M:%S")
    );
    std::fs::write(&path, text).unwrap();
    let mut s = opened(&shot(&dir, "w.jpg", 0));
    let msg = s.run("climate.loadLog", &json!({ "path": path, "time": 1, "air": 2, "humidity": 3, "outside": 4 })).unwrap();
    assert!(msg.contains("outside air left out"), "{msg}");
    assert!(s.climate().is_some() && s.building().unwrap().outside_c.is_none());
}

#[test]
fn a_removed_log_gives_no_more_climates_and_bad_settings_are_refused() {
    let dir = temp_dir("sensors-remove");
    let (a, b) = (shot(&dir, "a.jpg", 0), shot(&dir, "b.jpg", 600));
    let mut s = opened(&a);
    for bad in [
        json!({ "time": null }),
        json!({ "air": 0 }),
        json!({ "humidity": "nope" }),
        json!({ "maxGap": -1 }),
        json!({ "offset": 1e9 }),
        json!({ "humidity": true }),
    ] {
        assert!(load(&mut s, &dir, bad.clone()).is_err(), "{bad}");
        assert!(s.sensor_log_info().is_none(), "{bad}");
    }
    load(&mut s, &dir, json!({})).unwrap();
    assert!(s.climate().is_some());
    s.run("climate.removeLog", &Value::Null).unwrap();
    assert!(s.sensor_log_info().is_none() && s.climate().is_some(), "the file keeps what it took");
    assert!(s.run("climate.fromLog", &Value::Null).is_err() && s.run("climate.removeLog", &Value::Null).is_err());
    s.open(&b, true).unwrap();
    assert!(s.climate().is_none());
    // Without an outside column, a hand-given outside air goes with the climate taken, and that is said.
    s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": 0 })).unwrap();
    let path = dir.join("inside.csv");
    std::fs::write(&path, log_text()).unwrap();
    let msg = s.run("climate.loadLog", &json!({ "path": path, "time": 1, "air": 2, "humidity": 3 })).unwrap();
    assert!(!msg.contains("removed"), "a climate of its own stays: {msg}");
    let msg = s.run("climate.fromLog", &Value::Null).unwrap();
    assert!(msg.contains("outside air given before is removed") && s.building().unwrap().outside_c.is_none(), "{msg}");
    // So with an outside column the formula can't use (warmer than the inside air): left out, and the hand's said gone.
    let warm: String = log_text()
        .lines()
        .enumerate()
        .map(|(i, l)| if i == 0 { format!("{l}\n") } else { format!("{};30\n", l.rsplit_once(';').unwrap().0) })
        .collect();
    std::fs::write(&path, warm).unwrap();
    s.run("climate.set", &json!({ "air": 20, "humidity": 50, "outside": 0 })).unwrap();
    s.run("climate.loadLog", &json!({ "path": path, "time": 1, "air": 2, "humidity": 3, "outside": 4 })).unwrap();
    let msg = s.run("climate.fromLog", &Value::Null).unwrap();
    assert!(msg.contains("outside air left out") && msg.contains("given before is removed"), "{msg}");
    // Line numbers taken for the time read as 1970: said.
    let numbered: String = log_text().lines().enumerate().map(|(i, l)| if i == 0 { format!("Nr;{l}\n") } else { format!("{i};{l}\n") }).collect();
    std::fs::write(&path, numbered).unwrap();
    let msg = s.run("climate.loadLog", &json!({ "path": path, "time": 1, "air": 3, "humidity": 4 })).unwrap();
    assert!(msg.contains("1970"), "{msg}");
    // A name that isn't one line still saves.
    let mut t = opened(&b);
    t.load_sensor_log_bytes("bad\nname.csv", log_text().as_bytes(), planck_engine::sensors::settings_from(columns().as_object().unwrap()).unwrap())
        .unwrap();
    assert_eq!(t.climate_from(), Some("the sensor log bad name.csv"));
    t.run("analysis.save", &Value::Null).unwrap();
    // Too long, or with a line separator: cut and made one line, and read back as saved.
    let long = format!("{}\u{2028}{}.csv", "x".repeat(200), "y".repeat(200));
    t.load_sensor_log_bytes(&long, log_text().as_bytes(), planck_engine::sensors::settings_from(columns().as_object().unwrap()).unwrap()).unwrap();
    t.run("climate.fromLog", &Value::Null).unwrap();
    let from = t.climate_from().unwrap().to_owned();
    assert!(from.chars().count() <= planck_engine::climate::MAX_FROM && !from.contains('\u{2028}'), "{from}");
    t.run("analysis.save", &Value::Null).unwrap();
    assert_eq!(opened(&b).climate_from(), Some(from.as_str()));
}

#[test]
fn the_range_following_the_climate_follows_the_log_from_file_to_file() {
    let dir = temp_dir("sensors-range");
    let (a, b) = (shot(&dir, "a.jpg", 0), shot(&dir, "b.jpg", 50 * 60));
    let mut s = Session::default();
    load(&mut s, &dir, json!({})).unwrap();
    s.open(&a, true).unwrap();
    s.run("range.climate", &Value::Null).unwrap();
    let first = s.view().range;
    s.open(&b, true).unwrap();
    let second = s.view().range;
    assert_ne!(first, second);
    assert_eq!(Some(second), s.climate_span());
    // Taken as the file opened, range and all: nothing to save.
    assert!(!s.unsaved());
    // So with the climate set directly, not as a command.
    s.set_climate(18.0, 45.0, Some(Some(-2.0))).unwrap();
    assert_eq!(Some(s.view().range), s.climate_span());
}

#[test]
fn a_project_remembers_its_sensor_log_and_loads_it_again() {
    let dir = temp_dir("sensors-project");
    let (a, b) = (shot(&dir, "a.jpg", 0), shot(&dir, "b.jpg", 600));
    let project = dir.join("survey.planck-project.json");
    let mut s = Session::default();
    load(&mut s, &dir, json!({ "maxGap": 20, "offset": 1.5 })).unwrap();
    s.open(&a, true).unwrap();
    s.run("project.new", &json!({ "path": project, "files": [a, b] })).unwrap();
    let saved: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    // Beside the project: named relative to it, with the settings as the command takes them.
    assert_eq!(saved["sensors"]["path"], "logger.csv");
    assert_eq!((saved["sensors"]["maxGap"].as_f64(), saved["sensors"]["offset"].as_f64()), (Some(20.0), Some(1.5)));
    let want = s.sensor_log_info().unwrap().settings;

    // Opened in another session: the log is loaded before its first file, which takes its climate.
    let mut t = Session::default();
    let msg = t.run("project.open", &json!({ "path": project })).unwrap();
    assert!(msg.contains("sensor log logger.csv"), "{msg}");
    assert_eq!(t.sensor_log_info().unwrap().settings, want);
    assert!(t.climate_from().is_some());
    assert!(!t.unsaved());

    // Removed while the project is open: the project no longer names it.
    let msg = t.run("climate.removeLog", &Value::Null).unwrap();
    assert!(msg.contains("taken out of the project"), "{msg}");
    let saved: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    assert!(saved.get("sensors").is_none());
    // Loaded again: named again.
    let msg = load(&mut t, &dir, json!({})).unwrap();
    assert!(msg.contains("saved in the project"), "{msg}");
    // A file from elsewhere opened: the project is left, and its log with it.
    let outside = shot(&temp_dir("sensors-project-elsewhere"), "c.jpg", 0);
    let msg = t.open(&outside, true).unwrap();
    assert!(msg.contains("put away with the project"), "{msg}");
    assert!(t.project().is_none() && t.sensor_log_info().is_none() && t.climate().is_none());

    // A project naming a log that is gone still opens, and says so.
    std::fs::remove_file(dir.join("logger.csv")).unwrap();
    let mut u = Session::default();
    // With another log in use: not left in the failed one's place.
    let elsewhere = temp_dir("sensors-project-other");
    load(&mut u, &elsewhere, json!({})).unwrap();
    let msg = u.run("project.open", &json!({ "path": project })).unwrap();
    assert!(msg.contains("sensor log not loaded"), "{msg}");
    assert!(u.sensor_log_info().is_none(), "no other log in its place");
    // Saved while its log is missing: the project still names it, for when it's back.
    u.run("analysis.save", &Value::Null).unwrap();
    let kept: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    assert_eq!(kept["sensors"]["path"], "logger.csv");
    // The first file's analysis was saved into the project with its climate; the second has none to take.
    assert_eq!(u.climate_from(), Some("the sensor log logger.csv"));
    u.open(&b, true).unwrap();
    assert!(u.project().is_some() && u.climate().is_none());

    // A project naming no log puts the one in use away: its files take no climate from a log it doesn't name.
    let other = dir.join("other.planck-project.json");
    let mut v = Session::default();
    v.open(&b, true).unwrap();
    v.run("project.new", &json!({ "path": other, "files": [b] })).unwrap();
    std::fs::write(dir.join("logger.csv"), log_text()).unwrap();
    load(&mut v, &dir, json!({})).unwrap();
    v.run("climate.removeLog", &Value::Null).unwrap();
    load(&mut v, &dir, json!({})).unwrap();
    let msg = v.run("project.close", &Value::Null).unwrap();
    assert!(msg.contains("put away with the project") && v.sensor_log_info().is_none(), "{msg}");
    let mut w = Session::default();
    load(&mut w, &dir, json!({})).unwrap();
    // `other` names the log (loaded while it was open); `survey`'s entry is replaced below by one naming none.
    let mut none: Value = serde_json::from_slice(&std::fs::read(&other).unwrap()).unwrap();
    none.as_object_mut().unwrap().remove("sensors");
    std::fs::write(&other, none.to_string()).unwrap();
    let msg = w.run("project.open", &json!({ "path": other })).unwrap();
    assert!(msg.contains("put away") && w.sensor_log_info().is_none(), "{msg}");
    // Refused: a project whose sensor log holds a key planck doesn't know, or no path.
    for bad in [json!({ "path": "x.csv", "time": 1, "air": 2, "humidity": 3, "colour": 1 }), json!({ "time": 1, "air": 2, "humidity": 3 })] {
        let mut v = saved.clone();
        v["sensors"] = bad.clone();
        std::fs::write(&project, v.to_string()).unwrap();
        assert!(Session::default().run("project.open", &json!({ "path": project })).is_err(), "{bad}");
    }
}

#[test]
fn a_humidity_below_a_hundredth_is_kept_not_rounded_away() {
    let dir = temp_dir("sensors-dry");
    let a = shot(&dir, "a.jpg", 0);
    let dry: String = log_text()
        .lines()
        .enumerate()
        .map(|(i, l)| {
            let f: Vec<&str> = l.split(';').collect();
            if i == 0 { format!("{l}\n") } else { format!("{};{};0,004;{}\n", f[0], f[1], f[3]) }
        })
        .collect();
    let path = dir.join("dry.csv");
    std::fs::write(&path, dry).unwrap();
    let mut s = Session::default();
    let mut p = columns();
    p["path"] = json!(path);
    s.run("climate.loadLog", &p).unwrap();
    s.open(&a, true).unwrap();
    let h = s.climate().unwrap().humidity_pct;
    assert!(h > 0.0 && h < 0.01, "{h}");
}

#[test]
fn a_log_the_project_couldnt_name_is_tried_again_when_loaded_again() {
    let dir = temp_dir("sensors-unwritten");
    let a = shot(&dir, "a.jpg", 0);
    let project = dir.join("p.planck-project.json");
    let mut s = Session::default();
    s.open(&a, true).unwrap();
    s.run("project.new", &json!({ "path": project, "files": [a] })).unwrap();
    let before = std::fs::read(&project).unwrap();
    // Changed by another writer: this session's write is refused.
    std::fs::write(&project, b"{}").unwrap();
    assert!(load(&mut s, &dir, json!({})).unwrap().contains("not saved in the project"));
    // Loaded again, still refused: said again, not passed over as nothing to do.
    assert!(load(&mut s, &dir, json!({})).unwrap().contains("not saved in the project"));
    // The file as this session read it: the same load writes it.
    std::fs::write(&project, &before).unwrap();
    assert!(load(&mut s, &dir, json!({})).unwrap().contains("saved in the project"));
    let saved: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    assert_eq!(saved["sensors"]["path"], "logger.csv");
    // Written: a load of the same log again has nothing to write.
    assert!(!load(&mut s, &dir, json!({})).unwrap().contains("project"));
}

#[test]
fn a_project_log_that_didnt_load_can_be_taken_out_of_the_project() {
    let dir = temp_dir("sensors-unloaded");
    let a = shot(&dir, "a.jpg", 0);
    let project = dir.join("p.planck-project.json");
    let mut s = Session::default();
    load(&mut s, &dir, json!({})).unwrap();
    s.open(&a, true).unwrap();
    s.run("project.new", &json!({ "path": project, "files": [a] })).unwrap();
    std::fs::remove_file(dir.join("logger.csv")).unwrap();
    let mut t = Session::default();
    t.run("project.open", &json!({ "path": project })).unwrap();
    assert!(t.sensor_log_info().is_none() && t.project_log_name().is_some());
    let msg = t.run("climate.removeLog", &Value::Null).unwrap();
    assert!(msg.contains("no longer names") && msg.contains("taken out of the project"), "{msg}");
    let saved: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    assert!(saved.get("sensors").is_none());
    // Nothing left to remove.
    assert!(t.run("climate.removeLog", &Value::Null).is_err());
}

#[test]
fn a_file_larger_than_a_log_is_refused_before_it_is_read() {
    let dir = temp_dir("sensors-large");
    let path = dir.join("huge.csv");
    // Sparse: only its size is looked at.
    std::fs::File::create(&path).unwrap().set_len(planck_thermogram::sensors::MAX_LEN as u64 + 1).unwrap();
    let mut s = Session::default();
    let mut p = columns();
    p["path"] = json!(path);
    let e = s.run("climate.loadLog", &p).unwrap_err();
    // The reader's refusal (in bytes), not the parser's after reading it all (in MiB).
    assert!(e.contains(&format!("larger than {} bytes", planck_thermogram::sensors::MAX_LEN)), "{e}");
}

#[cfg(unix)]
#[test]
fn a_project_log_reached_through_a_link_is_put_away_after_the_link_moves() {
    let dir = temp_dir("sensors-project-link");
    let _cleanup = Cleanup(dir.clone());
    // `link/..` is `a`, then `b`: the log's path names another folder once the link moves.
    for d in ["a/sub", "a/logs", "b/sub", "b/logs"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    for d in ["a/logs", "b/logs"] {
        std::fs::write(dir.join(d).join("logger.csv"), log_text()).unwrap();
    }
    std::os::unix::fs::symlink(dir.join("a/sub"), dir.join("link")).unwrap();
    let shot_path = shot(&dir, "a.jpg", 0);
    let mut s = Session::default();
    s.open(&shot_path, true).unwrap();
    s.run("project.new", &json!({ "path": dir.join("survey.planck-project.json"), "files": [shot_path] })).unwrap();
    let mut p = columns();
    p["path"] = json!(dir.join("link/../logs/logger.csv"));
    let msg = s.run("climate.loadLog", &p).unwrap();
    assert!(msg.contains("saved in the project"), "{msg}");
    std::fs::remove_file(dir.join("link")).unwrap();
    std::os::unix::fs::symlink(dir.join("b/sub"), dir.join("link")).unwrap();
    let msg = s.run("project.close", &Value::Null).unwrap();
    assert!(msg.contains("put away with the project") && s.sensor_log_info().is_none(), "{msg}");
}

#[test]
fn a_log_whose_first_line_isnt_the_one_given_is_refused() {
    let dir = temp_dir("sensors-header");
    let _cleanup = Cleanup(dir.clone());
    let path = dir.join("logger.csv");
    let text = log_text();
    let header = text.lines().next().unwrap().to_owned();
    let by_number = |header: &str| json!({ "path": path, "time": 1, "air": 2, "humidity": 3, "header": header });
    let mut s = Session::default();
    // Blank lines and a byte order mark before it are passed over, as the log is read; a line added that isn't
    // UTF-8 (the file now reads as Latin-1) leaves it as it was.
    let mut bytes = format!("\u{feff}\r\n \n{text}").into_bytes();
    let last = text.lines().last().unwrap().to_owned();
    bytes.extend_from_slice(format!("{last};").as_bytes());
    bytes.extend_from_slice(b"\xff\n");
    std::fs::write(&path, &bytes).unwrap();
    s.run("climate.loadLog", &by_number(&header)).unwrap();
    // Its columns moved since: refused, and the log loaded before stays.
    let moved = text.lines().map(|l| {
        let f: Vec<&str> = l.split(';').collect();
        format!("{};{};{};{}\n", f[0], f[2], f[1], f[3])
    });
    std::fs::write(&path, moved.collect::<String>()).unwrap();
    let e = s.run("climate.loadLog", &by_number(&header)).unwrap_err();
    assert!(e.contains("choose them again"), "{e}");
    assert!(s.sensor_log_info().is_some());
    assert!(s.run("climate.loadLog", &json!({ "path": path, "time": 1, "air": 2, "humidity": 3, "header": 5 })).is_err());
}
