//! CLI conventions: exit 0 on success, 1 on failure, 2 on usage errors; `--json` prints only JSON.

use std::path::{Path, PathBuf};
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

/// A 4×1 InfraTec IRB file: a calibration table and raw values at its first and last points.
fn thermal_irb() -> String {
    let path = dir().join("input.irb");
    let mut v = vec![0u8; 96];
    v[..5].copy_from_slice(b"\xffIRB\0");
    v[0x19..0x1d].copy_from_slice(&64u32.to_le_bytes());
    v[0x1d..0x21].copy_from_slice(&1u32.to_le_bytes());
    v[64..68].copy_from_slice(&1i32.to_le_bytes());
    v[76..80].copy_from_slice(&96u32.to_le_bytes());
    let mut h = vec![0u8; 744];
    for (at, x) in [(0, 2u16), (4, 4), (6, 1)] {
        h[at..at + 2].copy_from_slice(&x.to_le_bytes());
    }
    for (at, x) in [(24, 1.0f32), (28, 5.0), (32, 293.15), (48, 12.0), (68, 20000.0), (72, 260.0), (76, 30000.0), (80, 310.0)] {
        h[at..at + 4].copy_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(&h);
    for r in [20000u16, 30000, 30000, 30000] {
        v.extend_from_slice(&r.to_le_bytes());
    }
    std::fs::write(&path, v).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn irb_files_take_emissivity_but_refuse_atmosphere_parameters() {
    let input = thermal_irb();
    let o = cli(&["at", input.as_str(), "0", "0", "--unit", "k"]);
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "260.0 K");
    assert_eq!(cli(&["at", input.as_str(), "1", "0", "--emissivity", "0.9"]).status.code(), Some(0));
    // JSON names the calibration and lists the table's points.
    let o = cli(&["inspect", input.as_str(), "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let cal = &v["metadata"]["radiometry"]["calibration"];
    assert_eq!(cal["kind"], "table", "{v}");
    assert_eq!(cal["points"].as_array().map(Vec::len), Some(2));
    // Temperatures at or below absolute zero are usage errors.
    assert_eq!(cli(&["at", input.as_str(), "1", "0", "--reflected", "-300"]).status.code(), Some(2));
    assert_eq!(cli(&["at", input.as_str(), "1", "0", "--reflected", "-273.15"]).status.code(), Some(2));
    for flag in ["--distance", "--air", "--humidity"] {
        let o = cli(&["at", input.as_str(), "1", "0", flag, "10"]);
        assert_eq!(o.status.code(), Some(1), "{flag}");
        assert!(String::from_utf8_lossy(&o.stderr).contains("atmosphere"), "{flag}");
    }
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
fn inspect_gives_sizes_with_a_field_of_view_and_distance_by_hand() {
    // 8 × 4 pixels, no field of view or distance stored: no size, unless given.
    let png = thermal_png();
    let args = ["inspect", &png, "--box", "Left=0,0,4,4", "--line", "L=0,1;6,1"];
    let out = cli(&args);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let plain = String::from_utf8(out.stdout).unwrap();
    assert!(!plain.contains("scale:") && !plain.contains("  size"), "{plain}");
    let mut given = args.to_vec();
    given.extend(["--size", "fov=90,distance=2"]);
    // 90° at 2 m over 8 pixels: 50 cm a pixel; the box 4 × 4 px, 2 m × 2 m; the line 6 px, 3 m.
    let text = String::from_utf8(cli(&given).stdout).unwrap();
    assert!(text.contains("scale: one pixel 50.0 cm across at 2 m (hand), field of view 90° (hand)"), "{text}");
    assert!(text.contains("  size 2.00 m × 2.00 m (4.00 m²)"), "{text}");
    assert!(text.contains("  size 3.00 m"), "{text}");
    given.push("--json");
    let v: serde_json::Value = serde_json::from_slice(&cli(&given).stdout).unwrap();
    assert_eq!(v["size"]["pixel"], 0.5, "{v}");
    assert_eq!(v["size"]["byHand"], serde_json::json!({ "fov": 90.0, "distance": 2.0 }));
    let ms = v["measurements"].as_array().unwrap();
    let by = |name: &str| ms.iter().find(|m| m["label"] == name).unwrap()["size"].clone();
    assert_eq!(by("Left")["area"], 4.0);
    assert_eq!(by("L")["length"], 3.0);
    // Only a field of view: no size, and why, with what was given by hand.
    let mut half = args.to_vec();
    half.extend(["--size", "fov=90", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&cli(&half).stdout).unwrap();
    assert_eq!(v["size"]["reason"], "the file stores no object distance: give it by hand", "{v}");
    assert_eq!(v["size"]["byHand"], serde_json::json!({ "fov": 90.0 }));
    assert!(v["measurements"][0].get("size").is_none());
    // Badly given: a usage error.
    for bad in ["fov=0", "fov=180", "fov=x", "zoom=2", "fov=20,fov=30", "distance=-1", "90"] {
        let mut a = args.to_vec();
        a.extend(["--size", bad]);
        assert_eq!(cli(&a).status.code(), Some(2), "{bad}");
    }
}

#[test]
fn inspect_checks_alarms() {
    // 20 °C on the left half, 30 °C on the right, 8×4 pixels; spots are added before boxes.
    let args = ["inspect", &thermal_png(), "--box", "Left=0,0,4,4", "--spot", "Hot=7,0"];
    let mut json_args = args.to_vec();
    json_args.extend(["--json", "--alarm", "Warm=above:25", "--alarm", "below:21:mean@Left"]);
    let v: serde_json::Value = serde_json::from_slice(&cli(&json_args).stdout).unwrap();
    let t = &v["thresholds"];
    assert_eq!(t[0], serde_json::json!({ "name": "Warm", "above": 25.0, "of": "max", "verdicts": ["crossed", "clear"] }), "{v}");
    assert_eq!(t[1], serde_json::json!({ "name": "T1", "below": 21.0, "of": "mean", "only": [1], "verdicts": [null, "crossed"] }), "{v}");
    // Not asked: none.
    let none: serde_json::Value = serde_json::from_slice(&cli(&["inspect", &thermal_png(), "--json"]).stdout).unwrap();
    assert!(none.get("thresholds").is_none());
    // As text.
    let mut text_args = args.to_vec();
    text_args.extend(["--alarm", "Warm=above:25"]);
    let text = String::from_utf8(cli(&text_args).stdout).unwrap();
    assert!(text.contains("alarm Warm (max above 25 °C): Hot crossed, Left clear"), "{text}");
    // Badly given: a usage error (exit 2), before the file is read.
    for bad in ["over:25", "above", "above:x", "above:25:p95", "above:25:max:1", "above:1e7", "=above:1", "\t=above:1", "above:1@", "above:1@Hot,"] {
        let mut a = args.to_vec();
        a.extend(["--alarm", bad]);
        let out = cli(&a);
        assert_eq!(out.status.code(), Some(2), "{bad}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stderr).contains("invalid value"), "{bad}: {}", String::from_utf8_lossy(&out.stderr));
    }
    // Naming a measurement there isn't: refused once the file is open (exit 1), saying which.
    let mut a = args.to_vec();
    a.extend(["--alarm", "Warm=above:25@Nobody"]);
    let out = cli(&a);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("can't check the alarm \"Warm=above:25@Nobody\""),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // A measurement whose name holds "=", the alarm named or not.
    for given in ["above:25@x=y", "Warm=above:25@x=y"] {
        let named = ["inspect", &thermal_png(), "--spot", "x=y=7,0", "--json", "--alarm", given];
        let v: serde_json::Value = serde_json::from_slice(&cli(&named).stdout).unwrap();
        assert_eq!(v["thresholds"][0]["verdicts"], serde_json::json!(["crossed"]), "{given}: {v}");
    }
}

#[test]
fn inspect_gives_formulas_in_the_unit_asked() {
    // 20 °C on the left half, 30 °C on the right, 8×4 pixels.
    let args = ["inspect", &thermal_png(), "--box", "Left=0,0,4,4", "--spot", "Hot=7,0"];
    let mut json_args = args.to_vec();
    json_args.extend(["--json", "--formula", "Gap=Hot - Left.min", "--formula", "Gap / Hot", "--formula", "avg(1, 2, pow(2, 3))"]);
    let v: serde_json::Value = serde_json::from_slice(&cli(&json_args).stdout).unwrap();
    assert_eq!(v["formula_unit"], "celsius");
    let f = v["formulas"].as_array().unwrap();
    assert_eq!((&f[0]["name"], &f[0]["formula"], f[0]["value"].as_f64()), (&"Gap".into(), &"Hot - Left.min".into(), Some(10.0)));
    assert_eq!((&f[1]["name"], f[1]["value"].as_f64()), (&"F1".into(), Some(10.0 / 30.0)));
    assert_eq!(f[2]["value"].as_f64(), Some(11.0 / 3.0));
    // In °F: a difference of temperatures × 1.8, a temperature as one.
    json_args.extend(["--unit", "f"]);
    let v: serde_json::Value = serde_json::from_slice(&cli(&json_args).stdout).unwrap();
    assert_eq!(v["formula_unit"], "fahrenheit");
    let gap = v["formulas"][0]["value"].as_f64().unwrap();
    assert!((gap - 18.0).abs() < 1e-4, "{gap}");
    assert!((v["formulas"][1]["value"].as_f64().unwrap() - 18.0 / 86.0).abs() < 1e-6);
    // Not asked: none, nor their unit.
    let none: serde_json::Value = serde_json::from_slice(&cli(&["inspect", &thermal_png(), "--json", "--unit", "k"]).stdout).unwrap();
    assert!(none.get("formulas").is_none() && none.get("formula_unit").is_none());
    // As text.
    let mut text_args = args.to_vec();
    text_args.extend(["--formula", "Gap=Hot - Left.min", "--formula", "1 / 0"]);
    let text = String::from_utf8(cli(&text_args).stdout).unwrap();
    assert!(text.contains("formula Gap = Hot - Left.min: 10\n"), "{text}");
    assert!(text.contains("formula F1 = 1 / 0: no value"), "{text}");
    assert!(text.contains("formulas: temperatures in °C\n"), "{text}");
    // A quoted name may hold "=": the formula's name is before the first "=" outside quotes.
    let eq = ["inspect", &thermal_png(), "--spot", "x=y=7,0", "--json", "--formula", "\"x=y\" * 2", "--formula", "N=\"x=y\""];
    let v: serde_json::Value = serde_json::from_slice(&cli(&eq).stdout).unwrap();
    assert_eq!((&v["formulas"][0]["name"], v["formulas"][0]["value"].as_f64()), (&"F1".into(), Some(60.0)));
    assert_eq!((&v["formulas"][1]["name"], &v["formulas"][1]["formula"]), (&"N".into(), &"\"x=y\"".into()));
    // A name there isn't: refused, saying where.
    let mut unknown = args.to_vec();
    unknown.extend(["--formula", "Hot - Nobody"]);
    let out = cli(&unknown);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("at character 7: no measurement, formula above or parameter named \"Nobody\""));
}

#[test]
fn inspect_gives_differences_between_measurements() {
    // 20 °C on the left half, 30 °C on the right, 8×4 pixels.
    let args = ["inspect", &thermal_png(), "--box", "Left=0,0,4,4", "--box", "All=0,0,8,4", "--spot", "Hot=7,0"];
    let mut json_args = args.to_vec();
    json_args.extend(["--json", "--difference", "Hot - Left", "--difference", "All max - All min", "--difference", "all MEAN - Hot"]);
    let out = cli(&json_args);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let reading = |name: &str| v["measurements"].as_array().unwrap().iter().find(|m| m["label"] == name).unwrap()["celsius"].clone();
    let k = |a: &serde_json::Value, b: &serde_json::Value| (a.as_f64().unwrap() as f32 - b.as_f64().unwrap() as f32) as f64;
    let d = v["differences"].as_array().unwrap();
    // A spot's one temperature less the left half's maximum; a region's spread; its mean less the spot.
    assert_eq!((&d[0]["a"], &d[0]["of_a"], &d[0]["b"], &d[0]["of_b"]), (&"Hot".into(), &"max".into(), &"Left".into(), &"max".into()));
    assert_eq!(d[0]["kelvin"].as_f64(), Some(k(&reading("Hot")["max"], &reading("Left")["max"])));
    assert_eq!(d[1]["kelvin"].as_f64(), Some(k(&reading("All")["max"], &reading("All")["min"])));
    assert_eq!((&d[2]["of_a"], d[2]["kelvin"].as_f64()), (&"mean".into(), Some(k(&reading("All")["mean"], &reading("Hot")["max"]))));
    // Not asked: none.
    assert!(serde_json::from_slice::<serde_json::Value>(&cli(&["inspect", &thermal_png(), "--json"]).stdout).unwrap().get("differences").is_none());
    // As text.
    let mut text_args = args.to_vec();
    text_args.extend(["--difference", "Hot - Left"]);
    let text = String::from_utf8(cli(&text_args).stdout).unwrap();
    assert!(text.contains(&format!("difference Hot − Left max: {:+.2} K", d[0]["kelvin"].as_f64().unwrap())), "{text}");
    // A measurement there isn't, or a side without its "-": refused.
    let mut unknown = args.to_vec();
    unknown.extend(["--difference", "Hot - Nobody"]);
    let out = cli(&unknown);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("no measurement"));
    let mut malformed = args.to_vec();
    malformed.extend(["--difference", "Hot-Left"]);
    assert_eq!(cli(&malformed).status.code(), Some(2));
    // A name holding " - " is found; one that can be read two ways ("Left min" a name, or Left's minimum) refused.
    let named = ["inspect", &thermal_png(), "--box", "Left=0,0,4,4", "--spot", "Pipe - in=7,0", "--json", "--difference", "Pipe - in - Left"];
    let v: serde_json::Value = serde_json::from_slice(&cli(&named).stdout).unwrap();
    assert_eq!((&v["differences"][0]["a"], &v["differences"][0]["b"]), (&"Pipe - in".into(), &"Left".into()));
    // A statistic left out is the maximum on both sides: a measurement less itself is 0 K. A name ending in " -".
    let same = [
        "inspect",
        &thermal_png(),
        "--box",
        "All=0,0,8,4",
        "--spot",
        "Left -=0,0",
        "--json",
        "--difference",
        "All - All",
        "--difference",
        "Left - - All",
    ];
    let v: serde_json::Value = serde_json::from_slice(&cli(&same).stdout).unwrap();
    assert_eq!(v["differences"][0]["kelvin"], 0.0);
    assert_eq!((&v["differences"][1]["a"], &v["differences"][1]["b"]), (&"Left -".into(), &"All".into()));
    let two_ways = ["inspect", &thermal_png(), "--box", "Left=0,0,4,4", "--spot", "Left min=7,0", "--difference", "Left min - Left"];
    let out = cli(&two_ways);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("more than one way"));
}

#[test]
fn inspect_gives_histograms_when_asked() {
    // 20 °C on the left half, 30 °C on the right, 8×4 pixels: two bins of 16.
    let out = cli(&["inspect", &thermal_png(), "--json", "--histogram=2", "--box", "Left=0,0,4,4", "--box", "All=0,0,8,4"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    // The image's: from its lowest to its highest temperature, every pixel counted, half in each bin.
    let (image, stats) = (&v["histogram_celsius"], &v["stats_celsius"]);
    assert_eq!((&image["lo"], &image["hi"]), (&stats["min"], &stats["max"]));
    let pixels = v["width"].as_u64().unwrap() * v["height"].as_u64().unwrap();
    assert_eq!(image["counts"], serde_json::json!([pixels / 2, pixels / 2]));
    let m = v["measurements"].as_array().unwrap();
    // The left half's one temperature: one bin of all its pixels.
    let left = &m[0];
    assert_eq!((&left["histogram"]["lo"], &left["histogram"]["hi"]), (&left["celsius"]["min"], &left["celsius"]["max"]));
    assert_eq!(left["histogram"]["counts"], serde_json::json!([left["celsius"]["pixels"]]), "one temperature, one bin");
    // A box over the whole image: the image's.
    assert_eq!(m[1]["histogram"], *image);
    // Not asked: none.
    let plain: serde_json::Value = serde_json::from_slice(&cli(&["inspect", &thermal_png(), "--json"]).stdout).unwrap();
    assert!(plain.get("histogram_celsius").is_none());
    // As text, 32 bins unless given.
    let text = String::from_utf8(cli(&["inspect", &thermal_png(), "--histogram", "--box", "0,0,8,4"]).stdout).unwrap();
    let line = format!("histogram 20.0 °C – 30.0 °C in 32 bins: 16{} 16", " 0".repeat(30));
    assert!(text.lines().any(|l| l == format!("temperature {line}")), "{text}");
    assert!(text.lines().any(|l| l == format!("  {line}")), "{text}");
    // No bins, or too many: a usage error.
    for bad in ["--histogram=0", "--histogram=1001", "--histogram=x"] {
        assert_eq!(cli(&["inspect", &thermal_png(), bad]).status.code(), Some(2), "{bad}");
    }
}

#[test]
fn inspect_measures_added_ellipses_and_polygons() {
    // 20 °C on the left half (x < 4), 30 °C on the right, 8×4 pixels.
    let out = cli(&["inspect", &thermal_png(), "--json", "--ellipse", "0,0,4,4", "--polygon", "Wedge=2,0;8,0;8,4", "--ellipse", "Right=4,0,4,4"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let m = v["measurements"].as_array().unwrap();
    let labels: Vec<&str> = m.iter().map(|m| m["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["El1", "Right", "Wedge"], "ellipses, then polygons");
    let c = |i: usize, k: &str| m[i]["celsius"][k].as_f64().unwrap();
    assert!((c(0, "max") - 20.0).abs() < 0.01 && (c(1, "min") - 30.0).abs() < 0.01, "each ellipse in its half");
    assert!(c(2, "min") < 21.0 && c(2, "max") > 29.0, "the wedge spans both halves");
    let text = String::from_utf8(cli(&["inspect", &thermal_png(), "--polygon", "0,0;8,0;0,4"]).stdout).unwrap();
    assert!(text.lines().any(|l| l.starts_with("measurement Pg1: min ")), "{text}");
    // Off the image, or holding no pixel's centre: a failure.
    for bad in [["--ellipse", "6,0,4,4"], ["--polygon", "0,0;9,0;0,4"], ["--ellipse", "1.6,1.6,0.6,0.6"], ["--polygon", "1.6,1.6;2.4,1.6;2,2.4"]] {
        let o = cli(&["inspect", &thermal_png(), bad[0], bad[1]]);
        assert_eq!(o.status.code(), Some(1), "{bad:?}: {}", String::from_utf8_lossy(&o.stderr));
    }
    // Malformed: a usage error.
    for bad in [["--ellipse", "1,1"], ["--ellipse", "1,1,0,2"], ["--polygon", "1,1;2,2"], ["--polygon", "1,1;2,2;x,3"]] {
        assert_eq!(cli(&["inspect", &thermal_png(), bad[0], bad[1]]).status.code(), Some(2), "{bad:?}");
    }
}

#[test]
fn inspect_measures_added_spots_and_boxes() {
    // 20 °C on the left half, 30 °C on the right: a box across the middle spans both.
    let out = cli(&["inspect", &thermal_png(), "--json", "--spot", "1,1", "--box", "2,0,4,2", "--box", "6,2,2,2"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let m = v["measurements"].as_array().unwrap();
    let labels: Vec<&str> = m.iter().map(|m| m["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["Sp1", "Bx1", "Bx2"]);
    let c = |i: usize, k: &str| m[i]["celsius"][k].as_f64().unwrap();
    assert!(c(1, "min") < c(1, "mean") && c(1, "mean") < c(1, "max"), "the middle box spans both halves");
    assert!((c(1, "mean") - (c(1, "min") + c(1, "max")) / 2.0).abs() < 0.01, "half its pixels on each side");
    assert_eq!(c(2, "min"), c(2, "max"), "the right box lies in one half");
    assert!(c(2, "mean") > c(0, "mean"));
    let text = String::from_utf8(cli(&["inspect", &thermal_png(), "--box", "2,0,4,2"]).stdout).unwrap();
    assert!(text.lines().any(|l| l.starts_with("measurement Bx1: min ")), "{text}");
    // Shapes not on the image fail instead of reporting nothing (the image is 8×4).
    for bad in [
        ["--spot", "8,1"],
        ["--spot", "-1,0"],
        ["--box", "6,0,3,2"],
        ["--box", "0,3,1,2"],
        ["--box", "8,0,0.0000001,1"],
        ["--box", "0,4,1,0.0000001"],
        // Inside one pixel: covers none.
        ["--box", "3.5,0,0.2,1"],
        ["--box", "7.9999995,0,0.0000001,1"],
        ["--box", "0,1.2,1,0.5"],
    ] {
        let o = cli(&["inspect", &thermal_png(), bad[0], bad[1]]);
        assert_eq!(o.status.code(), Some(1), "{bad:?}");
        assert!(String::from_utf8_lossy(&o.stderr).starts_with("error: "), "{bad:?}");
        assert!(o.stdout.is_empty());
    }
    assert!(cli(&["inspect", &thermal_png(), "--box", "0,0,8,4", "--spot", "7.9,3.9"]).status.success(), "the whole image is fine");
    // Malformed shapes are usage errors.
    let long = format!("{}=1,1", "x".repeat(65));
    for bad in [
        ["--box", "1,2"],
        ["--spot", "1,2,3,4"],
        ["--box", "1,2,0,3"],
        ["--box", "Hot=1,2"],
        ["--rename", "Sp1"],
        // Names wrong on their own: no file needed to tell.
        ["--spot", "=1,1"],
        ["--spot", " =1,1"],
        ["--spot", &long],
        ["--spot", "x\u{202E}y=1,1"],
        ["--rename", "Sp1="],
        ["--rename", "=New"],
    ] {
        assert_eq!(cli(&["inspect", "/nonexistent.jpg", bad[0], bad[1]]).status.code(), Some(2), "{bad:?}");
    }
}

#[test]
fn inspect_names_and_renames_measurements() {
    let labels = |args: &[&str]| -> Vec<String> {
        let out = cli(&[&["inspect", &thermal_png(), "--json"], args].concat());
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        v["measurements"].as_array().unwrap().iter().map(|m| m["label"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(
        labels(&["--spot", "Left=1,1", "--box", "a=b=0,0,2,2", "--spot", "2,2"]),
        ["Left", "Sp1", "a=b"],
        "spots, then boxes; names may hold '='"
    );
    // Renames see the names before them, ignoring case.
    assert_eq!(labels(&["--spot", "1,1", "--spot", "2,2", "--rename", "sp1=Pipe", "--rename", "SP2=Sp1"]), ["Pipe", "Sp1"]);
    // Names given get theirs before unnamed ones are numbered, whatever the order on the line.
    assert_eq!(labels(&["--box", "Sp1=1,1,2,2", "--spot", "3,3"]), ["Sp2", "Sp1"]);
    // Names may start with a hyphen.
    assert_eq!(labels(&["--spot", "-hot=1,1", "--rename", "-HOT=cold"]), ["cold"]);
    // Names show exactly as given, a bare number too; OLD is the shown name.
    assert_eq!(labels(&["--spot", "2=1,1", "--spot", "3,3", "--rename", "Sp1=1"]), ["2", "1"]);
    // A name in use (by the file's or another given one) or an unknown one fails after reading, like other
    // measurements that can't be made.
    for bad in [&["--spot", "A=1,1", "--spot", "a=2,2"][..], &["--spot", "1,1", "--spot", "2,2", "--rename", "Sp2=sp1"], &["--rename", "Sp9=New"]] {
        let o = cli(&[&["inspect", &thermal_png()], bad].concat());
        assert_eq!(o.status.code(), Some(1), "{bad:?}");
        assert!(String::from_utf8_lossy(&o.stderr).starts_with("error: "), "{bad:?}");
        assert!(o.stdout.is_empty());
    }
}

#[test]
fn inspect_adds_and_renames_next_to_the_files_measurements() {
    // A testo 883 file with its own spots and a box.
    let file = format!("{}/../../testfiles/IR000574.BMT", env!("CARGO_MANIFEST_DIR"));
    let labels = |args: &[&str]| -> Vec<String> {
        let out = cli(&[&["inspect", &file, "--json"], args].concat());
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        v["measurements"].as_array().unwrap().iter().map(|m| m["label"].as_str().unwrap().to_owned()).collect()
    };
    let own = labels(&[]);
    assert!(!own.is_empty());
    // Additions follow the file's own, in the order given; a rename changes only the one named.
    let renamed = own.first().unwrap().clone();
    let got = labels(&["--box", "X=0,0,4,4", "--spot", "1,1", "--rename", &format!("{renamed}=Door")]);
    assert_eq!(got.len(), own.len() + 2);
    assert_eq!(got.first().map(String::as_str), Some("Door"));
    assert_eq!(got.get(1..own.len()), own.get(1..));
    assert_eq!(got.get(own.len()..), Some(&["Sp1".to_owned(), "X".to_owned()][..]));
    // A file's name is taken, in any case.
    let o = cli(&["inspect", &file, "--spot", &format!("{}=1,1", renamed.to_uppercase())]);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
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
        vec!["render", "/nonexistent.jpg", "-o", "x.png", "--steps", "1"],
        vec!["render", "/nonexistent.jpg", "-o", "x.png", "--steps", "65"],
        vec!["render", "/nonexistent.jpg", "-o", "x.png", "--breaks", "30,20"],
        vec!["render", "/nonexistent.jpg", "-o", "x.png", "--breaks", "20,20"],
        vec!["render", "/nonexistent.jpg", "-o", "x.png", "--breaks", "20,x"],
        vec!["render", "/nonexistent.jpg", "-o", "x.png", "--steps", "4", "--breaks", "20"],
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

#[test]
fn run_applies_commands_in_order_and_says_what_they_did() {
    let file = thermal_png();
    let out = dir().join(format!("run-{}.tiff", std::process::id()));
    let o = cli(&[
        "run",
        &file,
        "--cmd",
        r#"measure.add={"items":[{"shape":"1,1"},{"shape":"0,0,4,2","name":"Door"}]}"#,
        "--cmd",
        r#"measure.rename={"name":"sp1","to":"Pipe"}"#,
        "--cmd",
        &format!(r#"export.temperatures={{"path":{}}}"#, serde_json::to_string(&out).unwrap()),
        "--json",
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let ids: Vec<&str> = v.as_array().unwrap().iter().map(|o| o["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["measure.add", "measure.rename", "export.temperatures"]);
    assert_eq!(v[1]["message"], "Renamed Sp1 to Pipe");
    assert!(out.exists());
    // A failing command stops the run with exit 1; an unknown one or bad JSON is a usage error.
    let o = cli(&["run", &file, "--cmd", r#"measure.rename={"name":"nope","to":"X"}"#]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).starts_with("error: measure.rename: "));
    for bad in ["no.such", "view.mode={", "view.mode=[1]"] {
        assert_eq!(cli(&["run", &file, "--cmd", bad]).status.code(), Some(2), "{bad}");
    }
}

#[test]
fn commands_lists_every_command_run_takes() {
    let o = cli(&["commands", "--json"]);
    assert!(o.status.success());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let ids: Vec<&str> = v.as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert!(ids.contains(&"view.mode") && ids.contains(&"export.render"));
    for id in ids {
        // Each listed id is accepted by `run` (it may then fail for want of parameters, never as unknown).
        let o = cli(&["run", &thermal_png(), "--cmd", id]);
        assert_ne!(o.status.code(), Some(2), "{id}: {}", String::from_utf8_lossy(&o.stderr));
    }
}

#[test]
fn run_waits_for_a_folder_search_and_reports_it() {
    let d = std::env::temp_dir().join(format!("planck-cli-browse-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let ck = |c: f32| ((c + 273.15) * 100.0).round() as u16;
    for (name, c) in [("a.png", 20.0), ("b.png", 30.0)] {
        image::ImageBuffer::<image::Luma<u16>, _>::from_fn(4, 2, |_, _| image::Luma([ck(c)])).save(d.join(name)).unwrap();
    }
    let a = d.join("a.png");
    let open_a = format!("file.open={}", serde_json::json!({"path": a}));
    let o = cli(&["run", a.to_str().unwrap(), "--cmd", &open_a, "--cmd", "file.next"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout).lines().collect::<Vec<_>>(), ["Opened a.png", "Opened b.png"]);
    // No further file: the run stops (later commands would act on the wrong file), after saying what it did.
    let o = cli(&["run", a.to_str().unwrap(), "--cmd", &open_a, "--cmd", "file.next", "--cmd", "file.next", "--cmd", "range.fit"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&o.stdout).lines().collect::<Vec<_>>(), ["Opened a.png", "Opened b.png"]);
    assert_eq!(String::from_utf8_lossy(&o.stderr).trim(), "error: file.next: Last thermogram in the folder");
    // A search can be stopped by the next command: nothing else opens.
    let o = cli(&["run", a.to_str().unwrap(), "--cmd", "file.next", "--cmd", "file.stopSearch", "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v[1]["message"], "Folder search stopped");
    assert!(!String::from_utf8_lossy(&o.stdout).contains("Opened"));
    // A failing first command prints nothing on stdout, with --json too.
    let o = cli(&["run", a.to_str().unwrap(), "--json", "--cmd", r#"range.set={"low":5,"high":5}"#]);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
}

#[test]
fn run_searches_on_past_the_limit_of_files_checked() {
    let d = std::env::temp_dir().join(format!("planck-cli-limit-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let ck = |c: f32| ((c + 273.15) * 100.0).round() as u16;
    for name in ["a.png", "z.png"] {
        image::ImageBuffer::<image::Luma<u16>, _>::from_fn(4, 2, |_, _| image::Luma([ck(20.0)])).save(d.join(name)).unwrap();
    }
    // More files with a thermogram's extension than one search checks.
    for i in 0..1005 {
        std::fs::write(d.join(format!("m{i:04}.jpg")), b"").unwrap();
    }
    let a = d.join("a.png");
    let o = cli(&["run", a.to_str().unwrap(), "--cmd", "file.next"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "Opened z.png");
}

#[test]
fn errors_name_the_file_as_given_and_buttons_work_from_scripts() {
    let o = cli(&["inspect", "no-such-dir/none.jpg"]);
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains(" no-such-dir/none.jpg") && !err.contains(&*std::env::current_dir().unwrap().to_string_lossy()), "{err}");
    // The viewer's + Spot and + Box: in the middle of the shown image, without drawing it first.
    let o = cli(&["run", &thermal_png(), "--cmd", "measure.addSpot", "--cmd", "measure.addBox"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout).lines().collect::<Vec<_>>(), ["Added Sp1", "Added Bx1"]);
}

#[test]
fn render_steps_the_palette_evenly_or_at_breaks() {
    // 8 × 4 pixels from 20 °C to 34 °C, 2 °C apart across.
    let path = dir().join("ramp.png");
    let ck = |c: f32| ((c + 273.15) * 100.0).round() as u16;
    image::ImageBuffer::<image::Luma<u16>, _>::from_fn(8, 4, |x, _| image::Luma([ck(20.0 + 2.0 * x as f32)])).save(&path).unwrap();
    let input = path.to_string_lossy().into_owned();
    let colours = |extra: &[&str]| {
        let out = dir().join(format!("steps-{}.png", extra.join("_").replace(',', "-")));
        let o = cli(&[&["render", input.as_str(), "-o", out.to_str().unwrap()], extra].concat());
        assert!(o.status.success(), "{extra:?}: {}", String::from_utf8_lossy(&o.stderr));
        let img = image::open(&out).unwrap().to_rgba8();
        // Colours along the top row, left to right, in order, without repeats.
        let mut row: Vec<[u8; 4]> = (0..8).map(|x| img.get_pixel(x, 0).0).collect();
        row.dedup();
        row
    };
    assert_eq!(colours(&[]).len(), 8, "smooth: each temperature its own colour");
    assert_eq!(colours(&["--steps", "2"]).len(), 2);
    assert_eq!(colours(&["--steps", "4"]).len(), 4);
    // 20 22 24 | 26 28 30 32 | 34: three colours, the middle band 26 … 32.
    let row = colours(&["--breaks", "25,33"]);
    assert_eq!(row.len(), 3);
    assert_eq!(colours(&["--breaks", "25"]).len(), 2);
    // Below zero, as written (not taken for an option).
    assert_eq!(colours(&["--breaks", "-5,25"]).len(), 2);
}

#[test]
fn render_leaves_temperatures_past_a_threshold_transparent() {
    // 8 × 4 pixels from 20 °C to 34 °C, 2 °C apart across.
    let path = dir().join("ramp-clear.png");
    let ck = |c: f32| ((c + 273.15) * 100.0).round() as u16;
    image::ImageBuffer::<image::Luma<u16>, _>::from_fn(8, 4, |x, _| image::Luma([ck(20.0 + 2.0 * x as f32)])).save(&path).unwrap();
    let input = path.to_string_lossy().into_owned();
    let render = |name: &str, extra: &[&str]| {
        let out = dir().join(name);
        let o = cli(&[&["render", input.as_str(), "-o", out.to_str().unwrap()], extra].concat());
        (o, out)
    };
    // 20 22 | 24 … 30 | 32 34: the ends clear in a PNG.
    let (o, out) = render("clear.png", &["--transparent-below", "23", "--transparent-above", "31"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let img = image::open(&out).unwrap().to_rgba8();
    let alpha: Vec<u8> = (0..8).map(|x| img.get_pixel(x, 0).0[3]).collect();
    assert_eq!(alpha, [0, 0, 255, 255, 255, 255, 0, 0]);
    // Below zero, as written; in a JPEG, black.
    let (o, out) = render("clear.jpg", &["--transparent-below", "-5", "--transparent-above", "31"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let img = image::open(&out).unwrap().to_rgb8();
    assert!(img.get_pixel(7, 0).0.iter().all(|&c| c < 30), "{:?}", img.get_pixel(7, 0));
    // Thresholds that would leave nothing: a usage error, before the file is read.
    let (o, _) = render("none.png", &["--transparent-below", "30", "--transparent-above", "20"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--transparent-below"));
}

#[test]
fn render_shows_an_isotherm_in_one_colour() {
    // Its own folder, removed however the test ends (a saved analysis is made in it).
    struct Gone(PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let own = dir().join("isotherm");
    let _gone = Gone(own.clone());
    let _ = std::fs::remove_dir_all(&own);
    std::fs::create_dir_all(&own).unwrap();
    // 8 × 4 pixels from 20 °C to 34 °C, 2 °C apart across.
    let path = own.join("ramp-isotherm.png");
    let ck = |c: f32| ((c + 273.15) * 100.0).round() as u16;
    image::ImageBuffer::<image::Luma<u16>, _>::from_fn(8, 4, |x, _| image::Luma([ck(20.0 + 2.0 * x as f32)])).save(&path).unwrap();
    let input = path.to_string_lossy().into_owned();
    let render = |name: &str, extra: &[&str]| {
        let out = own.join(name);
        let o = cli(&[&["render", input.as_str(), "-o", out.to_str().unwrap()], extra].concat());
        (o, out)
    };
    let row = |out: &std::path::Path| -> Vec<[u8; 4]> {
        let img = image::open(out).unwrap().to_rgba8();
        (0..8).map(|x| img.get_pixel(x, 0).0).collect()
    };
    let green = [0, 255, 0, 255];
    // 20 22 | 24 26 28 | 30 32 34: green from 24 to 28, both included.
    let (o, out) = render("iso.png", &["--isotherm", "24,28"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let r = row(&out);
    assert_eq!(r.iter().map(|p| *p == green).collect::<Vec<_>>(), [false, false, true, true, true, false, false, false]);
    // Open above, in another colour, before a transparency threshold.
    let (o, out) = render("iso-open.png", &["--isotherm", "30,", "--isotherm-colour", "#FF0080", "--transparent-above", "31"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(&row(&out)[5..], &[[255, 0, 128, 255]; 3]);
    // Usage errors, before the file is read: no end, an empty band, a colour not #rrggbb, a colour without a band.
    for bad in [
        &["--isotherm", ","][..],
        &["--isotherm", "30,20"],
        &["--isotherm", "20,30", "--isotherm-colour", "green"],
        &["--isotherm", "-5"],
        &["--isotherm", "1e6,"],
        &["--isotherm", ",-1e6"],
    ] {
        let (o, _) = render("bad.png", bad);
        assert_eq!(o.status.code(), Some(2), "{bad:?}");
    }
    // A colour without a band (none saved either): a usage error too, found once the file is read.
    let (o, _) = render("bad.png", &["--isotherm-colour", "#00ff00"]);
    assert_eq!(o.status.code(), Some(2));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.starts_with("error: --isotherm-colour needs --isotherm"), "{err:?}");
    // With a saved isotherm, the colour alone recolours it.
    let ok = cli(&["run", input.as_str(), "--cmd", r#"scale.isotherm={"from":30}"#, "--cmd", "analysis.save"]);
    assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
    let (o, out) = render("iso-saved.png", &["--isotherm-colour", "#0000ff"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(&row(&out)[5..], &[[0, 0, 255, 255]; 3]);
    let _ = std::fs::remove_file(format!("{input}.planck.json"));
}

#[test]
fn a_saved_analysis_is_applied_unless_told_not_to() {
    let file = thermal_png();
    let side = format!("{file}.planck.json");
    let ok = |o: &Output| {
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let out = ok(&cli(&["run", &file, "--cmd", r#"measure.add={"items":[{"shape":"5,1","name":"Warm"}]}"#, "--cmd", "analysis.save"]));
    assert!(out.contains("Saved the analysis to"), "{out}");
    assert!(std::path::Path::new(&side).is_file());
    // Inspect takes it in; --no-analysis reads the file as it is.
    assert!(ok(&cli(&["inspect", &file])).contains("measurement Warm: 30.0 °C"));
    assert!(!ok(&cli(&["inspect", &file, "--no-analysis"])).contains("Warm"));
    // Moved elsewhere, given by --analysis.
    let elsewhere = dir().join(format!("moved-{}.json", std::path::Path::new(&file).file_name().unwrap().to_string_lossy()));
    std::fs::rename(&side, &elsewhere).unwrap();
    assert!(!ok(&cli(&["inspect", &file])).contains("Warm"));
    assert!(ok(&cli(&["inspect", &file, "--analysis", elsewhere.to_str().unwrap()])).contains("measurement Warm"));
    // The same pixels under another name: the same image, so it applies.
    let other = thermal_png();
    std::fs::copy(&elsewhere, format!("{other}.planck.json")).unwrap();
    assert!(ok(&cli(&["inspect", &other])).contains("measurement Warm"));
    // Another image's: an error, not other numbers.
    let small = dir().join("small.png");
    image::ImageBuffer::<image::Luma<u16>, _>::from_fn(4, 4, |_, _| image::Luma([29315u16])).save(&small).unwrap();
    std::fs::copy(&elsewhere, format!("{}.planck.json", small.display())).unwrap();
    let o = cli(&["inspect", small.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("small.png.planck.json not applied") && err.contains("--no-analysis"), "{err}");
    assert!(cli(&["inspect", small.to_str().unwrap(), "--no-analysis"]).status.success());
    assert_eq!(cli(&["inspect", &file, "--analysis", "x.json", "--no-analysis"]).status.code(), Some(2));
}

#[test]
fn render_keeps_the_saved_scale_where_no_option_says_otherwise() {
    let file = thermal_png();
    let run = |args: &[&str]| {
        let o = cli(args);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    };
    run(&["run", &file, "--cmd", r#"view.palette={"palette":"inferno"}"#, "--cmd", r#"range.set={"low":20,"high":40}"#, "--cmd", "analysis.save"]);
    let out = |n: &str| dir().join(format!("{n}-{}", std::path::Path::new(&file).file_name().unwrap().to_string_lossy()));
    let (saved, given, plain) = (out("saved"), out("given"), out("plain"));
    run(&["render", &file, "-o", saved.to_str().unwrap()]);
    run(&["render", &file, "--no-analysis", "--palette", "inferno", "--min", "20", "--max", "40", "-o", given.to_str().unwrap()]);
    run(&["render", &file, "--no-analysis", "-o", plain.to_str().unwrap()]);
    let read = |p: &std::path::Path| std::fs::read(p).unwrap();
    assert_eq!(read(&saved), read(&given), "the saved palette and range");
    assert_ne!(read(&saved), read(&plain));
    // A saved range running downwards renders, as the viewer shows it.
    run(&["run", &file, "--cmd", r#"range.set={"low":40,"high":20}"#, "--cmd", "analysis.save"]);
    run(&["render", &file, "-o", saved.to_str().unwrap()]);
    // Given by an option, the range rises.
    assert_eq!(cli(&["render", &file, "--min", "25", "-o", saved.to_str().unwrap()]).status.code(), Some(1));
    // --steps gives even bands, also over breaks an analysis placed.
    run(&["run", &file, "--cmd", r#"range.set={"low":0,"high":40}"#, "--cmd", r#"scale.breaks={"breaks":[10]}"#, "--cmd", "analysis.save"]);
    run(&["render", &file, "--steps", "2", "-o", saved.to_str().unwrap()]);
    run(&["render", &file, "--no-analysis", "--palette", "inferno", "--min", "0", "--max", "40", "--steps", "2", "-o", given.to_str().unwrap()]);
    assert_eq!(read(&saved), read(&given), "even bands");
}

#[test]
fn render_takes_a_range_following_the_climate_from_the_saved_climate() {
    let file = thermal_png();
    let run = |args: &[&str]| {
        let o = cli(args);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    };
    let climate = r#"climate.set={"air":35,"humidity":50,"outside":15}"#;
    run(&["run", &file, "--cmd", climate, "--cmd", "range.climate", "--cmd", r#"view.palette={"palette":"inferno"}"#, "--cmd", "analysis.save"]);
    let out = |n: &str| dir().join(format!("{n}-climate-{}", std::path::Path::new(&file).file_name().unwrap().to_string_lossy()));
    let (saved, given) = (out("saved"), out("given"));
    run(&["render", &file, "-o", saved.to_str().unwrap()]);
    run(&["render", &file, "--no-analysis", "--palette", "inferno", "--min", "15", "--max", "35", "-o", given.to_str().unwrap()]);
    let read = |p: &std::path::Path| std::fs::read(p).unwrap();
    assert_eq!(read(&saved), read(&given), "from the outside air to the inside air");
}

#[cfg(unix)]
#[test]
fn a_folder_that_cant_be_written_keeps_nothing_and_the_analysis_goes_elsewhere() {
    use std::os::unix::fs::PermissionsExt;
    let ro = dir().join("read-only");
    let _ = std::fs::create_dir_all(&ro);
    let file = ro.join("a.png");
    std::fs::copy(thermal_png(), &file).unwrap();
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
    // Where permissions don't hold (run as root), there is nothing to check.
    let writable = std::fs::write(ro.join("probe"), b"").is_ok();
    let file_s = file.to_str().unwrap();
    let add = r#"measure.add={"items":[{"shape":"1,1","name":"Here"}]}"#;
    if !writable {
        let o = cli(&["run", file_s, "--cmd", add, "--cmd", "analysis.save"]);
        assert_eq!(o.status.code(), Some(1));
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(err.contains("cannot save a.png.planck.json"), "{err}");
        let left: Vec<_> = std::fs::read_dir(&ro).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["a.png"], "no sidecar, no temporary file");
    }
    // Saved elsewhere by name, and applied from there.
    let elsewhere = dir().join("ro-elsewhere.planck.json");
    let save = format!(r#"analysis.save={{"path":{}}}"#, serde_json::to_string(elsewhere.to_str().unwrap()).unwrap());
    let o = cli(&["run", file_s, "--cmd", add, "--cmd", &save]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = cli(&["inspect", file_s, "--analysis", elsewhere.to_str().unwrap()]);
    assert!(String::from_utf8_lossy(&o.stdout).contains("measurement Here"));
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn every_command_that_opens_a_file_can_leave_its_analysis_out() {
    let file = thermal_png();
    std::fs::write(format!("{file}.planck.json"), r#"{"planck":"analysis","version":99}"#).unwrap();
    // Refused: an error naming the way out, which each command takes.
    for args in [vec!["inspect", &file], vec!["align", &file], vec!["at", &file, "1", "1"]] {
        let o = cli(&args);
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&o.stderr).contains("--no-analysis"), "{args:?}");
    }
    assert!(cli(&["inspect", &file, "--no-analysis"]).status.success());
    // `align` then fails for its own reason (a PNG has no photo), not for the flag.
    let o = cli(&["align", &file, "--no-analysis"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("no visible photo"));
    // `run` goes on, saying so.
    let o = cli(&["run", &file, "--cmd", "range.fit"]);
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("warning: ") && String::from_utf8_lossy(&o.stderr).contains("not applied"));
    assert!(cli(&["run", &file, "--no-analysis", "--cmd", "range.fit"]).status.success());
    // So does a refused --analysis; a file opened later still takes its own sidecar.
    let o = cli(&["run", &file, "--analysis", &format!("{file}.planck.json"), "--cmd", "range.fit"]);
    assert!(o.status.success() && String::from_utf8_lossy(&o.stderr).contains("warning: "), "{}", String::from_utf8_lossy(&o.stderr));
    let other = thermal_png();
    let add = r#"measure.add={"items":[{"shape":"1,1","name":"Kept"}]}"#;
    assert!(cli(&["run", &other, "--no-analysis", "--cmd", add, "--cmd", "analysis.save"]).status.success());
    let good = dir().join(format!("good-{}.json", std::path::Path::new(&other).file_name().unwrap().to_string_lossy()));
    std::fs::copy(format!("{other}.planck.json"), &good).unwrap();
    let open = format!(r#"file.open={{"path":{}}}"#, serde_json::to_string(&other).unwrap());
    let remove = r#"measure.remove={"name":"Kept"}"#;
    // The first file (the same pixels) takes --analysis; the one opened next its own sidecar, so Kept is there again.
    let o = cli(&["run", &file, "--analysis", good.to_str().unwrap(), "--cmd", remove, "--cmd", &open, "--cmd", remove]);
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).matches("Removed Kept").count() == 2, "{}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn compare_measures_a_file_against_a_reference_and_checks_the_targets() {
    let file = thermal_png();
    let d = dir();
    let csv = |name: &str, text: &str| {
        let p = d.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    };
    // The same temperatures as CSV, in kelvin with decimal commas: every target met.
    let row = |k: &str, right: &str| format!("{k};{k};{k};{k};{right};{right};{right};{right}\n");
    let same = csv("same.csv", &format!("Exported temperatures\n{}", row("293,15", "303,15").repeat(4)));
    let o = cli(&["compare", &file, &same, "--csv-unit", "k", "--check"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let text = String::from_utf8(o.stdout).unwrap();
    assert!(text.starts_with("compared  32 of 8×4 pixels") && text.lines().filter(|l| l.ends_with(" met")).count() == 4, "{text}");
    // 0.3 K off on the right half: bias and mean error 0.15 K, so two targets fail; --check makes that exit 1.
    let off = csv("off.csv", &row("20", "30.3").repeat(4));
    let o = cli(&["compare", &file, &off, "--json"]);
    assert!(o.status.success());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["compared"], 32);
    assert!((v["mean_bias_k"].as_f64().unwrap() + 0.15).abs() < 1e-3, "{v}");
    assert_eq!(v["all_met"], false);
    let met: Vec<bool> = v["targets"].as_array().unwrap().iter().map(|t| t["met"].as_bool().unwrap()).collect();
    assert_eq!(met, [false, false, false, true]);
    assert_eq!((v["worst"]["x"].as_u64(), v["worst"]["y"].as_u64()), (Some(4), Some(0)));
    let o = cli(&["compare", &file, &off, "--check"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stdout).contains("NOT MET"));
    assert!(String::from_utf8_lossy(&o.stderr).contains("not every target is met"));
    // A reference of another size, or of a kind planck can't read, is an error.
    let small = csv("small.csv", "1,2\n3,4\n");
    assert_eq!(cli(&["compare", &file, &small]).status.code(), Some(1));
    assert_eq!(cli(&["compare", &file, &file.replace(".png", ".bmp")]).status.code(), Some(1));
}

#[test]
fn the_testo_variants_saved_with_other_parameters_hold_the_cameras_temperatures() {
    // testo's PC software saves changed parameters next to the camera's data, which it leaves alone
    // (docs/formats.md); planck reads the camera's temperatures from every variant.
    let dir = format!("{}/../../testfiles", env!("CARGO_MANIFEST_DIR"));
    let reference = self::dir().join("IR000574.tif");
    let reference = reference.to_string_lossy();
    assert!(cli(&["export", &format!("{dir}/IR000574.BMT"), "-o", &reference]).status.success());
    for variant in ["epsilon_0.3", "epsilon_0.6", "epsilon_0.6_ambchanged", "epsilon_0.6_refl0", "epsilon_0.6_refl40"] {
        let o = cli(&["compare", &format!("{dir}/IR000574_{variant}.BMT"), &reference, "--json", "--check"]);
        assert!(o.status.success(), "{variant}: {}", String::from_utf8_lossy(&o.stderr));
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        assert_eq!((v["compared"].as_u64(), v["largest_deviation_k"].as_f64()), (Some(320 * 240), Some(0.0)), "{variant}");
    }
}

#[test]
fn a_csv_export_compares_back_exactly() {
    let file = thermal_png();
    let csv = dir().join(format!("{}.csv", std::path::Path::new(&file).file_stem().unwrap().to_string_lossy()));
    let o = cli(&["export", &file, "-o", csv.to_str().unwrap()]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let text = std::fs::read_to_string(&csv).unwrap();
    assert_eq!(text.lines().count(), 4, "{text}");
    assert!(text.lines().all(|l| l.split(',').count() == 8), "{text}");
    let o = cli(&["compare", &file, csv.to_str().unwrap(), "--json", "--check"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((v["compared"].as_u64(), v["largest_deviation_k"].as_f64()), (Some(32), Some(0.0)), "{v}");
    // The command with a format named writes the same text under another name.
    let named = dir().join("named.txt");
    let cmd = format!(r#"export.temperatures={{"path":{},"format":"csv"}}"#, serde_json::to_string(named.to_str().unwrap()).unwrap());
    assert!(cli(&["run", &file, "--cmd", &cmd]).status.success());
    assert_eq!(std::fs::read(&named).unwrap(), std::fs::read(&csv).unwrap());
    // For Excel in German or French: semicolons and a decimal comma, compared back as exactly; the command's
    // separator writes the same text.
    let semi = dir().join("semi.csv");
    let o = cli(&["export", &file, "-o", semi.to_str().unwrap(), "--separator", "semicolon"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let text = std::fs::read_to_string(&semi).unwrap();
    assert!(text.lines().all(|l| l.split(';').count() == 8) && !text.contains('.'), "{text}");
    let o = cli(&["compare", &file, semi.to_str().unwrap(), "--json", "--check"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((v["compared"].as_u64(), v["largest_deviation_k"].as_f64()), (Some(32), Some(0.0)), "{v}");
    let cmd = format!(
        r#"export.temperatures={{"path":{},"format":"csv","separator":"semicolon"}}"#,
        serde_json::to_string(named.to_str().unwrap()).unwrap()
    );
    assert!(cli(&["run", &file, "--cmd", &cmd]).status.success());
    assert_eq!(std::fs::read(&named).unwrap(), std::fs::read(&semi).unwrap());
    // A separator is for CSV only.
    let o = cli(&["export", &file, "-o", dir().join("x.tiff").to_str().unwrap(), "--separator", "tab"]);
    assert_eq!(o.status.code(), Some(2), "a usage error");
    assert!(String::from_utf8_lossy(&o.stderr).contains("--separator is for a .csv output"));
    let cmd =
        format!(r#"export.temperatures={{"path":{},"format":"tiff","separator":"tab"}}"#, serde_json::to_string(named.to_str().unwrap()).unwrap());
    let o = cli(&["run", &file, "--cmd", &cmd]);
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("separator: only for CSV"), "{}", String::from_utf8_lossy(&o.stderr));
    // Without a format, the name must be .csv, as on the command line.
    let tiff = dir().join("sep.tiff");
    let cmd = format!(r#"export.temperatures={{"path":{},"separator":"tab"}}"#, serde_json::to_string(tiff.to_str().unwrap()).unwrap());
    let o = cli(&["run", &file, "--cmd", &cmd]);
    assert!(!o.status.success() && !tiff.exists(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(String::from_utf8_lossy(&o.stderr).contains(r#"only for CSV (format "csv" or a .csv path)"#), "{}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn uncertainties_given_come_back_with_the_temperatures() {
    let file = format!("{}/../../testfiles/flir_c2.jpg", env!("CARGO_MANIFEST_DIR"));
    let u = ["--u-emissivity", "0.02", "--u-reflected", "2", "--u-humidity", "5"];
    // Text: the temperature ± its uncertainty, then where it comes from.
    let o = cli(&[&["at", &file, "40", "30"], &u[..]].concat());
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let text = String::from_utf8(o.stdout).unwrap();
    let mut lines = text.lines();
    assert!(lines.next().is_some_and(|l| l.contains(" °C ± ") && l.ends_with(" K")), "{text}");
    assert!(lines.next().is_some_and(|l| l.starts_with("standard uncertainty (k = 1)") && l.contains("emissivity ±0.02")), "{text}");
    // JSON: the budget, whose contributions combine to the total.
    let o = cli(&[&["at", &file, "40", "30", "--json"], &u[..]].concat());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let b = &v["uncertainty"];
    let parts: Vec<f64> = b["contributions"].as_array().unwrap().iter().map(|c| c["kelvin"].as_f64().unwrap()).collect();
    assert_eq!(parts.len(), 3);
    assert!((parts.iter().map(|k| k * k).sum::<f64>().sqrt() - b["combined_k"].as_f64().unwrap()).abs() < 1e-9);
    assert_eq!(b["contributions"][2]["input"], "humidity");
    assert!((b["contributions"][2]["uncertainty"].as_f64().unwrap() - 0.05).abs() < 1e-12);
    // Without: no uncertainty at all.
    let o = cli(&["at", &file, "40", "30", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v.get("uncertainty").is_none());
    // inspect: each measurement's reading with its uncertainties, and what was assumed.
    let o = cli(&[&["inspect", &file, "--box", "10,10,20,20", "--json"], &u[..]].concat());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["uncertainties"]["emissivity"], 0.02);
    let m = v["measurements"].as_array().unwrap().last().unwrap();
    assert!(m["uncertainty"]["mean"]["combined_k"].as_f64().unwrap() > 0.0, "{m}");
    let o = cli(&[&["inspect", &file, "--box", "10,10,20,20"], &u[..]].concat());
    let text = String::from_utf8(o.stdout).unwrap();
    assert!(text.contains("uncertainties assumed (k = 1): emissivity ±0.02, reflected temperature ±2 K, relative humidity ±5 % points"), "{text}");
    assert!(text.lines().any(|l| l.starts_with("measurement Bx1: min ") && l.matches(" K").count() == 3), "{text}");
    // Each input's share of the mean, on the line below.
    let mut lines = text.lines().skip_while(|l| !l.starts_with("measurement Bx1: "));
    lines.next();
    assert!(
        lines.next().is_some_and(|l| l.starts_with("  mean's standard uncertainty (k = 1), propagated from the assumed: emissivity ±0.02 → ± ")),
        "{text}"
    );
    // Then the box's median, percentiles and spread.
    assert!(lines.next().is_some_and(|l| l.starts_with("  median ") && l.contains("5th–95th percentile") && l.ends_with(" K")), "{text}");
    assert!(m["celsius"]["median"].is_number() && m["celsius"]["std_dev"].as_f64().unwrap() >= 0.0, "{m}");
    // The map as a TIFF; asked for without uncertainties, refused.
    let out = dir().join("u.tiff");
    let out = out.to_string_lossy();
    let o = cli(&[&["export", &file, "-o", &out, "--uncertainty"], &u[..]].concat());
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(std::fs::metadata(&*out).unwrap().len() > 80 * 60 * 4);
    // Never taken for temperatures: refused when opened or compared against.
    let o = cli(&["inspect", &out]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("uncertainty map"));
    let o = cli(&["compare", &file, &out]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("uncertainty map"));
    // Usage errors, told before the file is read: no uncertainties given, or not a TIFF.
    assert_eq!(cli(&["export", &file, "-o", &out, "--uncertainty"]).status.code(), Some(2));
    assert_eq!(cli(&[&["export", &file, "-o", &out, "--uncertainty", "--separator", "tab"], &u[..]].concat()).status.code(), Some(2));
    let png = dir().join("u.png");
    assert_eq!(cli(&["export", &file, "-o", &png.to_string_lossy(), "--uncertainty", "--u-emissivity", "0.02"]).status.code(), Some(2));
    // Only where temperatures are read out: not on render, profile or compare.
    assert_eq!(cli(&["render", &file, "-o", &png.to_string_lossy(), "--u-emissivity", "0.02"]).status.code(), Some(2));
    // A negative uncertainty is a usage error; one past its range both ways, or on a file of temperatures, a failure.
    assert_eq!(cli(&["at", &file, "1", "1", "--u-emissivity", "-0.1"]).status.code(), Some(2));
    assert_eq!(cli(&["at", &file, "1", "1", "--u-humidity", "90"]).status.code(), Some(1));
    assert_eq!(cli(&["at", &thermal_png(), "1", "1", "--u-emissivity", "0.02"]).status.code(), Some(1));
}

#[test]
fn measurement_statistics_are_exported_from_the_saved_analysis() {
    let file = thermal_png();
    let ok = |o: &Output| {
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    // A box over both halves (20 °C and 30 °C, four pixels each), saved beside the file.
    ok(&cli(&["run", &file, "--cmd", r#"measure.add={"items":[{"shape":[2,0,4,2],"name":"Edge"}]}"#, "--cmd", "analysis.save"]));
    let csv = dir().join(format!("{}-stats.csv", std::path::Path::new(&file).file_stem().unwrap().to_string_lossy()));
    ok(&cli(&["export", &file, "--measurements", "-o", csv.to_str().unwrap(), "--separator", "semicolon"]));
    assert_eq!(
        std::fs::read_to_string(&csv).unwrap(),
        "name;kind;camera;pixels;min_celsius;max_celsius;mean_celsius;median_celsius;p5_celsius;p95_celsius;std_dev_k;variance_k2\r\n\
         Edge;box;false;8;20;30;25;25;20;30;5;25\r\n"
    );
    let json = csv.with_extension("json");
    ok(&cli(&["export", &file, "--measurements", "-o", json.to_str().unwrap()]));
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
    assert_eq!((v["measurements"][0]["name"].as_str(), v["measurements"][0]["mean"].as_f64()), (Some("Edge"), Some(25.0)), "{v}");
    // The same as the command writes.
    let again = dir().join(format!("{}-again.json", std::path::Path::new(&file).file_stem().unwrap().to_string_lossy()));
    let cmd = format!(r#"export.measurements={{"path":{}}}"#, serde_json::to_string(again.to_str().unwrap()).unwrap());
    ok(&cli(&["run", &file, "--cmd", &cmd]));
    assert_eq!(std::fs::read(&again).unwrap(), std::fs::read(&json).unwrap());
    // Without them: an error. Usage errors before the file is read.
    let o = cli(&["export", &file, "--measurements", "--no-analysis", "-o", csv.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("no measurements"));
    for bad in [
        &["--measurements", "-o", "x.png"][..],
        &["--measurements", "--uncertainty", "-o", "x.csv"],
        &["--measurements", "-o", "x.json", "--separator", "tab"],
        &["-o", "x.json"],
    ] {
        let o = cli(&[&["export", "missing.png"], bad].concat());
        assert_eq!(o.status.code(), Some(2), "{bad:?}: {}", String::from_utf8_lossy(&o.stderr));
    }
}

#[test]
fn a_thumbnail_never_writes_over_a_camera_thermogram() {
    let samples = format!("{}/../../testfiles", env!("CARGO_MANIFEST_DIR"));
    let other = dir().join("thumb-target-flir.jpg");
    std::fs::copy(format!("{samples}/flir_c2.jpg"), &other).unwrap();
    let before = std::fs::read(&other).unwrap();
    let o = cli(&["thumbnail", &thermal_png(), "-o", other.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("camera's thermogram"), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(std::fs::read(&other).unwrap(), before);
}

#[test]
fn a_project_gives_its_files_their_analyses_and_run_saves_into_it() {
    struct Gone(PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let own = dir().join("project");
    let _gone = Gone(own.clone());
    let _ = std::fs::remove_dir_all(&own);
    std::fs::create_dir_all(&own).unwrap();
    let file = own.join("a.png");
    std::fs::rename(thermal_png(), &file).unwrap();
    let other = own.join("b.png");
    std::fs::rename(thermal_png(), &other).unwrap();
    let (file_s, project) = (file.to_str().unwrap(), own.join("p.planck-project.json"));
    let project_s = project.to_str().unwrap();
    let ok = |o: &Output| {
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let new = format!(r#"project.new={{"path":{project_s:?},"files":[{file_s:?}]}}"#);
    ok(&cli(&["run", file_s, "--cmd", r#"measure.add={"items":[{"shape":"5,1","name":"Warm"}]}"#, "--cmd", &new]));
    assert!(!own.join("a.png.planck.json").exists(), "the analysis went into the project");
    assert!(ok(&cli(&["inspect", file_s, "--project", project_s])).contains("measurement Warm: 30.0 °C"));
    assert!(!ok(&cli(&["inspect", file_s])).contains("Warm"), "no sidecar");
    // run saves into the project.
    let out = ok(&cli(&["run", file_s, "--project", project_s, "--cmd", r#"measure.rename={"name":"Warm","to":"Hot"}"#, "--cmd", "analysis.save"]));
    assert!(out.contains("Saved the analysis to the project p.planck-project.json"), "{out}");
    assert!(ok(&cli(&["inspect", file_s, "--project", project_s])).contains("measurement Hot"));
    // A file it doesn't list, a project that isn't one, and with --no-analysis or --analysis.
    let o = cli(&["inspect", other.to_str().unwrap(), "--project", project_s]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("b.png is not in p.planck-project.json"));
    assert_eq!(cli(&["inspect", file_s, "--project", file_s]).status.code(), Some(1));
    assert_eq!(cli(&["inspect", file_s, "--project", project_s, "--no-analysis"]).status.code(), Some(2));
    assert_eq!(cli(&["inspect", file_s, "--project", project_s, "--analysis", "x.json"]).status.code(), Some(2));
    // An analysis in it this file refuses: the hint says how to retry (not --no-analysis beside --project).
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&project).unwrap()).unwrap();
    v["files"][0]["analysis"] = serde_json::json!({"planck": "analysis", "version": 99});
    std::fs::write(&project, v.to_string()).unwrap();
    let o = cli(&["inspect", file_s, "--project", project_s]);
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("--no-analysis instead of --project"), "{err}");
}

#[test]
fn mcp_without_roots_uses_the_folder_it_starts_in_but_never_one_holding_home() {
    // Its own folder, removed however the test ends.
    struct Gone(PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let own = dir().join("mcp-default-roots");
    let _gone = Gone(own.clone());
    let _ = std::fs::remove_dir_all(&own);
    let here = own.join("here");
    let other = own.join("other");
    std::fs::create_dir_all(here.join("sub")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    // Resolved, as the server's current folder is (a temporary folder reached through a link, as on macOS). Not on
    // Windows, where a resolved path is verbatim (`\\?\C:\…`), which isn't taken as a process's current folder.
    let resolve = |p: PathBuf| if cfg!(windows) { p } else { std::fs::canonicalize(p).unwrap() };
    let (here, other) = (resolve(here), resolve(other));
    // The input closed at once: the server says which folders it uses, then ends.
    let mcp = |cwd: &Path, home: &Path, args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_planck-cli"));
        let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        // An empty home: not known.
        if home.as_os_str().is_empty() {
            c.env_remove(var)
        } else {
            c.env(var, home)
        };
        c.current_dir(cwd).arg("mcp").args(args);
        c.output().unwrap()
    };
    let stderr = |o: &Output| String::from_utf8_lossy(&o.stderr).into_owned();
    let resolved = |p: &Path| std::fs::canonicalize(p).unwrap().display().to_string();
    // No flags: both folders are the one it starts in, as an agent starting it in its project does.
    let o = mcp(&here, &other, &[]);
    assert!(o.status.success(), "{}", stderr(&o));
    let h = resolved(&here);
    assert!(stderr(&o).contains(&format!("reading from {h}, writing to {h}")), "{}", stderr(&o));
    // One flag: the other is still the current folder.
    let o = mcp(&here, &other, &["--write-root", other.to_str().unwrap()]);
    assert!(stderr(&o).contains(&format!("reading from {h}, writing to {}", resolved(&other))), "{}", stderr(&o));
    // Started in the home folder (one that is missing too), in one holding it, at the file system's root, or where
    // the home folder isn't known: refused (a client that starts servers
    // there would open everything below), with what to do.
    let root = here.ancestors().last().unwrap().to_owned();
    for (cwd, home) in [(&here, &here), (&here, &here.join("sub")), (&here, &here.join("missing")), (&root, &other), (&here, &PathBuf::new())] {
        let o = mcp(cwd, home, &[]);
        assert_eq!(o.status.code(), Some(2), "{}: {}", cwd.display(), stderr(&o));
        assert!(stderr(&o).contains("give --read-root and --write-root"), "{}", stderr(&o));
    }
    // A home folder that is missing, spelled through a link to where it is started: refused too.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&here, other.join("link")).unwrap();
        let o = mcp(&here, &other.join("link/missing"), &[]);
        assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    }
    // Given, the home folder is taken: the user chose it.
    let o = mcp(&here, &here, &["--read-root", ".", "--write-root", "."]);
    assert!(o.status.success(), "{}", stderr(&o));
}

#[test]
fn mcp_speaks_only_the_protocol_on_stdout() {
    let root = dir().join("mcp-root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::copy(thermal_png(), root.join("t.png")).unwrap();
    let r = root.to_str().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_planck-cli"))
        // --open is from the current folder, like every file argument.
        .current_dir(&root)
        .args(["mcp", "--read-root", r, "--write-root", r, "--open", "t.png"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().unwrap();
        let too_long = format!("\"{}\"\n", "x".repeat(planck_mcp::MAX_MESSAGE + 10));
        let messages = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#.to_owned() + "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_owned() + "\n",
            too_long,
            // Exactly as long as a message may be, ended by \r\n: read.
            {
                let ping = r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#;
                format!("{ping}{}\r\n", " ".repeat(planck_mcp::MAX_MESSAGE - ping.len()))
            },
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"temperature_at","arguments":{"x":7,"y":0}}}"#.to_owned() + "\n",
        ];
        for m in messages {
            stdin.write_all(m.as_bytes()).unwrap();
        }
    }
    let o = child.wait_with_output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let replies: Vec<serde_json::Value> = String::from_utf8(o.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    // One reply per request and one for the line too long to read; none for the notification.
    assert_eq!(replies.len(), 4, "{replies:?}");
    assert_eq!(replies[0]["id"], 1);
    assert!(replies[1]["error"].is_object());
    assert_eq!(replies[2]["id"], 3, "{}", replies[2]);
    let at: serde_json::Value = serde_json::from_str(replies[3]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    // The file --open opened: its right half is the warm one.
    assert!(at["celsius"].as_f64().unwrap() > 25.0, "{at}");
}

#[test]
fn the_saved_inside_climate_gives_inspect_and_at_the_surface_humidity() {
    let file = thermal_png();
    let ok = |o: &Output| {
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    ok(&cli(&["run", &file, "--cmd", r#"climate.set={"air":20,"humidity":50}"#, "--cmd", "analysis.save"]));
    let text = ok(&cli(&["inspect", &file]));
    assert!(text.contains("inside climate: 20 °C, 50 %, dew point 9.3 °C"), "{text}");
    let v: serde_json::Value = serde_json::from_str(&ok(&cli(&["inspect", &file, "--json"]))).unwrap();
    assert_eq!(v["climate"]["air"], 20.0);
    assert!((v["climate"]["dewPoint"].as_f64().unwrap() - 9.26).abs() < 0.05);
    let at = ok(&cli(&["at", &file, "5", "1"]));
    assert!(at.contains("surface humidity") && at.contains("% with the inside climate"), "{at}");
    let v: serde_json::Value = serde_json::from_str(&ok(&cli(&["at", &file, "5", "1", "--json"]))).unwrap();
    assert!(v["surface_humidity"].as_f64().is_some(), "{v}");
    assert!(!ok(&cli(&["at", &file, "5", "1", "--no-analysis"])).contains("surface humidity"));
}

#[test]
fn the_saved_outside_air_gives_inspect_frsi_and_the_shares_at_risk() {
    let file = thermal_png();
    let ok = |o: &Output| {
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    ok(&cli(&[
        "run",
        &file,
        "--cmd",
        r#"measure.add={"items":[{"shape":[0,0,4,4],"name":"Corner"}]}"#,
        "--cmd",
        r#"climate.set={"air":20,"humidity":50,"outside":0}"#,
        "--cmd",
        r#"risk.set={"frsi":0.75}"#,
        "--cmd",
        "analysis.save",
    ]));
    let text = ok(&cli(&["inspect", &file]));
    assert!(text.contains("outside air 0 °C, minimum fRsi 0.63"), "{text}");
    assert!(text.contains("at risk at or below 15.0 °C (80 % surface humidity or fRsi 0.75): Corner "), "{text}");
    let v: serde_json::Value = serde_json::from_str(&ok(&cli(&["inspect", &file, "--json"]))).unwrap();
    assert_eq!(v["climate"]["outside"], 0.0);
    assert_eq!(v["climate"]["risk"]["critical"], 15.0);
    assert_eq!(v["measurements"][0]["label"], "Corner");
    assert!(v["measurements"][0]["at_risk"].as_f64().is_some(), "{v}");
    let at = ok(&cli(&["at", &file, "5", "1"]));
    assert!(at.contains("fRsi ") && at.contains("with the outside temperature"), "{at}");
    let v: serde_json::Value = serde_json::from_str(&ok(&cli(&["at", &file, "5", "1", "--json"]))).unwrap();
    assert!(v["frsi"].as_f64().is_some(), "{v}");
    // An alarm on fRsi, with the saved climate: STAT and ON in either order.
    let text = ok(&cli(&["inspect", &file, "--alarm", "Mould=above:-100:frsi:max", "--alarm", "Drop=below:100:min:insideDifference"]));
    assert!(text.contains("alarm Mould (fRsi of max above -100): Corner crossed"), "{text}");
    assert!(text.contains("alarm Drop (min − inside air below 100 K): Corner crossed"), "{text}");
    let v: serde_json::Value = serde_json::from_str(&ok(&cli(&["inspect", &file, "--json", "--alarm", "below:0.7:min:frsi"]))).unwrap();
    assert_eq!((&v["thresholds"][0]["on"], &v["thresholds"][0]["below"]), (&serde_json::json!("frsi"), &serde_json::json!(0.7)));
    // Malformed: a usage error; without the climate it needs: refused.
    for bad in ["below:1:min:min", "below:1:frsi:insideDifference", "below:1:kelvin"] {
        assert_eq!(cli(&["inspect", &file, "--alarm", bad]).status.code(), Some(2), "{bad}");
    }
    let o = cli(&["inspect", &file, "--no-analysis", "--alarm", "below:0.7:frsi"]);
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("needs the inside climate"), "{o:?}");
    // Without the analysis, none of it.
    let v: serde_json::Value = serde_json::from_str(&ok(&cli(&["inspect", &file, "--json", "--no-analysis"]))).unwrap();
    assert!(v.get("climate").is_none() && v["measurements"][0].get("at_risk").is_none(), "{v}");
}

#[test]
fn report_saves_the_page_on_the_paper_asked_and_refuses_bad_flags() {
    let input = thermal_png();
    // A page's pixels: its millimetres at its dots per inch.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let px = |(w, h): (f64, f64), dpi: f64| ((w * dpi / 25.4).round() as u32, (h * dpi / 25.4).round() as u32);
    let (a4, letter) = ((210.0, 297.0), (215.9, 279.4));
    for (extra, size) in [
        (vec![], px(a4, 300.0)),
        (vec!["--paper", "letter"], px(letter, 300.0)),
        (vec!["--landscape"], px((a4.1, a4.0), 300.0)),
        (vec!["--paper", "100x60", "--dpi", "150"], px((100.0, 60.0), 150.0)),
        (vec!["--text-scale", "1.5", "--dpi", "72"], px(a4, 72.0)),
        // A paper too large at the layout's 300 dpi, saved at the dpi given.
        (vec!["--paper", "800x800", "--dpi", "100"], px((800.0, 800.0), 100.0)),
    ] {
        let out = dir().join(format!("report{}.png", extra.join("")));
        let mut args = vec!["report", input.as_str(), "-o", out.to_str().unwrap(), "--notes", "Seen from the garden"];
        args.extend(extra.iter().copied());
        let o = cli(&args);
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(image::image_dimensions(&out).unwrap(), size, "{args:?}");
    }
    // A template's layout.
    let template = dir().join("t.planck-report.json");
    std::fs::write(&template, r#"{"planckReport": 1, "paper": "letter", "blocks": [{"kind": "thermal", "at": [10, 10, 100, 80]}]}"#).unwrap();
    let out = dir().join("from-template.jpg");
    let o = cli(&["report", &input, "-o", out.to_str().unwrap(), "--template", template.to_str().unwrap()]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(image::image_dimensions(&out).unwrap(), px(letter, 300.0));
    // A paper and a resolution asked for together, whatever the template's: 800 × 800 mm at 100 dpi to A4 at 600.
    let large = dir().join("large.planck-report.json");
    std::fs::write(
        &large,
        r#"{"planckReport": 1, "paper": {"width": 800, "height": 800}, "dpi": 100, "blocks": [{"kind": "thermal", "at": [10, 10, 100, 80]}]}"#,
    )
    .unwrap();
    let out = dir().join("a4-600.png");
    let o = cli(&["report", &input, "-o", out.to_str().unwrap(), "--template", large.to_str().unwrap(), "--paper", "a4", "--dpi", "600"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(image::image_dimensions(&out).unwrap(), px(a4, 600.0));
    // Fitted likewise: the dpi asked for the fitted page, not the template's 800 mm. Fitted: the block (100 × 80 mm)
    // and the margin on each side.
    let fitted = |margin: f64| (100.0 + 2.0 * margin, 80.0 + 2.0 * margin);
    let out = dir().join("fit-600.png");
    let o = cli(&["report", &input, "-o", out.to_str().unwrap(), "--template", large.to_str().unwrap(), "--fit", "2", "--dpi", "600"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(image::image_dimensions(&out).unwrap(), px(fitted(2.0), 600.0));
    // Without --dpi: fitted from a paper too large at the layout's 300 dpi, then saved at those 300 dpi.
    let out = dir().join("fit-paper.png");
    let o = cli(&["report", &input, "-o", out.to_str().unwrap(), "--template", template.to_str().unwrap(), "--paper", "700x700", "--fit", "5"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // (The block scaled with the paper, from Letter to 700 mm, then the page fitted to it, 5 mm around; to 0.1 mm.)
    let (w, h) = image::image_dimensions(&out).unwrap();
    let (ew, eh) = px((100.0 * 700.0 / letter.0 + 10.0, 80.0 * 700.0 / letter.1 + 10.0), 300.0);
    assert!(w.abs_diff(ew) <= 3 && h.abs_diff(eh) <= 3, "{w} × {h}, not about {ew} × {eh}");
    // Fitted to the template's one block, 2 mm around it.
    let out = dir().join("fitted.png");
    let o = cli(&["report", &input, "-o", out.to_str().unwrap(), "--template", template.to_str().unwrap(), "--fit", "2"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(image::image_dimensions(&out).unwrap(), px(fitted(2.0), 300.0));
    // As a PDF, by its extension (on the fitted paper: its size in points, 72 an inch).
    let out = dir().join("fitted.pdf");
    let o = cli(&["report", &input, "-o", out.to_str().unwrap(), "--template", template.to_str().unwrap(), "--fit", "2"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let pdf = std::fs::read(&out).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    let media = format!("/MediaBox [0 0 {}", (fitted(2.0).0 * 72.0 / 25.4 * 100.0).floor() / 100.0);
    assert!(pdf.windows(media.len()).any(|w| w == media.as_bytes()), "{media}");
    // Usage errors exit 2; a template that isn't one, 1.
    for args in [
        vec!["report", input.as_str(), "-o", "/tmp/x.tif"],
        vec!["report", input.as_str(), "-o", "/tmp/x.png", "--paper", "a3"],
        vec!["report", input.as_str(), "-o", "/tmp/x.png", "--paper", "5x60"],
    ] {
        assert_eq!(cli(&args).status.code(), Some(2), "{args:?}");
    }
    let o = cli(&["report", &input, "-o", "/tmp/x.tif"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains(".png, .jpg, .jpeg or .pdf"), "{}", String::from_utf8_lossy(&o.stderr));
    // A resolution out of range: refused (1), nothing written.
    let out = dir().join("z.png");
    assert_eq!(cli(&["report", &input, "-o", out.to_str().unwrap(), "--dpi", "1200"]).status.code(), Some(1));
    assert!(!out.exists());
    let o = cli(&["report", &input, "-o", dir().join("y.png").to_str().unwrap(), "--template", input.as_str()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("not"), "{}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn mcp_listens_over_http_only_with_a_token_and_on_this_machine() {
    use std::io::{BufRead, Read, Write};
    let root = dir().join("mcp-http");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::copy(thermal_png(), root.join("t.png")).unwrap();
    let r = root.to_str().unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let start = |listen: &str, token: Option<&str>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_planck-cli"));
        c.current_dir(&root).args(["mcp", "--read-root", r, "--write-root", r, "--open", "t.png", "--listen", listen]);
        c.env_remove("PLANCK_MCP_TOKEN");
        if let Some(t) = token {
            c.env("PLANCK_MCP_TOKEN", t);
        }
        c
    };
    // Without a token, with a short one, or on an address other machines reach: usage errors, nothing listens.
    assert_eq!(start("127.0.0.1:0", None).output().unwrap().status.code(), Some(2));
    assert_eq!(start("127.0.0.1:0", Some("short")).output().unwrap().status.code(), Some(2));
    assert_eq!(start("0.0.0.0:0", Some(token)).output().unwrap().status.code(), Some(2));
    /// The server, ended however the test ends.
    struct Server(std::process::Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut child =
        Server(start("127.0.0.1:0", Some(token)).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap());
    // The address it listens on, from its first line on stderr.
    let mut err = std::io::BufReader::new(child.0.stderr.take().unwrap());
    let mut line = String::new();
    err.read_line(&mut line).unwrap();
    let url = line.split_whitespace().find(|w| w.starts_with("http://")).unwrap_or_else(|| panic!("{line}")).trim_end_matches(',').to_owned();
    let addr = url.trim_start_matches("http://").trim_end_matches("/mcp").to_owned();
    // The rest of stderr, line by line, as the server goes.
    let (tell, said) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in err.lines() {
            let Ok(line) = line else { break };
            if tell.send(line).is_err() {
                break;
            }
        }
    });
    let port = addr.rsplit(':').next().unwrap().to_owned();
    let post_as = |host: &str, body: &str, auth: Option<&str>, session: Option<&str>| -> (u16, String, String) {
        let mut s = std::net::TcpStream::connect(&addr).unwrap();
        let mut req = format!("POST /mcp HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n", body.len());
        if let Some(a) = auth {
            req += &format!("Authorization: Bearer {a}\r\n");
        }
        if let Some(id) = session {
            req += &format!("Mcp-Session-Id: {id}\r\n");
        }
        s.write_all(format!("{req}\r\n{body}").as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        let (head, body) = out.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, head.to_owned(), body.to_owned())
    };
    let post = |body: &str, auth: Option<&str>, session: Option<&str>| post_as(&addr, body, auth, session);
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#;
    assert_eq!(post(init, None, None).0, 401);
    // A client with the token whose head is in (its body not yet sent) keeps its connection whatever comes after.
    let ping = r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#;
    // A connection with the token whose head the server has checked: it asks for 100 Continue, which comes only
    // once the token is shown, and holds back its body.
    let hold = || {
        let mut s = std::net::TcpStream::connect(&addr).unwrap();
        let head = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nExpect: 100-continue\r\nContent-Length: {}\r\n\r\n",
            ping.len()
        );
        s.write_all(head.as_bytes()).unwrap();
        let mut go = [0u8; 25];
        s.read_exact(&mut go).unwrap();
        assert_eq!(&go, b"HTTP/1.1 100 Continue\r\n\r\n");
        s
    };
    let mut proven = hold();
    // Without the token, asking to continue gets the refusal, not 100 Continue.
    {
        let mut s = std::net::TcpStream::connect(&addr).unwrap();
        s.write_all(format!("POST /mcp HTTP/1.1\r\nHost: {addr}\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\n").as_bytes()).unwrap();
        let mut first = [0u8; 12];
        s.read_exact(&mut first).unwrap();
        assert_eq!(String::from_utf8_lossy(&first), "HTTP/1.1 401");
    }
    // Clients without the token that take every connection, more than twice over, and send nothing (or part of a
    // head) don't keep one with the token out: it closes the oldest of them.
    let stalled: Vec<_> = (0..40)
        .map(|_| {
            let mut s = std::net::TcpStream::connect(&addr).unwrap();
            s.write_all(b"POST /mcp HTTP/1.1\r\nHost: ").unwrap();
            s
        })
        .collect();
    let asked = std::time::Instant::now();
    let (status, head, _) = post(init, Some(token), None);
    assert_eq!(status, 200, "{head}");
    assert!(asked.elapsed() < std::time::Duration::from_secs(10), "{:?}", asked.elapsed());
    drop(stalled);
    proven.write_all(ping.as_bytes()).unwrap();
    let mut answer = String::new();
    proven.read_to_string(&mut answer).unwrap();
    // Answered (without a session id: 400), not closed.
    assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
    // One that stays silent is closed when its time for the head is up, and told so.
    let mut silent = std::net::TcpStream::connect(&addr).unwrap();
    let silent_since = std::time::Instant::now();
    silent.set_read_timeout(Some(std::time::Duration::from_secs(25))).unwrap();
    // The machine's name is this machine too (no session id: 400, past the Host check); another name is not.
    assert_eq!(post_as(&format!("localhost:{port}"), r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#, Some(token), None).0, 400);
    assert_eq!(post_as(&format!("example.com:{port}"), r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#, Some(token), None).0, 403);
    // A body too large is refused, and the client reads the refusal (the connection isn't reset under it).
    {
        let mut s = std::net::TcpStream::connect(&addr).unwrap();
        let big = vec![b' '; planck_mcp::MAX_MESSAGE + 1];
        let _ = s.write_all(format!("POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\n\r\n", big.len()).as_bytes());
        let _ = s.write_all(&big);
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        assert!(out.starts_with("HTTP/1.1 413"), "{out}");
    }
    let session = head.lines().find_map(|l| l.strip_prefix("Mcp-Session-Id: ")).unwrap().to_owned();
    // --open's file is open in the session, and a tool reads it.
    let call = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"temperature_at","arguments":{"x":7,"y":0}}}"#;
    // A reply that names the file (opening it again does) to a client that leaves before reading it: the next
    // reply names it again. The client only ends its sending side and reads on, so it sees which came first (its
    // leaving, or the reply): when the reply came first, it is tried again. A reply not sent is followed by the
    // connection's close only after the session has been told, so nothing sent after it overtakes that.
    let reopen =
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"run_command","arguments":{"id":"file.open","params":{"path":"t.png"}}}}"#;
    let mut left = false;
    for _ in 0..20 {
        let mut s = std::net::TcpStream::connect(&addr).unwrap();
        s.write_all(
            format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nMcp-Session-Id: {session}\r\nContent-Length: {}\r\n\r\n{reopen}",
                reopen.len()
            )
            .as_bytes(),
        )
        .unwrap();
        s.shutdown(std::net::Shutdown::Write).unwrap();
        let mut rest = String::new();
        s.read_to_string(&mut rest).unwrap();
        if rest.is_empty() {
            left = true;
            break;
        }
        // The reply came first, and said what it had to.
        assert!(rest.contains("the open file is now t.png"), "{rest}");
    }
    assert!(left, "the server never saw a client leave");
    let (status, _, body) = post(call, Some(token), Some(&session));
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("the open file is now t.png"), "{body}");
    // And it said so on stderr.
    loop {
        let line = said.recv_timeout(std::time::Duration::from_secs(20)).expect("no word of the reply lost");
        if line.contains("a reply never reached its client") {
            break;
        }
    }
    let (_, _, body) = post(call, Some(token), Some(&session));
    assert!(!body.contains("the open file is now"), "{body}");
    let reply: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    let mut told = String::new();
    silent.read_to_string(&mut told).unwrap();
    assert!(told.starts_with("HTTP/1.1 408"), "{told}");
    assert!(silent_since.elapsed() < std::time::Duration::from_secs(20), "{:?}", silent_since.elapsed());
    // Every connection taken by clients with the token (their bodies still to come): a newcomer reads that the
    // server is busy, whole.
    let held: Vec<_> = (0..16).map(|_| hold()).collect();
    let (status, head, _) = post(ping, Some(token), None);
    assert_eq!(status, 503, "{head}");
    assert!(head.contains("Retry-After: 1"), "{head}");
    drop(held);
    child.0.kill().unwrap();
    let mut stdout = Vec::new();
    child.0.stdout.take().unwrap().read_to_end(&mut stdout).unwrap();
    // Nothing on stdout: the protocol goes over HTTP.
    assert!(stdout.is_empty(), "{}", String::from_utf8_lossy(&stdout));
}

// The synthetic scenes the reading crate's tests build.
#[allow(dead_code, reason = "shared with the reading crate's tests, which use more of it")]
#[path = "../../../../crates/thermogram/tests/it/fixture.rs"]
mod fixture;

#[test]
fn stitch_writes_a_panorama_and_reports_it() {
    let d = dir().join("stitch");
    std::fs::create_dir_all(&d).unwrap();
    let scene = fixture::Scene::new(9);
    let frames: Vec<String> = (0..3)
        .map(|k| {
            let path = d.join(format!("f{k}.tif"));
            let t = scene.frame(96, 72, 30.0, &fixture::ypr(18.0 * f64::from(k), 0.0, 0.0));
            planck_thermogram::plain::write_tiff(&t, &path).unwrap();
            path.to_string_lossy().into_owned()
        })
        .collect();
    let out = d.join("p.tif").to_string_lossy().into_owned();
    let mut args: Vec<&str> = vec!["stitch"];
    args.extend(frames.iter().map(String::as_str));
    args.extend(["-o", &out, "--fov", "30", "--json"]);
    let o = cli(&args);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let report: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(report["frames"].as_array().unwrap().len(), 3);
    assert!(report["width"].as_u64().unwrap() > 96);
    let inspect = cli(&["inspect", &out]);
    assert!(String::from_utf8_lossy(&inspect.stdout).contains("panorama stitched by planck from 3 frames"));
    // A pixel's frame, as the viewer names it: one of the three; a frame given has none.
    let (cx, cy) = ((report["width"].as_u64().unwrap() / 2).to_string(), (report["height"].as_u64().unwrap() / 2).to_string());
    let frame_of = |file: &str| {
        let o = cli(&["at", file, &cx, &cy, "--json"]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice::<serde_json::Value>(&o.stdout).unwrap()["panorama_frame"].as_str().map(str::to_owned)
    };
    let named = frame_of(&out).expect("the panorama names its frame");
    assert!(["f0.tif", "f1.tif", "f2.tif"].contains(&named.as_str()), "{named}");
    let o = cli(&["at", &frames[0], "10", "10", "--json"]);
    assert!(serde_json::from_slice::<serde_json::Value>(&o.stdout).unwrap().get("panorama_frame").is_none());
    let text = cli(&["at", &out, &cx, &cy]);
    assert!(String::from_utf8_lossy(&text.stdout).contains(&format!("measured by frame {named}")));
    // Without a field of view (TIFFs hold none) it fails; out of range, or one frame, or the output one of the
    // frames, it is a usage error or a refusal, and nothing is written.
    let gone = d.join("q.tif").to_string_lossy().into_owned();
    assert_eq!(cli(&["stitch", &frames[0], &frames[1], "-o", &gone]).status.code(), Some(1));
    assert_eq!(cli(&["stitch", &frames[0], &frames[1], "-o", &gone, "--fov", "0"]).status.code(), Some(2));
    assert_eq!(cli(&["stitch", &frames[0], &frames[1], "-o", &gone, "--min-overlap", "2"]).status.code(), Some(2));
    assert_eq!(cli(&["stitch", &frames[0], "-o", &gone, "--fov", "30"]).status.code(), Some(2));
    assert!(!Path::new(&gone).exists());
    let before = std::fs::read(&frames[1]).unwrap();
    assert_eq!(cli(&["stitch", &frames[0], &frames[1], "-o", &frames[1], "--fov", "30"]).status.code(), Some(1));
    assert_eq!(std::fs::read(&frames[1]).unwrap(), before);
    // As a command `run` takes: it says that stitching started, then how it ended.
    let again = d.join("r.tif").to_string_lossy().into_owned();
    let cmd = format!("stitch.run={}", serde_json::json!({ "paths": frames, "path": again, "fov": 30.0 }));
    let o = cli(&["run", &frames[0], "--cmd", &cmd, "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let message = v[0]["message"].as_str().unwrap();
    assert!(message.starts_with("Stitching 3 frames…\nStitched 3 of 3 frames into r.tif"), "{message}");
}

#[test]
fn a_pair_kept_that_cant_be_compared_is_warned_of() {
    let (file, other) = (thermal_png(), thermal_png());
    let compare = format!(r#"compare.open={{"path":{}}}"#, serde_json::to_string(&other).unwrap());
    let o = cli(&["run", &file, "--cmd", &compare, "--cmd", r#"compare.keep={"on":true}"#, "--cmd", "analysis.save"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // The file compared with an analysis of its own.
    let o = cli(&["run", &other, "--cmd", r#"measure.add={"items":[{"shape":"1,1","name":"Own"}]}"#, "--cmd", "analysis.save"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // Compared as kept, its analysis applied: nothing to warn of.
    let o = cli(&["inspect", &file]);
    assert!(o.status.success() && !String::from_utf8_lossy(&o.stderr).contains("warning"), "{}", String::from_utf8_lossy(&o.stderr));
    // Its analysis given by --analysis: the file compared still takes its own (refused here, so warned of).
    let given = dir().join(format!("given-{}.json", Path::new(&file).file_name().unwrap().to_string_lossy()));
    std::fs::copy(format!("{file}.planck.json"), &given).unwrap();
    std::fs::write(format!("{other}.planck.json"), "not json").unwrap();
    let o = cli(&["inspect", &file, "--analysis", given.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && err.contains("warning:") && err.contains("not applied"), "{err}");
    let _ = std::fs::remove_file(&given);
    // Its file gone: the export goes ahead, warned that the comparison is missing.
    std::fs::remove_file(&other).unwrap();
    let _ = std::fs::remove_file(format!("{other}.planck.json"));
    let o = cli(&["inspect", &file]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && err.starts_with("warning: the file kept to compare") && err.contains("not opened"), "{err}");
    let _ = std::fs::remove_file(format!("{file}.planck.json"));
}
