//! Integration tests for planck-thermogram. Every file is generated here; no real thermograms are used.

mod compare;
mod difference;
mod fixture;
mod formula;
mod histogram;
mod humidity;
mod radiometry;
mod region;
mod register;
mod sensors;
mod shapes;
mod size;
mod stitch;
mod threshold;
mod uncertainty;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::AtomicBool;

use fixture::{Bmt, Bmt881, Builder, Irb, Tool};
use planck_thermogram::Radiometry;
use planck_thermogram::align::{self, Geometry};
use planck_thermogram::compose::{self, Mode};
use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::palette::{self, RenderFormat, Scale};
use planck_thermogram::{Palette, SourceFormat, Thermogram, Unit, plain};

fn temp_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("planck-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn radiometric_jpeg_recovers_the_temperatures_it_was_made_from() {
    let b = Builder::gradient(32, 24, -10.0, 60.0);
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    assert_eq!(t.format, SourceFormat::RadiometricJpeg);
    assert!(t.is_radiometric());
    for (y, x) in [(0, 0), (12, 16), (23, 31)] {
        let want = b.celsius_at(x, y);
        let got = t.at(x, y).unwrap();
        // Raw values are whole numbers, so temperatures come back to within a raw step.
        assert!((got - want).abs() < 0.1, "({x},{y}): {got} vs {want}");
    }
}

#[test]
fn png_and_plain_raw_data_give_the_same_temperatures() {
    let b = Builder::gradient(20, 10, 0.0, 40.0);
    let plain = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let png = Thermogram::from_bytes(&Builder { raw_as_png: true, ..b }.jpeg()).unwrap();
    assert_eq!(plain.celsius(), png.celsius());
}

#[test]
fn bare_fff_and_jpeg_carry_the_same_data() {
    let b = Builder::gradient(16, 16, 5.0, 25.0);
    let fff = Thermogram::from_bytes(&b.fff()).unwrap();
    let jpeg = Thermogram::from_bytes(&b.jpeg()).unwrap();
    assert_eq!(fff.format, SourceFormat::Fff);
    assert_eq!(fff.celsius(), jpeg.celsius());
}

#[test]
fn app1_segments_are_joined_in_their_numbered_order() {
    let b = Builder { segment_len: 500, ..Builder::gradient(40, 30, 0.0, 30.0) };
    let in_order = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let shuffled = Thermogram::from_bytes(&Builder { reverse_segments: true, ..b }.jpeg()).unwrap();
    assert_eq!(in_order.celsius(), shuffled.celsius());
}

#[test]
fn lower_emissivity_reads_warm_objects_warmer() {
    let b = Builder::gradient(8, 8, 50.0, 60.0);
    let mut t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let before = t.at(4, 4).unwrap();
    let mut r = t.metadata.radiometry.unwrap();
    r.emissivity = 0.7;
    t.set_radiometry(r);
    let after = t.at(4, 4).unwrap();
    // Objects warmer than the reflected surroundings emit more than they reflect: a lower emissivity means
    // the same signal came from a hotter object.
    assert!(after > before, "{after} should exceed {before}");
}

#[test]
fn impossible_stored_emissivity_gives_no_temperatures_and_says_so() {
    let b = Builder { stored_emissivity: Some(1.5), ..Builder::gradient(8, 6, 0.0, 30.0) };
    let mut t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    assert!(t.stats().is_none());
    assert!(t.metadata.notes.iter().any(|n| n.starts_with("stored emissivity 1.5 ")), "{:?}", t.metadata.notes);
    let mut r = t.metadata.radiometry.unwrap();
    assert!(r.problem().is_some());
    t.set_radiometry(r);
    assert!(t.stats().is_none(), "reapplying the file's values does not bring temperatures back");
    // A window that lets nothing (or not a number) through is named too.
    for w in [0.0, -0.5, f64::NAN] {
        let bad = Radiometry { emissivity: 0.95, window_transmission: w, ..r };
        assert!(bad.problem().is_some_and(|p| p.starts_with("window transmission")), "{w}");
    }
    r.emissivity = 0.95;
    t.set_radiometry(r);
    let want = Thermogram::from_bytes(&Builder::gradient(8, 6, 0.0, 30.0).jpeg()).unwrap();
    assert!(t.celsius().iter().zip(want.celsius()).all(|(a, b)| (a - b).abs() < 1e-4));
}

#[test]
fn distance_and_humidity_increase_the_correction() {
    let b = Builder { realistic_atmosphere: true, ..Builder::gradient(8, 8, 80.0, 80.0) };
    let mut t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let near = t.at(1, 1).unwrap();
    let mut r = t.metadata.radiometry.unwrap();
    r.distance_m = 100.0;
    t.set_radiometry(r);
    let far = t.at(1, 1).unwrap();
    assert!(far > near, "absorbing air between camera and a hot object hides heat: {far} vs {near}");
}

#[test]
fn measurements_keep_shown_tools_and_prefix_bare_numbers() {
    let b = Builder {
        tools: vec![
            Tool { shown: true, kind: 1, params: vec![3, 4], label: "1".into() },
            Tool { shown: false, kind: 2, params: vec![0, 0, 8, 8], label: "1".into() },
            Tool { shown: true, kind: 2, params: vec![1, 1, 4, 3], label: "Box A".into() },
            // Control bytes in a stored label don't hide a bare number; other bytes still show as "?".
            Tool { shown: true, kind: 1, params: vec![5, 5], label: "2\t\r\n".into() },
            Tool { shown: true, kind: 1, params: vec![6, 6], label: "B\u{7f}ox\u{e9}".into() },
            Tool { shown: true, kind: 1, params: vec![7, 7], label: "1\t2".into() },
        ],
        ..Builder::gradient(8, 8, 0.0, 70.0)
    };
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let labels: Vec<String> = t.measurements.iter().map(Measurement::display_label).collect();
    assert_eq!(labels, ["Sp1", "Box A", "Sp2", "B?ox??", "1?2"]);
    let spot = t.measurements[0].read(&t).unwrap();
    assert_eq!(spot.mean, t.at(3, 4).unwrap());
    let area = t.measurements[1].read(&t).unwrap();
    assert!(area.min < area.mean && area.mean < area.max);
}

#[test]
fn new_measurement_names_skip_the_ones_in_use() {
    let spot = |label: &str| Measurement { label: label.into(), shape: Shape::Spot { x: 0.0, y: 0.0 }, parameters: None };
    let area = |label: &str| Measurement { label: label.into(), shape: Shape::Area { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, parameters: None };
    assert_eq!(measure::next_label(&[], "Sp"), "Sp1");
    assert_eq!(measure::next_label(&[spot("Sp1"), spot("Sp3")], "Sp"), "Sp2");
    assert_eq!(measure::next_label(&[spot("sp1"), spot("Sp2")], "Sp"), "Sp3");
    // Boxes count separately from spots.
    assert_eq!(measure::next_label(&[spot("Sp1"), area("Bx1")], "Bx"), "Bx2");
    // A name typed as a bare number is just that name: it doesn't take Sp1.
    assert_eq!(measure::next_label(&[spot("1")], "Sp"), "Sp1");
    // A file's bare number shows with the prefix, so it does.
    let from_file = |label: &str| Measurement {
        label: measure::file_label(label, &Shape::Spot { x: 0.0, y: 0.0 }),
        shape: Shape::Spot { x: 0.0, y: 0.0 },
        parameters: None,
    };
    assert_eq!(measure::next_label(&[from_file("1")], "Sp"), "Sp2");
    assert_eq!(from_file(" 7 ").display_label(), "Sp7");
    assert_eq!(from_file("").display_label(), "Sp");
    assert_eq!(from_file("Pipe").display_label(), "Pipe");
    // Hidden characters from a file don't make a number look like a name; in a name they show as `?`.
    assert_eq!(from_file("1\u{200B}").display_label(), "Sp1");
    assert_eq!(from_file("\t1\r\n").display_label(), "Sp1");
    assert_eq!(from_file("\t\r").display_label(), "Sp", "only control characters: empty");
    assert_eq!(from_file("1\t2").display_label(), "1?2");
    assert_eq!(from_file("Pi\u{202E}pe\n").display_label(), "Pi?pe?");
}

#[test]
fn a_measurement_can_be_renamed_to_any_free_name() {
    let spot = |label: &str| Measurement { label: label.into(), shape: Shape::Spot { x: 0.0, y: 0.0 }, parameters: None };
    let area = |label: &str| Measurement { label: label.into(), shape: Shape::Area { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, parameters: None };
    let ms = [spot("Sp1"), area("Bx1"), spot("Centre")];
    assert_eq!(measure::rename(&ms, 0, "  Pipe outlet "), Ok("Pipe outlet".to_owned()), "trimmed");
    assert_eq!(measure::rename(&ms, 0, "Wärme 1 °C"), Ok("Wärme 1 °C".to_owned()), "any letters");
    assert!(measure::rename(&ms, 2, "centre").is_ok(), "its own name, in other case");
    // Another one's shown name, ignoring case.
    for (i, taken) in [(0, "centre"), (0, "BX1"), (2, "sp1")] {
        assert!(measure::rename(&ms, i, taken).is_err(), "{taken:?}");
    }
    // A bare number is a name like any other, shown as typed.
    let renamed = measure::rename(&ms, 2, "1").unwrap();
    assert_eq!(Measurement { label: renamed, shape: Shape::Spot { x: 0.0, y: 0.0 }, parameters: None }.display_label(), "1");
    let longest = "x".repeat(measure::MAX_LABEL);
    assert!(measure::rename(&ms, 0, &longest).is_ok());
    for bad in [
        "",
        "   ",
        "a\nb",
        "tab\there",
        "x\u{202E}y",
        "zero\u{200B}width",
        "line\u{2028}break",
        "no\u{A0}break",
        "tag\u{E0041}",
        &format!("{longest}x"),
    ] {
        assert!(measure::rename(&ms, 0, bad).is_err(), "{bad:?}");
    }
    assert!(measure::rename(&ms, ms.len(), "New").is_err(), "no such measurement");
    // Found by shown name, ignoring case; a name two measurements show (as a file may store) finds neither.
    assert_eq!(measure::find(&ms, " CENTRE "), Ok(2));
    assert!(measure::find(&ms, "Sp2").is_err());
    let twice = [spot("Sp1"), area("Bx1"), spot("sp1")];
    let (shared, missing) = (measure::find(&twice, "Sp1").unwrap_err(), measure::find(&twice, "Sp2").unwrap_err());
    assert_ne!(shared, missing, "a shared name says so, not that there is none");
    assert_eq!(measure::find(&twice, "Bx1"), Ok(1));
}

#[test]
fn a_drawn_box_covers_both_corner_pixels_and_reads_exactly_those_pixels() {
    let t = Thermogram::from_bytes(&Builder::gradient(8, 6, 0.0, 10.0).jpeg()).unwrap();
    // Dragged up and to the left from inside pixel (5, 4) to inside pixel (2, 1).
    let shape = measure::box_between((5.7, 4.2), (2.1, 1.9), t.width(), t.height()).unwrap();
    assert_eq!(shape, measure::box_between((2.0, 1.0), (5.0, 4.0), t.width(), t.height()).unwrap(), "direction does not matter");
    let r = Measurement { label: "Bx1".into(), shape, parameters: None }.read(&t).unwrap();
    let inside: Vec<f32> = (1..=4).flat_map(|y| (2..=5).map(move |x| (x, y))).filter_map(|(x, y)| t.at(x, y)).collect();
    assert_eq!(inside.len(), 16);
    assert_eq!(r.min, inside.iter().copied().fold(f32::INFINITY, f32::min));
    assert_eq!(r.max, inside.iter().copied().fold(f32::NEG_INFINITY, f32::max));
    let mean = inside.iter().sum::<f32>() / inside.len() as f32;
    assert!((r.mean - mean).abs() < 1e-4, "{} vs {mean}", r.mean);
    // A click without movement is one pixel; points past the edges stop at the image.
    let one = measure::box_between((3.5, 3.5), (3.5, 3.5), 8, 6).unwrap();
    assert_eq!(Measurement { label: String::new(), shape: one, parameters: None }.read(&t).unwrap().mean, t.at(3, 3).unwrap());
    assert_eq!(measure::box_between((-5.0, -5.0), (100.0, 100.0), 8, 6), Some(Shape::Area { x: 0.0, y: 0.0, w: 8.0, h: 6.0 }));
    assert_eq!(measure::box_between((f32::NAN, 0.0), (1.0, 1.0), 8, 6), None);
    assert_eq!(measure::box_between((0.0, 0.0), (1.0, 1.0), 0, 6), None);
}

#[test]
fn a_moved_box_keeps_its_size_and_stays_on_the_image() {
    const IMAGE: [f32; 4] = [0.0, 0.0, 8.0, 6.0];
    let b = Shape::Area { x: 1.0, y: 1.0, w: 3.0, h: 2.0 };
    assert_eq!(b.moved_to(2.4, 2.6, IMAGE), Shape::Area { x: 2.0, y: 3.0, w: 3.0, h: 2.0 }, "snaps to whole pixels");
    assert_eq!(b.moved_to(50.0, -9.0, IMAGE), Shape::Area { x: 5.0, y: 0.0, w: 3.0, h: 2.0 }, "stops at the edges");
    assert_eq!(b.moved_to(f32::NAN, 1.0, IMAGE), Shape::Area { x: 0.0, y: 1.0, w: 3.0, h: 2.0 });
    // A box stored with a negative size (a file may) is the same box the right way round, and moves as one.
    let flipped = Shape::Area { x: 4.0, y: 3.0, w: -3.0, h: -2.0 };
    assert_eq!(flipped.normalized(), b);
    assert_eq!(flipped.moved_to(2.0, 3.0, IMAGE), Shape::Area { x: 2.0, y: 3.0, w: 3.0, h: 2.0 });
    // A box larger than the image (as a file may store) is kept whole at the top left.
    let big = Shape::Area { x: 0.0, y: 0.0, w: 20.0, h: 2.0 };
    assert_eq!(big.moved_to(3.0, 1.0, IMAGE), Shape::Area { x: 0.0, y: 1.0, w: 20.0, h: 2.0 });
}

#[test]
fn a_moved_box_stays_on_the_shown_part_of_the_image() {
    // Only part of the image is shown (e.g. the photo covers less): a move stops at the pixels touching it.
    let shown = [2.5, 1.0, 6.5, 5.0];
    let b = Shape::Area { x: 3.0, y: 2.0, w: 2.0, h: 2.0 };
    let Shape::Area { x, y, w, h } = b.moved_to(-10.0, 50.0, shown) else { panic!("still a box") };
    assert_eq!((w, h), (2.0, 2.0), "keeps its size");
    assert!(x <= shown[0] && x + w > shown[0], "touches the shown area's left edge: {x}");
    assert!(y < shown[3] && y + h >= shown[3], "touches the shown area's bottom edge: {y}");
    let Shape::Area { x, .. } = b.moved_to(50.0, 2.0, shown) else { panic!("still a box") };
    assert!(x < shown[2] && x + w >= shown[2], "touches the shown area's right edge: {x}");
    // An area ending just past a pixel boundary doesn't open that pixel to moves (corners and spots can't reach it).
    let Shape::Area { x, .. } = b.moved_to(50.0, 2.0, [2.5, 1.0, 6.004, 5.0]) else { panic!("still a box") };
    assert!(x + w <= 6.0, "stops at pixel 5: {x}");
    // Bounds a broken map could give never panic, and the box stays a box of the same size.
    for within in [[f32::NAN; 4], [5.0, 5.0, 1.0, 1.0], [f32::NEG_INFINITY, 0.0, f32::INFINITY, 6.0]] {
        assert!(matches!(b.moved_to(1.0, 1.0, within), Shape::Area { w: 2.0, h: 2.0, .. }), "{within:?}");
    }
}

#[test]
fn spots_and_boxes_parse_from_text() {
    assert_eq!(measure::parse_shape("3,4"), Ok(Shape::Spot { x: 3.0, y: 4.0 }));
    assert_eq!(measure::parse_shape(" 1, 2 ,5,6"), Ok(Shape::Area { x: 1.0, y: 2.0, w: 5.0, h: 6.0 }));
    for bad in ["", "1", "1,2,3", "1,2,0,4", "1,2,3,-4", "a,b", "1,2,NaN,3", "1,2,3,4,5"] {
        assert!(measure::parse_shape(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn measurements_outside_the_image_read_nothing_instead_of_failing() {
    let t = Thermogram::from_bytes(&Builder::gradient(8, 8, 0.0, 10.0).jpeg()).unwrap();
    for shape in [
        Shape::Spot { x: -3.0, y: 2.0 },
        Shape::Spot { x: 50.0, y: f32::NAN },
        Shape::Area { x: 20.0, y: 20.0, w: 5.0, h: 5.0 },
        Shape::Line { x1: -100.0, y1: -100.0, x2: -50.0, y2: -50.0 },
    ] {
        assert!(Measurement { label: String::new(), shape: shape.clone(), parameters: None }.read(&t).is_none(), "{shape:?}");
    }
}

#[test]
fn camera_palette_runs_from_cold_to_hot_colours() {
    let b = Builder::gradient(8, 8, 0.0, 10.0);
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let p = t.metadata.camera_palette.as_ref().unwrap();
    assert_eq!(p.name.as_deref(), Some("test ramp"));
    let lut = Palette::Camera.lut_for(&t);
    let brightness = |c: [u8; 3]| u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2]);
    assert!(brightness(lut[255]) > brightness(lut[0]));
    // A palette of a few colours keeps them at its ends and blends between them.
    let few = planck_thermogram::palette::CameraPalette { name: None, colors: vec![[0, 0, 0], [200, 100, 0], [255, 255, 255]] };
    let lut = few.lut();
    assert_eq!((lut[0], lut[255]), ([0, 0, 0], [255, 255, 255]));
    assert!(lut.windows(2).all(|w| w[1][0] >= w[0][0]), "no steps backwards");
    assert!(lut.iter().filter(|c| c[0] > 0 && c[0] < 200).count() > 100, "a gradient, not three bands");
    // Without a stored palette the camera choice still renders.
    let plain = Thermogram::new(2, 1, vec![0.0, 1.0], SourceFormat::Tiff).unwrap();
    assert_eq!(Palette::Camera.lut_for(&plain), Palette::Camera.lut());
}

#[test]
fn gps_signs_follow_the_hemisphere() {
    let t = Thermogram::from_bytes(&Builder { gps: Some((33.9, -151.2, 'S', 'W')), ..Builder::gradient(4, 4, 0.0, 1.0) }.jpeg()).unwrap();
    let g = t.metadata.gps.unwrap();
    assert!(g.latitude < 0.0 && g.longitude < 0.0);
    assert!(g.map_url().contains(&format!("{:.6}", g.latitude)));
    let none = Thermogram::from_bytes(&Builder { gps: Some((0.0, 0.0, 'N', 'E')), ..Builder::gradient(4, 4, 0.0, 1.0) }.jpeg()).unwrap();
    assert!(none.metadata.gps.is_none(), "0,0 is the no-fix value, not a place");
}

#[test]
fn pip_crop_end_is_inclusive_and_offsets_are_photo_pixels() {
    let pip = align::Pip { real_to_ir: 1.5, offset_x: 0, offset_y: 0, crop_x1: 0, crop_x2: 79, crop_y1: 0, crop_y2: 59 };
    let g = Geometry::from_pip(&pip, (80, 60), (240, 180)).unwrap();
    assert_eq!(g.crop, [0.0, 0.0, 80.0, 60.0]);
    // Centred: the thermal centre lands on the photo centre.
    let (cx, cy) = g.to_photo(40.0, 30.0);
    assert!((cx - 120.0).abs() < 1e-3 && (cy - 90.0).abs() < 1e-3);
    let moved = Geometry::from_pip(&align::Pip { offset_x: 7, offset_y: -3, ..pip }, (80, 60), (240, 180)).unwrap();
    let (mx, my) = moved.to_photo(40.0, 30.0);
    assert!((mx - cx - 7.0).abs() < 1e-3 && (my - cy + 3.0).abs() < 1e-3);
}

#[test]
fn alignment_fit_finds_a_parallax_shift_and_beats_the_stored_geometry() {
    let b = Builder::pattern_with_photo(96, 72, 2.0, (14.0, -9.0));
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let stored = Geometry::stored(&t).unwrap();
    let fit = align::fit(&t, stored, &AtomicBool::new(false)).unwrap();
    assert!(fit.is_improvement(), "{fit:?}");
    let dx = fit.geometry.offset_x - stored.offset_x;
    let dy = fit.geometry.offset_y - stored.offset_y;
    assert!((dx - 14.0).abs() <= 3.0 && (dy + 9.0).abs() <= 3.0, "found shift ({dx}, {dy})");
}

#[test]
fn alignment_fit_stops_when_cancelled() {
    let b = Builder::pattern_with_photo(64, 48, 2.0, (0.0, 0.0));
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let stored = Geometry::stored(&t).unwrap();
    assert!(align::fit(&t, stored, &AtomicBool::new(true)).is_err());
}

#[test]
fn alignment_refuses_geometries_that_would_need_huge_grids() {
    let b = Builder::pattern_with_photo(64, 48, 2.0, (0.0, 0.0));
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let tiny = Geometry { scale: 1e-4, ..Geometry::stored(&t).unwrap() };
    assert!(align::fit(&t, tiny, &AtomicBool::new(false)).is_err());
}

#[test]
fn alignment_finishes_quickly_on_hostile_geometry() {
    // A very wide thermal image on a photo that makes the search window huge (found by review: ran for minutes).
    let mut b = Builder::pattern_with_photo(64, 48, 2.0, (0.0, 0.0));
    b.width = 8192;
    b.height = 64;
    b.celsius = vec![20.0; 8192 * 64];
    b.real_to_ir = 0.06;
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let stored = Geometry::stored(&t).unwrap();
    let started = std::time::Instant::now();
    let _ = align::fit(&t, stored, &AtomicBool::new(false));
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "fit took {:?}", started.elapsed());
}

#[test]
fn alignment_works_for_wide_high_resolution_sensors() {
    // Wide sensors were refused by a fixed coarse level (found by review); the coarse level now adapts.
    let b = Builder::pattern_with_photo(1024, 96, 1.5, (9.0, -6.0));
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let stored = Geometry::stored(&t).unwrap();
    let fit = align::fit(&t, stored, &AtomicBool::new(false)).unwrap();
    assert!(fit.is_improvement(), "{fit:?}");
    let (dx, dy) = (fit.geometry.offset_x - stored.offset_x, fit.geometry.offset_y - stored.offset_y);
    assert!((dx - 9.0).abs() <= 3.0 && (dy + 6.0).abs() <= 3.0, "found shift ({dx}, {dy})");
}

#[test]
fn oversized_embedded_photos_are_refused_before_decoding() {
    // A PNG header claiming 20000×20000 pixels, without the pixels.
    let chunk = |kind: &[u8], data: &[u8]| {
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        let crc = !body.iter().fold(!0u32, |mut c, &b| {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            c
        });
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc.to_be_bytes());
        out
    };
    let mut ihdr = 20000u32.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&20000u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&chunk(b"IHDR", &ihdr));
    png.extend_from_slice(&chunk(b"IDAT", &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]));
    png.extend_from_slice(&chunk(b"IEND", &[]));
    let mut b = Builder::gradient(8, 8, 0.0, 1.0);
    b.photo_bytes = Some(png);
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    assert!(t.visible.is_none());
    assert!(t.metadata.notes.iter().any(|n| n.contains("too large")), "{:?}", t.metadata.notes);
}

#[test]
fn without_a_window_the_whole_distance_is_one_air_path() {
    let b = Builder { realistic_atmosphere: true, ..Builder::gradient(2, 2, 0.0, 1.0) };
    let mut r = b.radiometry();
    r.distance_m = 100.0;
    let tau = r.transmission(100.0);
    let (w_obj, w_refl, w_atm) = (r.raw_from_celsius(50.0), r.raw_from_celsius(r.reflected_c), r.raw_from_celsius(r.atmosphere_c));
    let textbook = r.emissivity * tau * w_obj + (1.0 - r.emissivity) * tau * w_refl + (1.0 - tau) * w_atm;
    assert!((r.converter().raw(50.0) - textbook).abs() < 1e-6 * textbook.abs());
}

#[test]
fn a_nearly_clear_window_reads_like_no_window() {
    let b = Builder { realistic_atmosphere: true, ..Builder::gradient(2, 2, 0.0, 1.0) };
    let mut r = b.radiometry();
    r.distance_m = 100.0;
    let clear = r.converter().celsius(9000.0);
    r.window_transmission = 0.999_999;
    let nearly = r.converter().celsius(9000.0);
    assert!((clear - nearly).abs() < 0.01, "{clear} vs {nearly}");
}

#[test]
fn probe_tells_thermograms_from_ordinary_images() {
    let write = |name: &str, bytes: &[u8]| {
        let p = temp_path(name);
        std::fs::write(&p, bytes).unwrap();
        p
    };
    let jpeg = Builder::gradient(4, 4, 0.0, 1.0).jpeg();
    let flir = write("probe-flir.jpg", &jpeg);
    // Fill bytes before a marker are legal and the reader accepts them.
    let mut padded = jpeg[..2].to_vec();
    padded.extend_from_slice(&[0xFF, 0xFF]);
    padded.extend_from_slice(&jpeg[2..]);
    let padded_path = write("probe-padded.jpg", &padded);
    assert!(Thermogram::open(&padded_path).is_ok());
    assert!(planck_thermogram::probe(&padded_path));
    let mut photo = Vec::new();
    image::RgbImage::new(8, 8).write_to(&mut std::io::Cursor::new(&mut photo), image::ImageFormat::Jpeg).unwrap();
    let photo = write("probe-photo.jpg", &photo);
    let mut rgb = Vec::new();
    image::RgbImage::new(4, 4).write_to(&mut std::io::Cursor::new(&mut rgb), image::ImageFormat::Png).unwrap();
    let rgb = write("probe-rgb.png", &rgb);
    let ck = temp_path("probe-ck.png");
    plain::write_png16(&Thermogram::new(2, 1, vec![1.0, 2.0], SourceFormat::Png16).unwrap(), &ck).unwrap();
    let irb = write("probe.irb", &Irb::ramp(4, 3).bytes());
    let bmt_bytes = Bmt::ramp(4, 3, 8000, 9000).bytes();
    let bmt = write("probe.bmt", &bmt_bytes);
    assert!(planck_thermogram::probe(&bmt));
    // A .bmt that only mentions the header, or whose sizes run past its end, is not offered for browsing.
    assert!(!planck_thermogram::probe(&write("probe-marker.bmt", &jpeg_then(b"<ToFo"))));
    assert!(!planck_thermogram::probe(&write("probe-cut.bmt", &bmt_bytes[..bmt_bytes.len() - 20])));
    // Only files named .bmt are searched for the container behind their JPEG preview.
    assert!(!planck_thermogram::probe(&write("probe-bmt.jpg", &bmt_bytes)));
    assert!(Thermogram::open(&temp_path("probe-bmt.jpg")).is_ok());
    assert!(planck_thermogram::probe(&flir));
    assert!(planck_thermogram::probe(&ck));
    assert!(planck_thermogram::probe(&irb));
    assert!(!planck_thermogram::probe(&photo));
    assert!(!planck_thermogram::probe(&rgb));
    assert!(!planck_thermogram::probe(&temp_path("does-not-exist.jpg")));
    assert!(!planck_thermogram::probe(&std::env::temp_dir()), "a directory");
    assert!(Thermogram::open(&std::env::temp_dir()).is_err());
}

#[cfg(unix)]
#[test]
fn same_file_sees_through_hard_links() {
    let a = temp_path("same-a.png");
    std::fs::write(&a, b"x").unwrap();
    let b = temp_path("same-b.png");
    let _ = std::fs::remove_file(&b);
    std::fs::hard_link(&a, &b).unwrap();
    assert!(planck_thermogram::same_file(&a, &b));
    assert!(!planck_thermogram::same_file(&a, &temp_path("same-missing.png")));
}

#[test]
fn overlay_maps_thermal_points_onto_the_photo_and_back() {
    let b = Builder::pattern_with_photo(64, 48, 2.0, (0.0, 0.0));
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let lut = Palette::Turbo.lut();
    let opts = compose::Options {
        mode: Mode::Overlay,
        lut: &lut,
        lo: 0.0,
        hi: 50.0,
        breaks: &[],
        below: None,
        above: None,
        isotherm: None,
        risk: None,
        edges: 0.0,
        geometry: Geometry::stored(&t),
        edge_plane: None,
        interpolate: true,
    };
    let c = compose::compose(&t, &opts).unwrap();
    let photo = t.visible.as_ref().unwrap();
    assert_eq!((c.width, c.height), (photo.width() as usize, photo.height() as usize));
    let map = c.thermal.unwrap();
    let (px, py) = map.to_picture(20.5, 10.5);
    let (tx, ty) = map.to_thermal(px, py).unwrap();
    assert!((tx - 20.5).abs() < 1e-3 && (ty - 10.5).abs() < 1e-3);
    assert!(map.to_thermal(-5.0, -5.0).is_none());
}

#[test]
fn edges_in_thermal_mode_upscale_and_change_the_picture() {
    let b = Builder::pattern_with_photo(64, 48, 2.0, (0.0, 0.0));
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let lut = Palette::WhiteHot.lut();
    let plane = align::edges(t.visible.as_ref().unwrap());
    let base = |edges| compose::Options {
        mode: Mode::Thermal,
        lut: &lut,
        lo: 0.0,
        hi: 50.0,
        breaks: &[],
        below: None,
        above: None,
        isotherm: None,
        risk: None,
        edges,
        geometry: Geometry::stored(&t),
        edge_plane: Some(&plane),
        interpolate: false,
    };
    let off = compose::compose(&t, &base(0.0)).unwrap();
    let on = compose::compose(&t, &base(1.0)).unwrap();
    assert_eq!((off.width, off.height), (64, 48));
    assert!(on.width > off.width && on.width <= off.width * compose::MAX_EDGE_UPSCALE);
    assert_eq!(on.thermal.unwrap().scale, (on.width / off.width) as f32);
}

#[test]
fn without_smoothing_each_thermal_pixel_is_a_block() {
    // A horizontal ramp, enlarged by edges in Thermal mode (edge strength 0 inside: no photo edges added).
    let b = Builder::pattern_with_photo(64, 48, 3.0, (0.0, 0.0));
    let camera = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let mut t = Thermogram::new(64, 48, (0..64 * 48).map(|i| (i % 64) as f32).collect(), SourceFormat::Tiff).unwrap();
    t.visible = camera.visible.clone();
    t.metadata = camera.metadata.clone();
    let lut = Palette::WhiteHot.lut();
    let flat = align::Plane { width: 1, height: 1, data: vec![0.0] };
    let opts = |interpolate| compose::Options {
        mode: Mode::Thermal,
        lut: &lut,
        lo: 0.0,
        hi: 63.0,
        breaks: &[],
        below: None,
        above: None,
        isotherm: None,
        risk: None,
        edges: 1.0,
        geometry: Geometry::stored(&t),
        edge_plane: Some(&flat),
        interpolate,
    };
    let row = |c: &compose::Composite| -> Vec<u8> { c.rgba.chunks(4).take(c.width).map(|p| p[0]).collect() };
    let blocks = compose::compose(&t, &opts(false)).unwrap();
    let smooth = compose::compose(&t, &opts(true)).unwrap();
    let f = blocks.width / 64;
    assert!(f > 1);
    let r = row(&blocks);
    // Within a block all output pixels are equal; smoothing makes them differ.
    assert!(r.chunks(f).skip(1).take(60).all(|b| b.iter().all(|&v| v == b[0])));
    let s = row(&smooth);
    assert!(s.chunks(f).skip(1).take(60).any(|b| b.iter().any(|&v| v != b[0])));
}

#[test]
fn tiff_and_png_exports_read_back_as_the_same_temperatures() {
    let t = Thermogram::new(3, 2, vec![-20.5, 0.0, 21.37, 100.0, f32::NAN, 37.0], SourceFormat::Tiff).unwrap();
    let tif = temp_path("roundtrip.tiff");
    plain::write_tiff(&t, &tif).unwrap();
    let back = Thermogram::open(&tif).unwrap();
    assert_eq!(back.celsius()[..4], t.celsius()[..4]);
    assert!(back.at(1, 1).is_none());

    let png = temp_path("roundtrip.png");
    plain::write_png16(&t, &png).unwrap();
    let back = Thermogram::open(&png).unwrap();
    assert_eq!(back.format, SourceFormat::Png16);
    for (a, b) in back.celsius().iter().zip(t.celsius()) {
        assert!(a.is_nan() && b.is_nan() || (a - b).abs() <= 0.006, "{a} vs {b}");
    }
}

#[test]
fn renders_save_as_png_and_jpeg_but_not_other_formats() {
    let t = Thermogram::new(4, 4, (0..16).map(|v| v as f32).collect(), SourceFormat::Tiff).unwrap();
    let rgba = planck_thermogram::palette::render(&t, Palette::Inferno, 0.0, 15.0);
    for name in ["r.png", "r.jpg", "r.jpeg"] {
        planck_thermogram::palette::save_rgba(4, 4, rgba.clone(), &temp_path(name)).unwrap();
        assert!(image::open(temp_path(name)).is_ok(), "{name}");
    }
    assert!(planck_thermogram::palette::save_rgba(4, 4, rgba, &temp_path("r.bmp")).is_err());
}

#[test]
fn units_convert_back_and_forth() {
    for u in Unit::ALL {
        for c in [-40.0f32, 0.0, 36.6, 500.0] {
            assert!((u.to_celsius(u.from_celsius(c)) - c).abs() < 1e-3, "{u:?} {c}");
        }
    }
    assert_eq!(Unit::Fahrenheit.from_celsius(-40.0), -40.0);
    // Readings that round to zero carry no sign.
    assert_eq!(Unit::Celsius.format(Some(-0.01)), Unit::Celsius.format(Some(0.01)));
    assert_eq!(Unit::Celsius.format(Some(-0.06)), "-0.1 °C");
}

#[test]
fn non_thermal_files_are_refused_with_an_error() {
    let mut photo = Vec::new();
    image::RgbImage::new(4, 4).write_to(&mut std::io::Cursor::new(&mut photo), image::ImageFormat::Jpeg).unwrap();
    assert!(matches!(Thermogram::from_bytes(&photo), Err(planck_thermogram::Error::NotThermal(_))));
    let mut rgb_png = Vec::new();
    image::RgbImage::new(4, 4).write_to(&mut std::io::Cursor::new(&mut rgb_png), image::ImageFormat::Png).unwrap();
    assert!(Thermogram::from_bytes(&rgb_png).is_err());
    assert!(Thermogram::from_bytes(b"hello").is_err());
    assert!(Thermogram::from_bytes(&[]).is_err());
}

#[test]
fn irb_temperatures_follow_the_calibration_table() {
    let irb = Irb::ramp(40, 3);
    let t = Thermogram::from_bytes(&irb.bytes()).unwrap();
    assert_eq!(t.format, SourceFormat::Irb);
    assert!(t.is_radiometric());
    assert_eq!((t.width(), t.height()), (40, 3));
    for x in 0..40 {
        let raw = t.raw_at(x, 1).unwrap();
        let want = irb.black_body_celsius(f64::from(raw));
        let got = f64::from(t.at(x, 1).unwrap());
        assert!((got - want).abs() < 1e-3, "x {x}: {got} vs {want}");
    }
    // At a table point the temperature is the table's.
    let mut at_points = irb.clone();
    at_points.raw = irb.table.iter().map(|&(r, _)| r as u16).collect();
    (at_points.width, at_points.height) = (5, 1);
    let t = Thermogram::from_bytes(&at_points.bytes()).unwrap();
    for (x, &(_, k)) in irb.table.iter().enumerate() {
        assert!((t.at(x, 0).unwrap() - (k - 273.15)).abs() < 1e-3);
    }
    assert_eq!(t.metadata.camera_model.as_deref(), Some("TEST CAMERA"));
    assert_eq!(t.metadata.camera_range_celsius, Some((-40.0, 100.0)));
}

#[test]
fn irb_interpolates_in_radiance_so_midpoints_lie_above_the_temperature_midpoint() {
    let mut irb = Irb::ramp(1, 1);
    let ((r0, k0), (r1, k1)) = (irb.table[2], irb.table[3]);
    irb.raw = vec![((r0 + r1) / 2.0) as u16];
    let t = Thermogram::from_bytes(&irb.bytes()).unwrap().at(0, 0).unwrap() + 273.15;
    // Radiance grows faster than temperature, so half the radiance step is reached above half the
    // temperature step; the bound below that comes from where the radiance is convex.
    assert!(t > (k0 + k1) / 2.0 && t < k1, "{t} between {k0} and {k1}");
    // A longer wavelength bends the radiance curve less, so its midpoint is closer to the linear one.
    let mut long = irb.clone();
    long.wavelength_um = 30.0;
    let t_long = Thermogram::from_bytes(&long.bytes()).unwrap().at(0, 0).unwrap() + 273.15;
    assert!(t_long < t && t_long > (k0 + k1) / 2.0);
}

#[test]
fn irb_emissivity_and_reflection_act_like_in_other_files() {
    let warm = Irb { emissivity: 1.0, ..Irb::ramp(40, 1) };
    let t1 = Thermogram::from_bytes(&warm.bytes()).unwrap();
    let t09 = Thermogram::from_bytes(&Irb { emissivity: 0.9, ..warm.clone() }.bytes()).unwrap();
    let refl = warm.reflected_k - 273.15;
    for x in 0..40 {
        let (a, b) = (t1.at(x, 0).unwrap(), t09.at(x, 0).unwrap());
        // Lower emissivity pushes readings away from the reflected temperature.
        if a > refl + 0.5 {
            assert!(b > a, "x {x}: {b} vs {a}");
        } else if a < refl - 0.5 {
            assert!(b < a, "x {x}: {b} vs {a}");
        }
    }
    // Emissivity edited later matches the file's own value.
    let mut edited = t1.clone();
    let mut r = edited.metadata.radiometry.unwrap();
    r.emissivity = 0.9;
    edited.set_radiometry(r);
    assert!(edited.celsius().iter().zip(t09.celsius()).all(|(a, b)| (a - b).abs() < 1e-4));
    // Without an atmosphere model the distance changes nothing.
    assert!(!r.models_atmosphere());
    let mut far = t1.clone();
    let mut r = far.metadata.radiometry.unwrap();
    r.distance_m = 1000.0;
    far.set_radiometry(r);
    assert_eq!(far.celsius(), t1.celsius());
    // Converting back gives the raw value.
    let conv = t09.metadata.radiometry.unwrap().converter();
    for x in [0, 13, 39] {
        let raw = f64::from(t09.raw_at(x, 0).unwrap());
        assert!((conv.raw(conv.celsius(raw)) - raw).abs() < 1e-6 * raw);
    }
}

#[test]
fn irb_files_that_cannot_be_read_say_why() {
    let compressed = Irb { compressed: true, ..Irb::ramp(4, 3) };
    assert!(matches!(Thermogram::from_bytes(&compressed.bytes()), Err(planck_thermogram::Error::Unsupported(_))));
    let full = Irb::ramp(4, 3).bytes();
    assert!(matches!(Thermogram::from_bytes(&full[..full.len() - 1]), Err(planck_thermogram::Error::Malformed(_))));
    // A table that does not rise gives no temperatures and a note, not wrong numbers.
    let mut flat = Irb::ramp(4, 3);
    flat.table[1].0 = flat.table[0].0;
    let t = Thermogram::from_bytes(&flat.bytes()).unwrap();
    assert!(t.stats().is_none());
    assert!(t.metadata.notes.iter().any(|n| n.contains("calibration")));
    // Fewer table points are fine.
    let mut short = Irb::ramp(4, 3);
    short.table.truncate(2);
    short.raw = vec![17000; 12];
    assert!(Thermogram::from_bytes(&short.bytes()).unwrap().stats().is_some());
}

#[test]
fn irb_pixels_outside_the_calibration_table_have_no_temperature() {
    let mut irb = Irb::ramp(4, 1);
    let (lo, hi) = (irb.table[0].0 as u16, irb.table[4].0 as u16);
    irb.raw = vec![lo - 1, lo, hi, hi + 1];
    let t = Thermogram::from_bytes(&irb.bytes()).unwrap();
    assert_eq!(t.at(0, 0), None);
    assert!(t.at(1, 0).is_some() && t.at(2, 0).is_some());
    assert_eq!(t.at(3, 0), None);
    assert!(t.metadata.notes.iter().any(|n| n.starts_with("2 pixels")), "{:?}", t.metadata.notes);
    // Inside the table, no such note.
    let inside = Thermogram::from_bytes(&Irb::ramp(4, 1).bytes()).unwrap();
    assert!(!inside.metadata.notes.iter().any(|n| n.contains("outside")));
}

#[test]
fn irb_files_with_unchecked_or_impossible_values_say_so() {
    let short_wave = Irb { wavelength_um: 4.5, ..Irb::ramp(4, 1) };
    let t = Thermogram::from_bytes(&short_wave.bytes()).unwrap();
    assert!(t.stats().is_some());
    assert!(t.metadata.notes.iter().any(|n| n.contains("4.5 µm")));
    for (emissivity, reflected_k, named) in [
        (0.0, 293.15, "emissivity"),
        (-1.0, 293.15, "emissivity"),
        (1.5, 293.15, "emissivity"),
        (f32::NAN, 293.15, "emissivity"),
        (0.9, -1.0, "reflected"),
        (0.9, 0.0, "reflected"),
        (0.9, f32::NAN, "reflected"),
    ] {
        let mut t = Thermogram::from_bytes(&Irb { emissivity, reflected_k, ..Irb::ramp(4, 1) }.bytes()).unwrap();
        assert!(t.stats().is_none(), "{emissivity} {reflected_k}");
        assert!(t.metadata.notes.iter().any(|n| n.starts_with(&format!("stored {named}"))), "{:?}", t.metadata.notes);
        // Applying the same values again does not bring temperatures back; correcting them does.
        let mut r = t.metadata.radiometry.unwrap();
        t.set_radiometry(r);
        assert!(t.stats().is_none(), "{emissivity} {reflected_k}");
        (r.emissivity, r.reflected_c) = (0.9, 20.0);
        t.set_radiometry(r);
        assert!(t.stats().is_some(), "{emissivity} {reflected_k}");
    }
    // At the limits: emissivity 1 and a reflected temperature just above absolute zero are possible.
    assert!(Thermogram::from_bytes(&Irb { emissivity: 1.0, reflected_k: 0.01, ..Irb::ramp(4, 1) }.bytes()).unwrap().stats().is_some());
    // The air temperature does not matter without an atmosphere model, even when it is not a number.
    let good = Irb::ramp(4, 1).bytes();
    let mut bytes = good.clone();
    let air = 64 + 2 * 32 + 40;
    bytes[air..air + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert_eq!(Thermogram::from_bytes(&bytes).unwrap().celsius(), Thermogram::from_bytes(&good).unwrap().celsius());
}

#[test]
fn bmt_values_span_the_documented_range_linearly() {
    let mut b = Bmt::ramp(5, 1, 0, 0);
    b.raw = vec![0, 65535, 10000, 20000, 30000];
    let t = Thermogram::from_bytes(&b.bytes()).unwrap();
    assert_eq!(t.format, SourceFormat::Bmt);
    assert!(!t.is_radiometric(), "the camera already applied its parameters");
    assert!((t.at(0, 0).unwrap() + 101.0).abs() < 1e-3);
    assert!((t.at(1, 0).unwrap() - 1001.0).abs() < 1e-3);
    // Equal steps in value are equal steps in temperature.
    let (a, m, c) = (t.at(2, 0).unwrap(), t.at(3, 0).unwrap(), t.at(4, 0).unwrap());
    assert!(((m - a) - (c - m)).abs() < 1e-3 && m > a);
    assert!(t.metadata.notes.iter().any(|n| n.contains("cannot recompute")));
}

#[test]
fn bmt_reads_the_same_in_both_byte_orders_with_photo_palette_and_tools() {
    let little = Bmt { photo: Some(image::RgbImage::from_pixel(32, 24, image::Rgb([200, 30, 30]))), ..Bmt::ramp(8, 6, 8000, 9000) };
    let big = Bmt { big_endian: true, ..little.clone() };
    let (l, b) = (Thermogram::from_bytes(&little.bytes()).unwrap(), Thermogram::from_bytes(&big.bytes()).unwrap());
    assert_eq!(l.celsius(), b.celsius());
    for t in [&l, &b] {
        assert_eq!((t.width(), t.height()), (8, 6));
        assert_eq!(t.metadata.camera_model.as_deref(), Some("Test camera"));
        assert_eq!(t.metadata.camera_serial.as_deref(), Some("4242"));
        let (lo, hi) = t.metadata.camera_range_celsius.unwrap();
        assert!((lo + 30.0).abs() < 1e-3 && (hi - 100.0).abs() < 1e-3);
        let p = t.metadata.camera_palette.as_ref().unwrap();
        assert_eq!((p.name.as_deref(), p.colors.len()), (Some("Test colours"), 3));
        assert_eq!(t.visible.as_ref().map(|p| p.dimensions()), Some((32, 24)));
        // The shown hot spot and box are kept, the hidden laser spot is not; the hot spot reads the maximum.
        let labels: Vec<&str> = t.measurements.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, ["Hot spot", "Centre box"]);
        assert_eq!(t.measurements[0].read(t).unwrap().max, t.stats().unwrap().max);
    }
}

#[test]
fn bmt_changed_later_in_pc_software_names_the_camera_settings_and_says_what_changed() {
    let camera = Thermogram::from_bytes(&Bmt::ramp(4, 3, 8000, 9000).bytes()).unwrap();
    let later = Thermogram::from_bytes(&Bmt { changed_later: Some((0.6, 273.15)), ..Bmt::ramp(4, 3, 8000, 9000) }.bytes()).unwrap();
    // Same image, same camera note; only the later file says what was changed.
    assert_eq!(camera.celsius(), later.celsius());
    let first = |t: &Thermogram| t.metadata.notes.iter().find(|n| n.starts_with("temperatures as the camera")).cloned();
    assert_eq!(first(&camera), first(&later));
    assert!(first(&later).is_some_and(|n| n.contains("emissivity 0.90") && n.contains("reflected temperature 20.0")));
    assert!(!camera.metadata.notes.iter().any(|n| n.contains("saved again")), "{:?}", camera.metadata.notes);
    assert!(
        later.metadata.notes.iter().any(|n| n.contains("saved again by the PC software with emissivity 0.60, reflected temperature 0.0 °C")),
        "{:?}",
        later.metadata.notes
    );
    // Saved again with the camera's own values (e.g. only air temperature changed): still said, nothing named.
    let same = Thermogram::from_bytes(&Bmt { changed_later: Some((0.9, 293.15)), ..Bmt::ramp(4, 3, 8000, 9000) }.bytes()).unwrap();
    assert!(same.metadata.notes.iter().any(|n| n.starts_with("the file was saved again by the PC software;")), "{:?}", same.metadata.notes);
    // A change too small to show is not named.
    let tiny = Thermogram::from_bytes(&Bmt { changed_later: Some((0.902, 293.16)), ..Bmt::ramp(4, 3, 8000, 9000) }.bytes()).unwrap();
    assert!(!tiny.metadata.notes.iter().any(|n| n.contains("software with")), "{:?}", tiny.metadata.notes);
}

#[test]
fn testo_883_files_get_the_photo_alignment_fitted_for_that_camera() {
    // A quarter of the 883's 2592 × 1944 photo: the offsets (31, 42) scale with it.
    let photo = image::RgbImage::from_pixel(648, 486, image::Rgb([90, 90, 90]));
    let b = Bmt { device_name: "testo 883".to_owned(), fov: Some(30), photo: Some(photo.clone()), ..Bmt::ramp(32, 24, 8000, 9000) };
    let t = Thermogram::from_bytes(&b.bytes()).unwrap();
    let pip = t.metadata.pip.expect("an alignment for the testo 883");
    assert!((pip.real_to_ir - 1.94).abs() < 0.005, "{pip:?}");
    assert_eq!((pip.offset_x, pip.offset_y), (8, 11));
    let g = Geometry::stored(&t).unwrap();
    // The thermal image is 1/1.94 of the photo wide, its centre right of and below the photo's, and shown whole.
    assert!((g.scale * 32.0 - 648.0 / pip.real_to_ir).abs() < 0.01);
    let (cx, cy) = g.to_photo(16.0, 12.0);
    assert!((cx - 332.0).abs() < 0.01 && (cy - 254.0).abs() < 0.01, "{cx} {cy}");
    assert_eq!(g.crop, [0.0, 0.0, 32.0, 24.0]);
    assert!(t.metadata.notes.iter().any(|n| n.contains("stores no photo alignment")), "{:?}", t.metadata.notes);
    // A narrower lens sees less of the photo: the ratio follows the tangent of half the field of view.
    let tele = Thermogram::from_bytes(&Bmt { fov: Some(12), ..b.clone() }.bytes()).unwrap();
    let r = tele.metadata.pip.unwrap().real_to_ir;
    assert!((r - pip.real_to_ir * 15f32.to_radians().tan() / 6f32.to_radians().tan()).abs() < 1e-3, "{r}");
    // An image wider than a stored crop could name is still shown whole.
    let wide = Thermogram::from_bytes(
        &Bmt { width: 40_000, height: 2, raw: vec![8000; 40_000 * 2], photo: Some(image::RgbImage::new(64, 48)), ..b.clone() }.bytes(),
    )
    .unwrap();
    assert_eq!(Geometry::stored(&wide).unwrap().crop, [0.0, 0.0, 40_000.0, 2.0]);
    // On the full-size photo the offsets are the fitted ones, unscaled.
    let full = Thermogram::from_bytes(&Bmt { photo: Some(image::RgbImage::new(2592, 1944)), ..b.clone() }.bytes()).unwrap();
    let p = full.metadata.pip.unwrap();
    assert_eq!((p.offset_x, p.offset_y), (31, 42));
    assert!((p.real_to_ir - pip.real_to_ir).abs() < 1e-6, "the ratio doesn't depend on the photo's size");
    // Nothing is assumed for another camera, an unknown lens, a photo of another shape or no photo.
    for other in [
        Bmt { device_name: "testo 872".to_owned(), ..b.clone() },
        Bmt { fov: None, ..b.clone() },
        Bmt { fov: Some(150), ..b.clone() },
        Bmt { photo: Some(image::RgbImage::new(640, 360)), ..b.clone() },
        Bmt { photo: None, ..b.clone() },
    ] {
        let t = Thermogram::from_bytes(&other.bytes()).unwrap();
        assert!(t.metadata.pip.is_none() && Geometry::stored(&t).is_none());
        assert!(!t.metadata.notes.iter().any(|n| n.contains("photo alignment")), "{:?}", t.metadata.notes);
    }
}

#[test]
fn bmt_metadata_is_kept_to_a_displayable_size() {
    let long = Bmt { device_name: "M".repeat(10_000), colors: 5_000, ..Bmt::ramp(4, 3, 8000, 9000) };
    let t = Thermogram::from_bytes(&long.bytes()).unwrap();
    assert!(t.metadata.camera_model.as_ref().is_some_and(|m| m.len() <= 64));
    assert!(t.metadata.camera_palette.is_none());
    assert!(t.metadata.notes.iter().any(|n| n.contains("palette")), "{:?}", t.metadata.notes);
    // Real sizes are kept whole.
    let real = Thermogram::from_bytes(&Bmt { colors: 120, ..Bmt::ramp(4, 3, 8000, 9000) }.bytes()).unwrap();
    assert_eq!(real.metadata.camera_palette.map(|p| p.colors.len()), Some(120));
    assert_eq!(real.metadata.camera_model.as_deref(), Some("Test camera"));
}

#[test]
fn bmt_with_a_broken_photo_field_opens_and_says_the_photo_is_missing() {
    let photo = Some(image::RgbImage::new(16, 12));
    let good = Thermogram::from_bytes(&Bmt { photo: photo.clone(), ..Bmt::ramp(4, 3, 8000, 9000) }.bytes()).unwrap();
    let bad = Thermogram::from_bytes(&Bmt { photo, broken_photo: true, ..Bmt::ramp(4, 3, 8000, 9000) }.bytes()).unwrap();
    assert!(good.visible.is_some() && bad.visible.is_none());
    assert_eq!(good.celsius(), bad.celsius());
    assert!(bad.metadata.notes.iter().any(|n| n.starts_with("visible photo not shown")), "{:?}", bad.metadata.notes);
    assert!(!good.metadata.notes.iter().any(|n| n.starts_with("visible photo")));
}

#[test]
fn bmt_files_that_cannot_be_read_say_why() {
    let full = Bmt::ramp(4, 3, 8000, 9000).bytes();
    // Cut inside the data block.
    assert!(matches!(Thermogram::from_bytes(&full[..full.len() - 40]), Err(planck_thermogram::Error::Malformed(_))));
    let other_depth = Bmt { depth: 5, ..Bmt::ramp(4, 3, 8000, 9000) };
    assert!(matches!(Thermogram::from_bytes(&other_depth.bytes()), Err(planck_thermogram::Error::Unsupported(_))));
    // A thermal matrix larger than its field.
    let mut short = Bmt::ramp(4, 3, 8000, 9000);
    short.raw.truncate(5);
    assert!(Thermogram::from_bytes(&short.bytes()).is_err());
}

/// A plain JPEG followed by `tail`.
fn jpeg_then(tail: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbImage::new(4, 3).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).unwrap();
    out.extend_from_slice(tail);
    out
}

/// A BMT container around `schema` with an empty data block.
fn bmt_with_schema(schema: &str) -> Vec<u8> {
    let head = format!("<ToFo version=\"1.0.1\"><xml size=\"{}\"/><data size=\"0\" endianness=\"little\"/></ToFo>", schema.len());
    jpeg_then(&[head.as_bytes(), schema.as_bytes(), b"\n"].concat())
}

#[test]
fn bmt_schemas_built_to_exhaust_memory_are_refused_or_cheap() {
    use planck_thermogram::Error;
    // Names longer than any real one.
    let long = format!("<group name=\"R\"><group name=\"{}\"><item name=\"a\" type=\"bool\" size=\"0\"/></group></group>", "A".repeat(300));
    assert!(matches!(Thermogram::from_bytes(&bmt_with_schema(&long)), Err(Error::Unsupported(_))));
    // More fields than any real schema.
    let many = format!("<group name=\"R\">{}</group>", "<item name=\"a\" type=\"bool\" size=\"0\"/>".repeat(10_001));
    assert!(matches!(Thermogram::from_bytes(&bmt_with_schema(&many)), Err(Error::Unsupported(_))));
    // Just inside every limit: deep long names over thousands of fields read quickly and say what is missing.
    let deep: String = (0..31).map(|_| format!("<group name=\"{}\">", "B".repeat(256))).collect();
    let items = "<item name=\"a\" type=\"bool\" size=\"0\"/>".repeat(9_999);
    let near = format!("<group name=\"R\">{deep}{items}{}</group>", "</group>".repeat(31));
    let started = std::time::Instant::now();
    assert!(matches!(Thermogram::from_bytes(&bmt_with_schema(&near)), Err(Error::NotThermal(_))));
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
}

#[test]
fn ordinary_jpegs_mentioning_the_bmt_header_are_not_thermal() {
    use planck_thermogram::Error;
    for tail in [&b"<ToFo"[..], b"<ToFo version=\"1\"></ToFo>", b"<ToFo><xml size=\"x\"/></ToFo>"] {
        assert!(matches!(Thermogram::from_bytes(&jpeg_then(tail)), Err(Error::NotThermal(_))), "{}", String::from_utf8_lossy(tail));
    }
}

/// Truncations and bit flips of a valid file must give errors or thermograms, never panics.
#[test]
fn hostile_input_sweep_never_panics() {
    let mut inputs = vec![
        Builder::gradient(12, 9, 0.0, 30.0).jpeg(),
        // With measurement tools, so the sweep reaches their records and labels.
        Builder {
            tools: vec![
                Tool { shown: true, kind: 1, params: vec![3, 4], label: "1\t".into() },
                Tool { shown: true, kind: 2, params: vec![1, 1, 4, 3], label: "Box A".into() },
                Tool { shown: true, kind: 4, params: vec![0, 0, 8, 6], label: String::new() },
            ],
            ..Builder::gradient(12, 9, 0.0, 30.0)
        }
        .jpeg(),
        Builder { raw_as_png: true, ..Builder::gradient(12, 9, 0.0, 30.0) }.fff(),
        Builder::pattern_with_photo(32, 24, 2.0, (3.0, 1.0)).jpeg(),
        Irb::ramp(12, 9).bytes(),
        Bmt { photo: Some(image::RgbImage::new(16, 12)), ..Bmt::ramp(12, 9, 8000, 9000) }.bytes(),
        Bmt881 { photo: Some((16, 12, false)), ..Bmt881::ramp(12, 9, -5.0, 1.0) }.bytes(),
    ];
    let mut tiff = Vec::new();
    {
        let mut enc = tiff::encoder::TiffEncoder::new(std::io::Cursor::new(&mut tiff)).unwrap();
        enc.write_image::<tiff::encoder::colortype::Gray32Float>(3, 2, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
    }
    inputs.push(tiff);
    // A panorama's TIFF, with its record of frames.
    let mut t = Thermogram::new(4, 2, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, f32::NAN], SourceFormat::Tiff).unwrap();
    t.metadata.field_of_view_deg = Some(30.0);
    inputs.push(
        plain::panorama_tiff_bytes(&t, "planck panorama\nframes: 2\ndegrees per pixel: 0.5\nframe: a%C3%A4.bmt\tsha256 x\nframe: b\nleft out: c%\n")
            .unwrap(),
    );
    // A whole panorama record, with its second page naming each pixel's frame (which the sweep's changes reach).
    let mut pano = Vec::new();
    {
        use tiff::encoder::{TiffEncoder, colortype};
        let mut enc = TiffEncoder::new(std::io::Cursor::new(&mut pano)).unwrap();
        let mut image = enc.new_image::<colortype::Gray32Float>(4, 2).unwrap();
        image
            .encoder()
            .write_tag(tiff::tags::Tag::ImageDescription, "planck panorama\nframes: 2\nspan: 40 x 20 degrees\nframe: a\nframe: b\n")
            .unwrap();
        image.write_data(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, f32::NAN]).unwrap();
        let mut page = enc.new_image::<colortype::Gray8>(4, 2).unwrap();
        page.encoder().write_tag(tiff::tags::Tag::ImageDescription, "planck panorama frames").unwrap();
        page.write_data(&[0, 0, 1, 1, 0, 1, 1, 255]).unwrap();
    }
    assert!(Thermogram::from_bytes(&pano).unwrap().panorama_frames().is_some(), "the sweep starts from frames read");
    inputs.push(pano);
    // Emissivity images: an 8-bit PNG and a CSV (the TIFF above too).
    let mut png = Vec::new();
    image::GrayImage::from_fn(3, 2, |x, _| image::Luma([100 + x as u8]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    inputs.push(png);
    inputs.push(b"0.5;0.6;NaN\n0.7;0;0.9\n".to_vec());
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for input in &inputs {
        let mut cases: Vec<Vec<u8>> = (0..input.len()).step_by((input.len() / 97).max(1)).map(|n| input[..n].to_vec()).collect();
        for _ in 0..300 {
            let mut v = input.clone();
            for _ in 0..1 + next() % 4 {
                let i = (next() as usize) % v.len();
                v[i] ^= 1 << (next() % 8);
            }
            cases.push(v);
        }
        for case in cases {
            let result = catch_unwind(AssertUnwindSafe(|| {
                let _ = planck_thermogram::emissivity::read(&case, "e", (3, 2));
                let _ = planck_thermogram::emissivity::read(&case, "e.csv", (3, 2));
                let _ = planck_thermogram::probe_bytes("x.bmt", &case);
                let _ = planck_thermogram::is_camera_file(std::io::Cursor::new(&case), case.len() as u64);
                if let Ok(t) = Thermogram::from_bytes(&case) {
                    let _ = t.stats();
                    for m in &t.measurements {
                        let _ = m.read(&t);
                    }
                    if let Some(g) = Geometry::stored(&t) {
                        let lut = Palette::Camera.lut_for(&t);
                        let opts = compose::Options {
                            mode: Mode::Overlay,
                            lut: &lut,
                            lo: 0.0,
                            hi: 1.0,
                            breaks: &[],
                            below: None,
                            above: None,
                            isotherm: None,
                            risk: None,
                            edges: 0.5,
                            geometry: Some(g),
                            edge_plane: None,
                            interpolate: true,
                        };
                        let _ = compose::compose(&t, &opts);
                    }
                }
            }));
            assert!(result.is_ok(), "panic on a {}-byte input", case.len());
        }
    }
}

#[test]
fn a_profile_walks_every_pixel_along_its_path() {
    // Warming by 1 °C a column and 100 °C a row, so each sample's pixel shows in its value.
    let t = Thermogram::new(20, 10, (0..200).map(|i| (i % 20) as f32 + 100.0 * (i / 20) as f32).collect(), SourceFormat::Tiff).unwrap();
    let path = [(0.5, 0.5), (15.5, 5.5), (15.5, 9.5)];
    let s = measure::profile(&t, &path);
    // One sample at the start, then one per pixel step of each segment (the larger extent): 15, then 4.
    assert_eq!(s.len(), 1 + 15 + 4);
    assert!(s.windows(2).all(|w| w[1].distance > w[0].distance), "distances grow");
    let end = s.last().unwrap();
    assert!((end.distance - measure::path_length(&path)).abs() < 1e-3);
    assert_eq!((end.x, end.y), (15.5, 9.5));
    for p in &s {
        assert_eq!(p.celsius, t.at(p.x as usize, p.y as usize), "the pixel under {p:?}");
    }
    // Columns step by one along the first segment: no pixel is skipped.
    assert!(s[..16].windows(2).all(|w| (w[1].x.floor() - w[0].x.floor()) == 1.0));
    // A line's reading is its profile's.
    let line = Measurement { label: "L".into(), shape: measure::path_shape(path[..2].to_vec()).unwrap(), parameters: None };
    let r = line.read(&t).unwrap();
    let values: Vec<f32> = measure::profile(&t, &path[..2]).iter().filter_map(|p| p.celsius).collect();
    assert_eq!(r.max, values.iter().copied().fold(f32::MIN, f32::max));
    assert_eq!(r.min, values.iter().copied().fold(f32::MAX, f32::min));
    // Off the image there is no temperature; hostile paths give nothing.
    let off = measure::profile(&t, &[(18.5, 0.5), (25.5, 0.5)]);
    assert!(off.first().unwrap().celsius.is_some() && off.last().unwrap().celsius.is_none());
    assert!(measure::profile(&t, &[]).is_empty());
    assert!(measure::profile(&t, &[(0.0, 0.0), (f32::NAN, 1.0)]).is_empty());
    assert!(measure::profile(&t, &[(0.0, 0.0), (1e30, 0.0)]).len() <= measure::MAX_SAMPLES);
}

#[test]
fn points_make_a_line_or_a_polyline() {
    assert!(matches!(measure::path_shape(vec![(0.0, 0.0), (1.0, 1.0)]), Ok(Shape::Line { .. })));
    assert!(matches!(measure::path_shape(vec![(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)]), Ok(Shape::Polyline { .. })));
    assert!(measure::path_shape(vec![(0.0, 0.0)]).is_err());
    assert!(measure::path_shape(vec![(0.0, 0.0); measure::MAX_POINTS + 1]).is_err());
    assert_eq!(measure::parse_shape("1,2;3,4;5,6").unwrap(), Shape::Polyline { points: vec![(1.0, 2.0), (3.0, 4.0), (5.0, 6.0)] });
    assert_eq!(measure::parse_shape("1,2;3,4").unwrap(), Shape::Line { x1: 1.0, y1: 2.0, x2: 3.0, y2: 4.0 });
    assert!(measure::parse_shape("1,2;3,4,5,6").is_err());
}

#[test]
fn a_moved_polyline_keeps_its_shape_and_stays_on_the_image() {
    const IMAGE: [f32; 4] = [0.0, 0.0, 8.0, 6.0];
    let p = Shape::Polyline { points: vec![(1.0, 1.0), (3.0, 2.0), (2.0, 4.0)] };
    let offsets = |s: &Shape| {
        let path = s.path().unwrap();
        let (fx, fy) = path[0];
        path.iter().map(|(x, y)| (x - fx, y - fy)).collect::<Vec<_>>()
    };
    for (x, y) in [(2.0, 1.5), (50.0, -9.0), (-50.0, 50.0), (f32::NAN, 1.0)] {
        let m = p.moved_within(x, y, IMAGE);
        assert_eq!(offsets(&m), offsets(&p), "same shape after a move to {x}, {y}");
        assert!(m.path().unwrap().iter().all(|&(x, y)| (0.0..8.0).contains(&x) && (0.0..6.0).contains(&y)), "{m:?}");
    }
    assert_eq!(p.moved_within(2.0, 1.5, IMAGE).path().unwrap()[0], (2.0, 1.5), "moves freely where it fits");
    let line = Shape::Line { x1: 0.0, y1: 0.0, x2: 4.0, y2: 0.0 };
    // moved_to keeps going where it's told, as it always has; moved_within stops at the edge.
    assert_eq!(line.moved_to(6.0, 2.0, IMAGE), Shape::Line { x1: 6.0, y1: 2.0, x2: 10.0, y2: 2.0 });
    let Shape::Line { x1, x2, .. } = line.moved_within(6.0, 2.0, IMAGE) else { panic!("a line") };
    assert!(x2 < 8.0 && 8.0 - x2 < 0.02 && (x2 - x1 - 4.0).abs() < 1e-4, "stops at the right edge: {x1}..{x2}");
}

#[test]
fn a_profile_says_whether_it_reaches_the_end_of_its_path() {
    let t = Thermogram::new(2, 1, vec![1.0, 2.0], SourceFormat::Tiff).unwrap();
    // Steps of exactly one pixel: the count needed is known, around the cap on both sides.
    let zigzag = |n: usize| (0..n).map(|i| ((i % 2) as f32, 0.0)).collect::<Vec<_>>();
    for points in [measure::MAX_SAMPLES - 1, measure::MAX_SAMPLES, measure::MAX_SAMPLES + 1] {
        let path = zigzag(points);
        let s = measure::profile(&t, &path);
        assert_eq!(measure::samples_needed(&path), points);
        assert_eq!(measure::profile_complete(&path), s.len() == points, "{points} points");
        assert_eq!(measure::profile_complete(&path), points <= measure::MAX_SAMPLES);
    }
    // Short of the end by less than half a pixel still counts as short.
    let mut path = zigzag(measure::MAX_SAMPLES);
    path.push((1.4, 0.0));
    let s = measure::profile(&t, &path);
    assert!(!measure::profile_complete(&path));
    assert!(measure::path_length(&path) - s.last().unwrap().distance < 0.5);
    assert!(measure::profile_complete(&[(0.0, 0.0), (1.0, 0.0)]) && measure::profile_complete(&[]));
}

#[test]
fn the_rainbow_runs_from_dark_blue_through_green_yellow_and_red_to_pale() {
    let p = Palette::Rainbow;
    assert_eq!(Palette::parse("rainbow"), Some(p));
    let c = |t: f32| p.color(t).map(f32::from);
    let light = |t: f32| c(t).iter().sum::<f32>() / 3.0;
    // Cold: dark and blue; hot: pale.
    let [r, g, b] = c(0.0);
    assert!(b > r && b > g && light(0.0) < 80.0, "{:?}", c(0.0));
    assert!(c(1.0).iter().all(|v| *v > 190.0), "{:?}", c(1.0));
    // Where each hue is strongest, in order from cold to hot.
    let first = |pick: &dyn Fn([f32; 3]) -> bool| (0..=100).map(|i| i as f32 / 100.0).find(|t| pick(c(*t))).unwrap();
    let green = first(&|[r, g, b]| g > r + 20.0 && g > b + 20.0);
    let yellow = first(&|[r, g, b]| r > 180.0 && g > 180.0 && b < 80.0);
    let red = first(&|[r, g, _]| r > 200.0 && g < 90.0);
    assert!(green < yellow && yellow < red && red < 0.9, "{green} {yellow} {red}");
    // Smooth: no jump between neighbouring colours of the table.
    let lut = p.lut();
    assert!(lut.windows(2).all(|w| w[0].iter().zip(&w[1]).all(|(a, b)| a.abs_diff(*b) <= 12)));
}

#[test]
fn a_thumbnail_keeps_the_shape_never_grows_and_spans_the_palette() {
    // Warming from left to right: the left edge is the palette's coldest colour, the right its hottest.
    let (w, h) = (300, 100);
    let t = Thermogram::new(w, h, (0..w * h).map(|i| (i % w) as f32 / 10.0).collect(), SourceFormat::Tiff).unwrap();
    let (tw, th, rgba) = planck_thermogram::palette::thumbnail(&t, Palette::Rainbow, 120, 90).unwrap();
    assert_eq!((tw, th), (120, 40));
    assert_eq!(rgba.len(), tw * th * 4);
    let px = |x: usize| <[u8; 3]>::try_from(&rgba[x * 4..x * 4 + 3]).unwrap();
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= 4);
    assert!(near(px(0), Palette::Rainbow.color(0.0)) && near(px(tw - 1), Palette::Rainbow.color(1.0)));
    // A small image keeps its size; one without temperatures has no thumbnail.
    let small = Thermogram::new(4, 3, vec![1.0; 12], SourceFormat::Tiff).unwrap();
    assert_eq!(planck_thermogram::palette::thumbnail(&small, Palette::HotMetal, 120, 90).map(|(w, h, _)| (w, h)), Some((4, 3)));
    let empty = Thermogram::new(4, 3, vec![f32::NAN; 12], SourceFormat::Tiff).unwrap();
    assert!(planck_thermogram::palette::thumbnail(&empty, Palette::HotMetal, 120, 90).is_none());
}

#[test]
fn a_thumbnail_of_a_very_long_image_and_of_gaps() {
    // One column 2 million pixels tall: shrunk to the box's height, one pixel wide.
    let n = 2_000_000;
    let tall = Thermogram::new(1, n, (0..n).map(|i| i as f32).collect(), SourceFormat::Tiff).unwrap();
    let (w, h, rgba) = planck_thermogram::palette::thumbnail(&tall, Palette::HotMetal, 120, 90).unwrap();
    assert_eq!((w, h, rgba.len()), (1, 90, 360));
    // Pixels without a temperature don't darken the others: a block with some is the colour of their mean.
    let mut c = vec![10.0f32; 16];
    c[0] = f32::NAN;
    c[15] = 20.0;
    let t = Thermogram::new(4, 4, c, SourceFormat::Tiff).unwrap();
    let (_, _, small) = planck_thermogram::palette::thumbnail(&t, Palette::HotMetal, 2, 2).unwrap();
    assert_eq!(&small[0..4], &[Palette::HotMetal.color(0.0)[0], Palette::HotMetal.color(0.0)[1], Palette::HotMetal.color(0.0)[2], 255]);
}

#[test]
fn a_stepped_scale_gives_each_band_the_palette_colour_at_its_middle() {
    use planck_thermogram::palette::{MAX_COLOURS, Scale, color_of, even_breaks};
    let lut = Palette::Inferno.lut();
    let smooth = Scale::new(&lut, 0.0, 40.0, &[]);
    for c in [0.0, 13.3, 40.0, 55.0] {
        assert_eq!(smooth.color(c), color_of(&lut, c, 0.0, 40.0), "smooth is the palette as before");
    }
    let s = Scale::new(&lut, 0.0, 40.0, &[30.0, 10.0, f32::NAN]);
    assert_eq!(s.breaks(), &[10.0, 30.0], "sorted, not-a-number left out");
    // Bands 0…10, 10…30, 30…40: the middles 5, 20, 35; a temperature on a break belongs to the band above.
    let mid = |c: f32| color_of(&lut, c, 0.0, 40.0);
    assert_eq!((s.color(-5.0), s.color(0.0), s.color(9.9)), (mid(5.0), mid(5.0), mid(5.0)));
    assert_eq!((s.color(10.0), s.color(29.9)), (mid(20.0), mid(20.0)));
    assert_eq!((s.color(30.0), s.color(99.0)), (mid(35.0), mid(35.0)));
    assert_eq!(s.color(f32::NAN), None);
    // A break outside the range: its band's middle as far as it lies inside.
    // (0…50 shows as 0…40, middle 20; above 50 is all past the range, its end's colour.)
    let s = Scale::new(&lut, 0.0, 40.0, &[50.0]);
    assert_eq!((s.color(45.0), s.color(55.0)), (mid(20.0), mid(40.0)));
    // Reversed: the same temperatures, the palette the other way round.
    let r = Scale::new(&lut, 40.0, 0.0, &[10.0, 30.0]);
    assert_eq!(r.color(5.0), color_of(&lut, 5.0, 40.0, 0.0));
    // Even breaks, either order; at most 64 colours.
    assert_eq!(even_breaks(0.0, 40.0, 4), vec![10.0, 20.0, 30.0]);
    assert_eq!(even_breaks(40.0, 0.0, 4), vec![10.0, 20.0, 30.0]);
    assert!(even_breaks(0.0, 40.0, 1).is_empty());
    assert!(even_breaks(-3e38, 3e38, 4).iter().all(|b| b.is_finite()), "a span too large for an f32");
    // Band middles of extreme (finite) ranges: their sums overflow an f32, the middles don't.
    let x = Scale::new(&lut, 2e38, 3e38, &[2.5e38]);
    assert_eq!(x.color(2.1e38), color_of(&lut, 2.25e38, 2e38, 3e38));
    assert_eq!(x.color(2.9e38), color_of(&lut, 2.75e38, 2e38, 3e38));
    assert_eq!(even_breaks(0.0, 1.0, 1000).len(), MAX_COLOURS - 1);
    assert_eq!(Scale::new(&lut, 0.0, 1.0, &(0..200).map(|i| i as f32).collect::<Vec<_>>()).breaks().len(), MAX_COLOURS - 1);
}

#[test]
fn temperatures_past_a_threshold_have_no_colour_and_show_what_lies_behind() {
    let lut = Palette::Turbo.lut();
    // The scale: past a threshold no colour; on it, its colour; smooth and stepped alike; not finite: off.
    for breaks in [&[][..], &[20.0][..]] {
        let plain = Scale::new(&lut, 0.0, 40.0, breaks);
        let s = Scale::new(&lut, 0.0, 40.0, breaks).with_transparent(Some(10.0), Some(30.0));
        assert_eq!((s.color(9.9), s.color(30.1)), (None, None));
        for c in [10.0, 20.0, 30.0] {
            assert_eq!(s.color(c), plain.color(c));
        }
        let off = Scale::new(&lut, 0.0, 40.0, breaks).with_transparent(Some(f32::NAN), Some(f32::INFINITY));
        assert_eq!(off.color(-50.0), plain.color(-50.0));
    }

    let b = Builder::pattern_with_photo(64, 48, 2.0, (0.0, 0.0));
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let stats = t.stats().unwrap();
    let cut = (stats.min + stats.max) / 2.0;
    let opts = |mode, below| compose::Options {
        mode,
        lut: &lut,
        lo: stats.min,
        hi: stats.max,
        breaks: &[],
        below,
        above: None,
        isotherm: None,
        risk: None,
        edges: 0.0,
        geometry: Geometry::stored(&t),
        edge_plane: None,
        interpolate: false,
    };
    // Thermal: no colour (alpha 0) exactly where it is colder than the threshold.
    let c = compose::compose(&t, &opts(Mode::Thermal, Some(cut))).unwrap();
    let (mut clear, mut shown) = (0, 0);
    for (px, &celsius) in c.rgba.as_chunks::<4>().0.iter().zip(t.celsius()) {
        if celsius < cut {
            assert_eq!(px[3], 0);
            clear += 1;
        } else {
            assert_eq!(px[3], 255);
            shown += 1;
        }
    }
    assert!(clear > 0 && shown > 0);
    // Overlay: the photo shows where the thermal image has no colour; elsewhere as without a threshold.
    let photo = compose::compose(&t, &opts(Mode::Visible, None)).unwrap().rgba;
    let plain = compose::compose(&t, &opts(Mode::Overlay, None)).unwrap();
    let cut_overlay = compose::compose(&t, &opts(Mode::Overlay, Some(cut))).unwrap();
    let map = plain.thermal.unwrap();
    let (mut photo_px, mut coloured) = (0, 0);
    for (i, ((a, b), p)) in cut_overlay.rgba.as_chunks::<4>().0.iter().zip(plain.rgba.as_chunks::<4>().0).zip(photo.as_chunks::<4>().0).enumerate() {
        let (x, y) = ((i % plain.width) as f32 + 0.5, (i / plain.width) as f32 + 0.5);
        let colder = map.to_thermal(x, y).and_then(|(tx, ty)| t.at(tx as usize, ty as usize)).is_some_and(|c| c < cut);
        if colder {
            assert_eq!(a, p, "the photo at {x}, {y}");
            photo_px += 1;
        } else {
            assert_eq!(a, b);
            coloured += usize::from(a != p);
        }
    }
    assert!(photo_px > 0 && coloured > 0);
}

#[test]
fn a_jpeg_shows_its_background_where_the_picture_is_transparent() {
    let rgba = vec![200, 10, 10, 255, 0, 0, 0, 0];
    let jpeg = palette::encode_rgba_on(2, 1, rgba.clone(), RenderFormat::Jpeg, [40, 200, 40]).unwrap();
    let img = image::load_from_memory(&jpeg).unwrap().to_rgb8();
    let near = |a: &[u8], b: [u8; 3]| a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) < 40);
    assert!(near(&img.get_pixel(1, 0).0, [40, 200, 40]), "{:?}", img.get_pixel(1, 0));
    // As before: black unless asked; a PNG keeps the transparency.
    let black = image::load_from_memory(&palette::encode_rgba(2, 1, rgba.clone(), RenderFormat::Jpeg).unwrap()).unwrap().to_rgb8();
    assert!(near(&black.get_pixel(1, 0).0, [0, 0, 0]));
    let png = image::load_from_memory(&palette::encode_rgba_on(2, 1, rgba, RenderFormat::Png, [40, 200, 40]).unwrap()).unwrap().to_rgba8();
    assert_eq!(png.get_pixel(1, 0).0[3], 0);
}

#[test]
fn an_isotherm_colours_its_band_before_the_palette_and_the_transparency() {
    use planck_thermogram::palette::Isotherm;
    let lut = Palette::Turbo.lut();
    let pink = [255, 0, 128];
    let band = |from, to| Isotherm { from, to, colour: pink };
    for breaks in [&[][..], &[20.0][..]] {
        let plain = Scale::new(&lut, 0.0, 40.0, breaks);
        // Both ends in the band; outside it, the palette.
        let s = Scale::new(&lut, 0.0, 40.0, breaks).with_isotherm(Some(band(Some(15.0), Some(25.0))));
        assert_eq!((s.color(15.0), s.color(25.0), s.color(20.0)), (Some(pink), Some(pink), Some(pink)));
        assert_eq!((s.color(14.9), s.color(25.1)), (plain.color(14.9), plain.color(25.1)));
        // Open on one side; past a transparency threshold it still shows, and outside it the threshold holds.
        let s = Scale::new(&lut, 0.0, 40.0, breaks).with_transparent(Some(10.0), Some(30.0)).with_isotherm(Some(band(Some(35.0), None)));
        assert_eq!((s.color(1e6), s.color(35.0), s.color(31.0), s.color(5.0)), (Some(pink), Some(pink), None, None));
        let s = Scale::new(&lut, 0.0, 40.0, breaks).with_isotherm(Some(band(None, Some(0.0))));
        assert_eq!((s.color(-40.0), s.color(0.1)), (Some(pink), plain.color(0.1)));
        // A missing temperature is in no band; one that makes no sense is no isotherm.
        assert_eq!(s.color(f32::NAN), None);
        for bad in [band(None, None), band(Some(5.0), Some(4.0)), band(Some(f32::NAN), None), band(None, Some(f32::INFINITY))] {
            assert!(!bad.is_valid());
            assert_eq!(Scale::new(&lut, 0.0, 40.0, breaks).with_isotherm(Some(bad)).color(4.5), plain.color(4.5), "{bad:?}");
        }
        // A band of one temperature.
        assert_eq!(Scale::new(&lut, 0.0, 40.0, breaks).with_isotherm(Some(band(Some(7.0), Some(7.0)))).color(7.0), Some(pink));
    }
}

#[test]
fn the_surfaces_at_risk_are_coloured_at_or_below_the_critical_temperature_and_never_where_none_is() {
    use planck_thermogram::palette::{Isotherm, Palette, RISK_COLOUR, Scale};
    let lut = Palette::Turbo.lut();
    let s = Scale::new(&lut, 0.0, 40.0, &[])
        .with_transparent(Some(20.0), None)
        .with_isotherm(Some(Isotherm { from: Some(10.0), to: Some(15.0), colour: Isotherm::COLOUR }))
        .with_risk(Some(12.0));
    // Over the isotherm and the transparency, up to and with the critical temperature.
    assert_eq!(s.color(12.0), Some(RISK_COLOUR));
    assert_eq!(s.color(-30.0), Some(RISK_COLOUR));
    assert_eq!(s.color(12.5), Some(Isotherm::COLOUR));
    // A missing temperature, or an infinity a file holds, is none.
    for c in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY] {
        assert_ne!(s.color(c), Some(RISK_COLOUR), "{c}");
    }
    // Not finite: no risk at all.
    assert_eq!(Scale::new(&lut, 0.0, 40.0, &[]).with_risk(Some(f32::NAN)).color(5.0), Scale::new(&lut, 0.0, 40.0, &[]).color(5.0));
}

#[test]
fn older_testo_bmt_reads_its_float_temperatures_photo_and_camera() {
    let mut b = Bmt881 { photo: Some((16, 12, false)), ..Bmt881::ramp(6, 4, -5.0, 2.5) };
    // Two pixels outside the measuring range, as the camera marks them.
    b.celsius[7] = f32::from_bits(0x82);
    b.celsius[8] = f32::from_bits(0x82);
    let t = Thermogram::from_bytes(&b.bytes()).unwrap();
    assert_eq!(t.format, SourceFormat::Bmt);
    assert!(!t.is_radiometric(), "the camera already applied its parameters");
    assert_eq!((t.width(), t.height()), (6, 4));
    assert_eq!(t.at(0, 0), Some(-5.0));
    assert_eq!(t.at(5, 3), Some(7.5));
    assert!(t.celsius()[7].is_nan() && t.celsius()[8].is_nan() && t.at(1, 1).is_none());
    assert_eq!(t.stats().unwrap().valid, 22);
    assert_eq!(t.metadata.camera_model.as_deref(), Some("testo 881-3"));
    assert_eq!(t.metadata.camera_range_celsius, Some((-20.0, 100.0)));
    assert!(t.metadata.notes.iter().any(|n| n.contains("cannot recompute")));
    assert!(t.metadata.notes.iter().any(|n| n.starts_with("2 pixels lie outside the camera's measuring range")));
    assert!(t.metadata.pip.is_some(), "a 4:3 photo gets the 881's alignment");
    // The photo's rows are read in either order; 5 bits per colour are widened to 8.
    for top_down in [false, true] {
        let t = Thermogram::from_bytes(&Bmt881 { photo: Some((16, 12, top_down)), ..b.clone() }.bytes()).unwrap();
        let p = t.visible.as_ref().unwrap();
        assert_eq!(p.dimensions(), (16, 12));
        for (x, y) in [(0, 0), (15, 0), (0, 11), (15, 11), (7, 5), (8, 5)] {
            assert_eq!(p.get_pixel(x, y).0, Bmt881::photo_pixel(16, x, y), "{top_down} {x},{y}");
        }
    }
}

#[test]
fn older_testo_bmt_is_told_from_an_ordinary_bmp_and_damage_is_refused() {
    let write = |name: &str, bytes: &[u8]| {
        let p = temp_path(name);
        std::fs::write(&p, bytes).unwrap();
        p
    };
    let good = Bmt881::ramp(4, 3, 10.0, 1.0);
    let bytes = good.bytes();
    assert!(planck_thermogram::is_camera_file(std::io::Cursor::new(&bytes), bytes.len() as u64).unwrap());
    assert!(planck_thermogram::probe(&write("probe-881.bmt", &bytes)));
    // Ordinary BMPs are not read when browsing, even when their content would be one.
    assert!(!planck_thermogram::probe(&write("probe-881.bmp", &bytes)));
    assert!(Thermogram::open(&temp_path("probe-881.bmp")).is_ok());

    assert!(planck_thermogram::probe_bytes("a.bmt", &bytes));
    assert!(!planck_thermogram::probe_bytes("a.bmp", &bytes));

    let plain = fixture::bmp16(8, 6, false, |_, _| [0, 0, 255]);
    assert!(matches!(Thermogram::from_bytes(&plain), Err(planck_thermogram::Error::NotThermal(_))));
    // Bytes after an ordinary BMP's pixels (padding, a colour profile) don't make it a damaged BMT.
    let padded = [plain.as_slice(), &[0; 10]].concat();
    assert!(matches!(Thermogram::from_bytes(&padded), Err(planck_thermogram::Error::NotThermal(_))));
    assert!(!planck_thermogram::probe_bytes("a.bmt", &padded));
    assert!(!planck_thermogram::is_camera_file(std::io::Cursor::new(&plain), plain.len() as u64).unwrap());
    assert!(!planck_thermogram::probe(&write("probe-plain.bmt", &plain)));
    // Another maker's name, or a record running past the end, is not this layout.
    let other = Bmt881 { camera: "Other cam".to_owned(), ..good.clone() }.bytes();
    assert!(matches!(Thermogram::from_bytes(&other), Err(planck_thermogram::Error::NotThermal(_))));
    let cut = &bytes[..bytes.len() - 3];
    assert!(Thermogram::from_bytes(cut).is_err());
    assert!(!planck_thermogram::probe(&write("probe-881-cut.bmt", cut)));
    // A thermal image whose size does not match the parameters' is refused.
    let short = Bmt881 { celsius: vec![1.0; 11], ..good.clone() };
    assert!(matches!(Thermogram::from_bytes(&short.bytes()), Err(planck_thermogram::Error::Malformed(_))));
    // So is a parameter record too short to give the size.
    let mut no_size = good.bytes();
    let params = no_size.windows(8).position(|w| w == [0, 0, 0, 0, 58, 0, 0, 0]).unwrap();
    no_size[params + 4] = 30;
    no_size.drain(params + 8 + 30..params + 8 + 58);
    assert!(matches!(Thermogram::from_bytes(&no_size), Err(planck_thermogram::Error::Malformed(_))));
}

#[test]
fn older_testo_bmt_photo_it_cannot_decode_is_left_out_with_a_note() {
    let good = Bmt881 { photo: Some((4, 2, false)), ..Bmt881::ramp(4, 3, 10.0, 1.0) };
    let bytes = good.bytes();
    let photo = bytes.windows(4).position(|w| w == [2, 0, 0, 0]).unwrap() + 8;
    // Other bit depths or compressions (here 5-6-5 bit fields), and a photo cut short, are not decoded.
    for (at, value, why) in [(photo + 30, 3u8, "compression 3"), (photo + 22, 200, "shorter than its pixels")] {
        let mut b = bytes.clone();
        b[at] = value;
        let t = Thermogram::from_bytes(&b).unwrap();
        assert!(t.visible.is_none() && t.metadata.pip.is_none(), "no photo, no alignment");
        assert!(t.metadata.notes.iter().any(|n| n.starts_with("visible photo not shown") && n.contains(why)), "{:?}", t.metadata.notes);
    }
}

#[test]
fn testo_881_files_get_the_photo_alignment_fitted_for_that_camera() {
    let b = Bmt881 { photo: Some((64, 48, false)), ..Bmt881::ramp(16, 12, 10.0, 1.0) };
    let t = Thermogram::from_bytes(&b.bytes()).unwrap();
    let pip = t.metadata.pip.unwrap();
    // The photo is 1.03 times as wide; the offsets (−23, 8 on 640 × 480) scale with the photo.
    assert!((pip.real_to_ir - 1.03).abs() < 1e-6);
    assert_eq!((pip.offset_x, pip.offset_y), (-2, 1));
    assert!(t.metadata.notes.iter().any(|n| n.contains("as fitted on testo 881 files")));
    // The whole thermal image is shown, its centre where the offsets put it.
    let g = Geometry::stored(&t).unwrap();
    assert_eq!(g.crop, [0.0, 0.0, 16.0, 12.0]);
    assert!((g.scale - 64.0 / (16.0 * 1.03)).abs() < 1e-4);
    let (cx, cy) = g.to_photo(8.0, 6.0);
    assert!((cx - 30.0).abs() < 1e-3 && (cy - 25.0).abs() < 1e-3, "{cx}, {cy}");
    // At full size the fitted offsets are used as they are.
    let full = Thermogram::from_bytes(&Bmt881 { photo: Some((640, 480, true)), ..b.clone() }.bytes()).unwrap().metadata.pip.unwrap();
    assert_eq!((full.offset_x, full.offset_y), (-23, 8));
    // Another model, another photo shape, or no photo: no alignment.
    for other in [
        Bmt881 { camera: "testo 875".to_owned(), ..b.clone() },
        Bmt881 { camera: "testo 88".to_owned(), ..b.clone() },
        Bmt881 { photo: Some((64, 36, false)), ..b.clone() },
        Bmt881 { photo: None, ..b.clone() },
    ] {
        let t = Thermogram::from_bytes(&other.bytes()).unwrap();
        assert!(t.metadata.pip.is_none() && !t.metadata.notes.iter().any(|n| n.contains("as fitted")));
    }
}
