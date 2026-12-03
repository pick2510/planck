//! CLI conventions: exit 0 on success, 1 on failure, 2 on usage errors; `--json` prints only JSON.

use std::path::PathBuf;
use std::process::{Command, Output};

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_planck-cli")).args(args).output().unwrap()
}

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("planck-cli-it-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A 16-bit centikelvin PNG: 20 °C on the left half, 30 °C on the right. Each call writes its own file, as
/// tests run in parallel.
fn thermal_png() -> String {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir().join(format!("input-{n}.png"));
    let ck = |c: f32| ((c + 273.15) * 100.0).round() as u16;
    let img = image::ImageBuffer::<image::Luma<u16>, _>::from_fn(8, 4, |x, _| image::Luma([if x < 4 { ck(20.0) } else { ck(30.0) }]));
    img.save(&path).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn at_reads_the_temperature_of_a_pixel_in_any_unit() {
    let input = thermal_png();
    let left = cli(&["at", &input, "1", "1"]);
    assert!(left.status.success());
    let right = cli(&["at", &input, "6", "1", "--unit", "k", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&right.stdout).unwrap();
    let l: f64 = String::from_utf8_lossy(&left.stdout).split_whitespace().next().unwrap().parse().unwrap();
    assert!(v["celsius"].as_f64().unwrap() > l, "right half is warmer");
    assert!((v["value"].as_f64().unwrap() - v["celsius"].as_f64().unwrap() - 273.15).abs() < 0.01);
}

#[test]
fn inspect_json_is_only_json() {
    let out = cli(&["inspect", &thermal_png(), "--json"]);
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["width"], 8);
    assert!(v["stats_celsius"]["max"].as_f64() > v["stats_celsius"]["min"].as_f64());
}

#[test]
fn render_and_export_write_the_requested_formats() {
    let input = thermal_png();
    for (cmd, name) in [("render", "r.jpg"), ("render", "r.png"), ("export", "e.tiff"), ("export", "e.png")] {
        let out = dir().join(name);
        let o = cli(&[cmd, &input, "-o", out.to_str().unwrap()]);
        assert!(o.status.success(), "{cmd} {name}: {}", String::from_utf8_lossy(&o.stderr));
        assert!(std::fs::metadata(&out).unwrap().len() > 0);
    }
}

#[test]
fn failures_exit_1_with_an_error_line() {
    let input = thermal_png();
    for args in [
        vec!["inspect", "/nonexistent/file.jpg"],
        vec!["at", input.as_str(), "100", "0"],
        vec!["render", input.as_str(), "-o", "/tmp/x.png", "--mode", "overlay"],
        vec!["inspect", input.as_str(), "--emissivity", "0.5"],
    ] {
        let o = cli(&args);
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&o.stderr).starts_with("error: "), "{args:?}");
    }
}

#[test]
fn invalid_values_are_usage_errors_checked_before_reading() {
    // The file does not exist: a usage error must be reported before it is opened.
    for args in [
        vec!["export", "/nonexistent.jpg", "-o", "x.bmp"],
        vec!["render", "/nonexistent.jpg", "-o", "x.gif"],
        vec!["render", "/nonexistent.jpg", "-o", "x.png", "--edges", "150"],
        vec!["render", "/nonexistent.jpg", "-o", "x.png", "--min", "30", "--max", "20"],
        vec!["inspect", "/nonexistent.jpg", "--emissivity", "2"],
        vec!["inspect", "/nonexistent.jpg", "--humidity", "-5"],
        vec!["inspect", "/nonexistent.jpg", "--distance", "NaN"],
        vec!["inspect", "/nonexistent.jpg", "--emissivity", "1e-300"],
        vec!["render", "/nonexistent.jpg", "-o", "x.png", "--min", "NaN"],
        vec!["render", "/nonexistent.jpg", "-o", "x.png", "--max", "inf"],
    ] {
        assert_eq!(cli(&args).status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn never_writes_over_the_input() {
    let input = thermal_png();
    let before = std::fs::read(&input).unwrap();
    let o = cli(&["export", &input, "-o", &input]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(std::fs::read(&input).unwrap(), before);
}

#[test]
fn usage_errors_exit_2() {
    assert_eq!(cli(&["render", "x.jpg"]).status.code(), Some(2));
    assert_eq!(cli(&["render", "x.jpg", "-o", "y.png", "--palette", "nope"]).status.code(), Some(2));
    assert_eq!(cli(&["frobnicate"]).status.code(), Some(2));
}
