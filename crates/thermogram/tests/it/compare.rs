//! Comparison with a reference raster, and reading references from CSV files.

use std::panic::{AssertUnwindSafe, catch_unwind};

use planck_thermogram::Unit;
use planck_thermogram::compare::{Raster, TARGETS, compare, read_csv};

fn raster(width: usize, celsius: &[f32]) -> Raster {
    Raster { width, height: celsius.len() / width, celsius: celsius.to_vec() }
}

#[test]
fn the_four_measures_follow_their_definitions() {
    let reference = raster(3, &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0]);
    let d = [0.1f32, -0.3, 0.2, 0.0, 0.05, -0.05];
    let file = raster(3, &reference.celsius.iter().zip(d).map(|(r, d)| r + d).collect::<Vec<_>>());
    let c = compare(&file, &reference).unwrap();
    // Computed in f64 from the f32 values actually compared.
    let diffs: Vec<f64> = file.celsius.iter().zip(&reference.celsius).map(|(a, b)| f64::from(*a) - f64::from(*b)).collect();
    let n = diffs.len() as f64;
    let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
    assert_eq!(c.compared, 6);
    assert!(close(c.mean_bias_k, diffs.iter().sum::<f64>() / n));
    assert!(close(c.mean_absolute_error_k, diffs.iter().map(|d| d.abs()).sum::<f64>() / n));
    assert!(close(c.rms_error_k, (diffs.iter().map(|d| d * d).sum::<f64>() / n).sqrt()));
    let worst = diffs.iter().map(|d| d.abs()).fold(0.0, f64::max);
    assert!(close(c.largest_deviation_k, worst));
    let w = c.worst.unwrap();
    assert_eq!((w.x, w.y), (1, 0), "the pixel 0.3 K off");
    assert!(close(w.reference_celsius, 20.0));
    // The measures' relations: |bias| ≤ MAE ≤ RMS ≤ largest.
    assert!(c.mean_bias_k.abs() <= c.mean_absolute_error_k && c.mean_absolute_error_k <= c.rms_error_k && c.rms_error_k <= c.largest_deviation_k);
}

#[test]
fn pixels_without_a_temperature_are_left_out_and_counted() {
    let reference = raster(2, &[1.0, f32::NAN, 3.0, f32::NAN]);
    let file = raster(2, &[1.0, 2.0, f32::NAN, f32::NAN]);
    let c = compare(&file, &reference).unwrap();
    assert_eq!((c.compared, c.only_in_reference, c.only_here), (1, 1, 1));
    assert_eq!(c.largest_deviation_k, 0.0);
    // The values agree, but pixels went uncompared: the targets are not met.
    assert!(c.against_targets().iter().all(|t| t.2) && !c.complete() && !c.meets_targets());
    // One value in a reference full of gaps doesn't pass either.
    let mut sparse = vec![f32::NAN; 100];
    sparse[0] = 5.0;
    assert!(!compare(&raster(10, &[5.0; 100]), &raster(10, &sparse)).unwrap().meets_targets());
    // Both without a temperature in the same pixels: complete.
    let c = compare(&raster(2, &[1.0, f32::NAN]), &raster(2, &[1.0, f32::NAN])).unwrap();
    assert!(c.complete() && c.meets_targets());
    // Nothing compared meets no target.
    let none = compare(&raster(1, &[f32::NAN]), &raster(1, &[1.0])).unwrap();
    assert_eq!(none.compared, 0);
    assert!(none.worst.is_none() && !none.meets_targets());
}

#[test]
fn targets_are_met_up_to_their_limits_and_the_bias_by_its_size() {
    for (i, target) in TARGETS.iter().enumerate() {
        let c = |offset: f32| {
            // A uniform offset makes all four measures equal to it.
            let reference = raster(2, &[0.0, 0.0]);
            compare(&raster(2, &[offset, offset]), &reference).unwrap().against_targets()[i]
        };
        let limit = target.limit_k as f32;
        assert!(c(limit * 0.99).2, "{}: just inside", target.name);
        assert!(!c(limit * 1.01).2, "{}: just outside", target.name);
        assert!(!c(-limit * 1.01).2, "{}: just outside, negative", target.name);
    }
}

#[test]
fn images_of_different_sizes_are_refused() {
    let e = compare(&raster(2, &[1.0; 4]), &raster(4, &[1.0; 4])).unwrap_err().to_string();
    assert!(e.contains("2×2") && e.contains("4×1"), "{e}");
    // Nor are rasters whose values don't fill their size.
    let short = Raster { width: 2, height: 2, celsius: vec![1.0; 3] };
    assert!(compare(&short, &raster(2, &[1.0; 4])).is_err() && compare(&raster(2, &[1.0; 4]), &short).is_err());
}

#[test]
fn csv_exports_in_their_usual_forms_are_read() {
    let want = raster(3, &[20.5, 21.0, -3.25, 22.0, 23.5, 24.0]);
    for (what, text) in [
        ("commas", "20.5,21,-3.25\n22,23.5,24\n"),
        ("semicolons with decimal commas", "20,5;21;-3,25\r\n22;23,5;24\r\n"),
        ("semicolons with decimal points", "20.5;21;-3.25\n22;23.5;24\n"),
        ("tabs", "20.5\t21\t-3.25\n22\t23.5\t24\n"),
        ("spaces", "  20.5  21 -3.25\n22 23.5   24\n"),
        ("a header and a blank line", "Temperature [°C]\nImage: test\n\n20.5,21,-3.25\n22,23.5,24\n"),
        ("trailing separators", "20.5;21;-3.25;\n22;23.5;24;\n"),
        ("quotes and a byte-order mark", "\u{feff}\"20.5\",\"21\",\"-3.25\"\n\"22\",\"23.5\",\"24\"\n"),
        ("quoted decimal commas", "\"20,5\",\"21\",\"-3,25\"\n\"22\",\"23,5\",\"24\"\n"),
        ("tabs with decimal commas", "20,5\t21\t-3,25\n22\t23,5\t24\n"),
        ("rows of separators only, as spreadsheets pad", "Title;;\n;;\n20,5;21;-3,25\n22;23,5;24\n;;\n"),
        ("quotes on some fields only", "20.5,21,\"-3.25\"\n22,23.5,\"24\"\n"),
        ("CR LF and a header in quotes", "\"x\";\"y\";\"z\"\r\n20.5;21;-3.25\r\n22;23.5;24\r\n"),
    ] {
        assert_eq!(read_csv(text.as_bytes(), Unit::Celsius).unwrap(), want, "{what}");
    }
}

#[test]
fn csv_values_are_read_in_their_unit_and_empty_fields_have_no_temperature() {
    let k = read_csv(b"273.15,373.15\n", Unit::Kelvin).unwrap();
    assert!((k.celsius[0] - 0.0).abs() < 1e-4 && (k.celsius[1] - 100.0).abs() < 1e-3);
    let f = read_csv(b"32;212\n", Unit::Fahrenheit).unwrap();
    assert!((f.celsius[0] - 0.0).abs() < 1e-4 && (f.celsius[1] - 100.0).abs() < 1e-3);
    let gaps = read_csv(b"1,,3\n4,5,6\n", Unit::Celsius).unwrap();
    assert!(gaps.celsius[1].is_nan() && gaps.celsius.iter().filter(|c| c.is_finite()).count() == 5);
    // NaN, also in the first row, is a pixel without a temperature, not a header.
    let nan = read_csv(b"1,NaN\n2,3\n", Unit::Celsius).unwrap();
    assert_eq!((nan.width, nan.height), (2, 2));
    assert!(nan.celsius[1].is_nan());
    // A quoted empty last field is a pixel, not a trailing separator; so is NaN there.
    for text in [&b"1;2;\"\"\n3;4;5\n"[..], b"1,2,NaN\n3,4,5\n"] {
        let r = read_csv(text, Unit::Celsius).unwrap();
        assert!((r.width, r.height) == (3, 2) && r.celsius[2].is_nan(), "{text:?}");
    }
    // A row of quoted empty fields is a row of pixels without a temperature, not padding.
    let r = read_csv(b"1;2\n\"\";\"\"\n", Unit::Celsius).unwrap();
    assert!(r.height == 2 && r.celsius[2..].iter().all(|c| c.is_nan()));
    // Before the data, such a row is a spacer and skipped.
    let r = read_csv(b"\"\";\"\";\"\"\n1;2;3\n4;5;6\n", Unit::Celsius).unwrap();
    assert_eq!((r.width, r.height), (3, 2));
    // A leading empty field keeps its place.
    let lead = read_csv(b"\t1\t2\n3\t4\t5\n", Unit::Celsius).unwrap();
    assert!(lead.celsius[0].is_nan() && lead.width == 3);
    // A value that overflows when converted is refused, not counted as missing.
    assert!(read_csv(b"1,2\n3,1e38\n", Unit::Fahrenheit).is_err());
}

#[test]
fn malformed_csv_is_refused_with_the_line() {
    for (text, says) in [
        (&b"1,2,3\n4,5\n"[..], "line 2 has 2 values"),
        (b"1,2\nx,y\n", "line 2 is not all numbers"),
        (b"Header only\n", "no temperatures"),
        (b"", "no temperatures"),
        (b"1,2\n\xff\xfe\n", "not UTF-8"),
        (b"1,inf\n", "no temperatures"),
    ] {
        let e = read_csv(text, Unit::Celsius).unwrap_err().to_string();
        assert!(e.contains(says), "{text:?}: {e}");
    }
}

#[test]
fn hostile_csv_never_panics() {
    let input = b"Temperature\n20,5;21;-3,25;\n22;23,5;24;\n".to_vec();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut cases: Vec<Vec<u8>> = (0..input.len()).map(|n| input[..n].to_vec()).collect();
    for _ in 0..2000 {
        let mut v = input.clone();
        for _ in 0..1 + next() % 4 {
            let i = (next() as usize) % v.len();
            v[i] ^= 1 << (next() % 8);
        }
        cases.push(v);
    }
    for case in cases {
        let ok = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(r) = read_csv(&case, Unit::Celsius) {
                assert_eq!(r.celsius.len(), r.width * r.height);
                let _ = compare(&r, &r);
            }
        }));
        assert!(ok.is_ok(), "{case:?}");
    }
}

#[test]
fn a_csv_export_reads_back_bit_for_bit() {
    // Awkward values, a first row without temperatures and a missing last pixel: the text holds them exactly.
    let nan = f32::NAN;
    // A subnormal, a huge value and -0 too; infinity has no temperature, so it is written NaN.
    let celsius = vec![nan, nan, nan, 0.1, -40.123_456, 1e-7, 12_345.678, -0.0, f32::from_bits(1), 1e30, f32::INFINITY, nan];
    let t = planck_thermogram::Thermogram::new(3, 4, celsius.clone(), planck_thermogram::SourceFormat::Tiff).unwrap();
    let text = planck_thermogram::plain::csv_bytes(&t, Default::default()).unwrap();
    let s = String::from_utf8(text.clone()).unwrap();
    assert_eq!(s.lines().count(), 4, "{s}");
    assert!(s.starts_with("NaN,NaN,NaN\n0.1,-40.123455,") && s.ends_with(",NaN\n"), "{s}");
    let back = read_csv(&text, Unit::Celsius).unwrap();
    assert_eq!((back.width, back.height), (3, 4));
    for (a, b) in t.celsius().iter().zip(&back.celsius) {
        assert!(a.to_bits() == b.to_bits() || (!a.is_finite() && b.is_nan()), "{a} became {b}");
    }
    // With a semicolon and a decimal comma, or with tabs: the same numbers, read back as exactly.
    use planck_thermogram::plain::CsvSeparator;
    for (sep, start) in [(CsvSeparator::Semicolon, "NaN;NaN;NaN\n0,1;-40,123455;1e-7"), (CsvSeparator::Tab, "NaN\tNaN\tNaN\n0.1\t-40.123455\t")] {
        let text = planck_thermogram::plain::csv_bytes(&t, sep).unwrap();
        let s = String::from_utf8(text.clone()).unwrap();
        let start = start.replace("1e-7", "0,0000001");
        assert!(s.starts_with(&start), "{sep:?}: {s}");
        let again = read_csv(&text, Unit::Celsius).unwrap();
        assert_eq!((again.width, again.height), (3, 4));
        for (a, b) in back.celsius.iter().zip(&again.celsius) {
            assert!(a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()), "{sep:?}: {a} became {b}");
        }
    }
}

#[test]
fn a_csv_export_one_pixel_wide_reads_back_with_every_separator() {
    // No separator on a line: a decimal comma must not be taken for one.
    use planck_thermogram::plain::CsvSeparator;
    let celsius = vec![12.5, f32::NAN, -3.25, 7.0];
    let t = planck_thermogram::Thermogram::new(1, 4, celsius.clone(), planck_thermogram::SourceFormat::Tiff).unwrap();
    for sep in [CsvSeparator::Comma, CsvSeparator::Semicolon, CsvSeparator::Tab] {
        let text = planck_thermogram::plain::csv_bytes(&t, sep).unwrap();
        let back = read_csv(&text, Unit::Celsius).unwrap();
        assert_eq!((back.width, back.height), (1, 4), "{sep:?}: {}", String::from_utf8_lossy(&text));
        for (a, b) in celsius.iter().zip(&back.celsius) {
            assert!(a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()), "{sep:?}: {a} became {b}");
        }
    }
}

#[test]
fn a_csv_export_too_large_is_refused_not_run_out_of_memory() {
    // One row of 16 Mi pixels, each written with 48 characters: about 800 MiB of text, refused well before that.
    let n = 16 << 20;
    let t = planck_thermogram::Thermogram::new(n, 1, vec![-f32::from_bits(1); n], planck_thermogram::SourceFormat::Tiff).unwrap();
    let e = planck_thermogram::plain::csv_bytes(&t, Default::default()).unwrap_err().to_string();
    assert!(e.contains("larger than 512 MiB"), "{e}");
}
