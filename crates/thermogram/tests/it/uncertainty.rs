//! Propagation of input uncertainties to temperatures (docs/radiometry.md, section 8): against derivatives
//! taken independently, against a Monte Carlo simulation of the same inputs, through measurements, and at the
//! edges of the inputs' ranges.

use crate::fixture::Builder;
use planck_thermogram::measure::{Measurement, Shape};
use planck_thermogram::uncertainty::{Input, Uncertainties, propagate};
use planck_thermogram::{Radiometry, SourceFormat, Thermogram};

/// A radiometric file from −10 to 80 °C, with the atmosphere model, at 20 m in humid air behind a window.
fn scene() -> Thermogram {
    let b = Builder { realistic_atmosphere: true, ..Builder::gradient(16, 10, -10.0, 80.0) };
    let mut t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let r = t.metadata.radiometry.unwrap();
    t.set_radiometry(Radiometry { emissivity: 0.85, distance_m: 20.0, humidity: 0.6, window_transmission: 0.8, window_c: 25.0, ..r });
    t
}

fn all() -> Uncertainties {
    Uncertainties { emissivity: 0.02, reflected_k: 2.0, atmosphere_k: 2.0, distance_m: 1.0, humidity: 0.05, window_k: 2.0, window_transmission: 0.01 }
}

/// The temperature of the raw value at (x, y) with `r`, in f64.
fn temperature(t: &Thermogram, r: &Radiometry, x: usize, y: usize) -> f64 {
    r.converter().celsius(f64::from(t.raw_at(x, y).unwrap()))
}

/// `r` with `input` moved by `delta`, written out field by field (not through the module under test).
fn moved(r: &Radiometry, input: Input, delta: f64) -> Radiometry {
    let mut m = *r;
    match input {
        Input::Emissivity => m.emissivity += delta,
        Input::Reflected => m.reflected_c += delta,
        Input::Atmosphere => m.atmosphere_c += delta,
        Input::Distance => m.distance_m += delta,
        Input::Humidity => m.humidity += delta,
        Input::Window => m.window_c += delta,
        Input::WindowTransmission => m.window_transmission += delta,
    }
    m
}

#[test]
fn each_contribution_is_the_derivative_times_the_uncertainty() {
    let t = scene();
    let r = t.metadata.radiometry.unwrap();
    // Small uncertainties, where first order holds: each contribution is |∂T/∂x|·u, the derivative taken here by
    // central differences a thousand times finer.
    let u = Uncertainties {
        emissivity: 0.001,
        reflected_k: 0.1,
        atmosphere_k: 0.1,
        distance_m: 0.05,
        humidity: 0.002,
        window_k: 0.1,
        window_transmission: 0.0005,
    };
    let p = propagate(&t, &u).unwrap().unwrap();
    for (x, y) in [(0, 0), (7, 4), (15, 9)] {
        let b = p.at(&t, x, y).unwrap();
        let mut sum = 0.0;
        for c in &b.contributions {
            let h = c.uncertainty / 1000.0;
            let d = (temperature(&t, &moved(&r, c.input, h), x, y) - temperature(&t, &moved(&r, c.input, -h), x, y)) / (2.0 * h);
            let want = d.abs() * c.uncertainty;
            assert!((c.kelvin - want).abs() <= 0.01 * want + 1e-5, "({x},{y}) {:?}: {} vs {want}", c.input, c.kelvin);
            assert!(c.kelvin > 0.0, "{:?} acts in this scene", c.input);
            sum += c.kelvin * c.kelvin;
        }
        assert!((b.combined_k - sum.sqrt()).abs() < 1e-9);
        assert_eq!(b.contributions.len(), 7);
    }
}

#[test]
fn the_combined_uncertainty_agrees_with_a_monte_carlo_simulation() {
    // GUM Supplement 1's check: draw the inputs from normal distributions with these standard uncertainties,
    // convert, and compare the spread of the temperatures with the propagated one.
    let t = scene();
    let r = t.metadata.radiometry.unwrap();
    let u = Uncertainties {
        emissivity: 0.01,
        reflected_k: 1.0,
        atmosphere_k: 1.0,
        distance_m: 0.5,
        humidity: 0.03,
        window_k: 1.0,
        window_transmission: 0.005,
    };
    let p = propagate(&t, &u).unwrap().unwrap();
    let mut seed = 0x853c_49e6_748f_ea9bu64;
    let mut uniform = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        ((seed >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    };
    let mut normal = || (-2.0 * uniform().ln()).sqrt() * (std::f64::consts::TAU * uniform()).cos();
    for (x, y) in [(0, 0), (8, 5), (15, 9)] {
        let n = 20_000;
        let samples: Vec<f64> = (0..n)
            .map(|_| {
                let mut m = r;
                for &input in &Input::ALL {
                    m = moved(&m, input, normal() * input.of(&u));
                }
                temperature(&t, &m, x, y)
            })
            .collect();
        let mean = samples.iter().sum::<f64>() / n as f64;
        let sd = (samples.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt();
        let got = p.at(&t, x, y).unwrap().combined_k;
        // 20 000 draws estimate a standard deviation to about 0.5 %; first order adds a little more.
        assert!((got - sd).abs() <= 0.03 * sd, "({x},{y}): propagated {got} K, simulated {sd} K");
    }
}

#[test]
fn a_measurement_s_mean_takes_the_mean_of_its_pixels_contributions_and_its_extremes_their_pixels() {
    let t = scene();
    let p = propagate(&t, &all()).unwrap().unwrap();
    let area = Measurement { label: String::new(), shape: Shape::Area { x: 2.0, y: 1.0, w: 6.0, h: 4.0 }, parameters: None };
    let rb = p.reading(&area, &t).unwrap();
    // The mean: every input moves all pixels together, so its contribution is how far the mean moves,
    // (mean T(x+u) − mean T(x−u)) / 2. Pixels on either side of the reflected temperature move opposite ways
    // with emissivity, so this is less than the mean of the pixels' sizes.
    let r = t.metadata.radiometry.unwrap();
    let u = all();
    let mean_with = |m: &Radiometry| (1..5).flat_map(|y| (2..8).map(move |x| (x, y))).map(|(x, y)| temperature(&t, m, x, y)).sum::<f64>() / 24.0;
    for c in &rb.mean.contributions {
        let ui = c.input.of(&u);
        let want = ((mean_with(&moved(&r, c.input, ui)) - mean_with(&moved(&r, c.input, -ui))) / 2.0).abs();
        assert!((c.kelvin - want).abs() < 1e-4, "{:?}: {} vs {want}", c.input, c.kelvin);
    }
    let sizes = (1..5).flat_map(|y| (2..8).map(move |x| (x, y))).map(|(x, y)| p.at(&t, x, y).unwrap().contributions[0].kelvin).sum::<f64>() / 24.0;
    assert!(rb.mean.contributions[0].kelvin < sizes);
    // The gradient is coldest at the top left and hottest at the bottom right.
    assert_eq!(rb.min, p.at(&t, 2, 1).unwrap());
    assert_eq!(rb.max, p.at(&t, 7, 4).unwrap());
    // A spot is its pixel.
    let spot = Measurement { label: String::new(), shape: Shape::Spot { x: 5.5, y: 3.2 }, parameters: None };
    let rs = p.reading(&spot, &t).unwrap();
    assert!(rs.mean == p.at(&t, 5, 3).unwrap() && rs.min == rs.mean && rs.max == rs.mean);
    // A line reads its samples' pixels.
    let line = Measurement { label: String::new(), shape: Shape::Line { x1: 0.5, y1: 0.5, x2: 15.5, y2: 0.5 }, parameters: None };
    let rl = p.reading(&line, &t).unwrap();
    assert_eq!(rl.max, p.at(&t, 15, 0).unwrap());
    // Outside the image: nothing.
    let away = Measurement { label: String::new(), shape: Shape::Spot { x: 40.0, y: 3.0 }, parameters: None };
    assert!(p.reading(&away, &t).is_none());
}

#[test]
fn the_map_holds_each_pixel_s_combined_uncertainty() {
    let t = scene();
    let p = propagate(&t, &all()).unwrap().unwrap();
    assert_eq!(p.map(&t).len(), 160);
    for y in 0..10 {
        for x in 0..16 {
            let want = p.at(&t, x, y).unwrap().combined_k;
            assert!((f64::from(p.map(&t)[y * 16 + x]) - want).abs() <= want * 1e-6);
        }
    }
    // Low emissivity at 20 m makes the cold end far less certain than the warm end.
    assert!(p.map(&t)[0] > p.map(&t)[159]);
}

#[test]
fn an_input_at_the_end_of_its_range_moves_one_way_only() {
    let mut t = scene();
    let r = t.metadata.radiometry.unwrap();
    t.set_radiometry(Radiometry { emissivity: 1.0, humidity: 1.0, distance_m: 0.3, window_transmission: 1.0, ..r });
    let r = t.metadata.radiometry.unwrap();
    let u = Uncertainties { emissivity: 0.02, humidity: 0.05, distance_m: 0.5, window_transmission: 0.01, ..Default::default() };
    let b = propagate(&t, &u).unwrap().unwrap().at(&t, 3, 3).unwrap();
    let t0 = temperature(&t, &r, 3, 3);
    let want = |input: Input, delta: f64| (temperature(&t, &moved(&r, input, delta), 3, 3) - t0).abs();
    for (c, (input, delta)) in
        b.contributions.iter().zip([(Input::Emissivity, -0.02), (Input::Distance, 0.5), (Input::Humidity, -0.05), (Input::WindowTransmission, -0.01)])
    {
        assert_eq!(c.input, input);
        assert!((c.kelvin - want(input, delta)).abs() < 1e-5, "{input:?}: {} vs {}", c.kelvin, want(input, delta));
    }
}

#[test]
fn inputs_the_file_does_not_use_contribute_nothing() {
    // Without an atmosphere model or a window, distance, air, humidity and the window's temperature change nothing.
    let mut t = Thermogram::from_bytes(&Builder::gradient(8, 4, 0.0, 50.0).jpeg()).unwrap();
    let r = t.metadata.radiometry.unwrap();
    assert!(!r.models_atmosphere());
    t.set_radiometry(Radiometry { window_transmission: 1.0, ..r });
    let p = propagate(&t, &all()).unwrap().unwrap();
    let acting: Vec<Input> = p.inputs().iter().map(|(i, _)| *i).collect();
    assert_eq!(acting, [Input::Emissivity, Input::Reflected, Input::WindowTransmission]);
    let b = p.at(&t, 2, 2).unwrap();
    assert!(b.contributions.iter().all(|c| c.kelvin > 0.0), "{b:?}");
    // Given only inputs that change nothing: refused, not a propagated ± 0.
    let none_act = Uncertainties { distance_m: 1.0, humidity: 0.05, window_k: 2.0, ..Default::default() };
    let e = propagate(&t, &none_act).unwrap_err().to_string();
    assert!(e.ends_with("distance, relative humidity and window temperature change nothing: this file has no atmosphere model and no window"), "{e}");
    let e = propagate(&t, &Uncertainties { humidity: 0.05, ..Default::default() }).unwrap_err().to_string();
    assert!(e.ends_with("the relative humidity changes nothing: this file has no atmosphere model"), "{e}");
}

#[test]
fn nothing_is_propagated_without_uncertainties_and_bad_ones_are_refused() {
    let t = scene();
    assert!(propagate(&t, &Uncertainties::default()).unwrap().is_none());
    for (u, says) in [
        (Uncertainties { emissivity: -0.01, ..Default::default() }, "emissivity"),
        (Uncertainties { reflected_k: f64::NAN, ..Default::default() }, "reflected"),
        (Uncertainties { distance_m: f64::INFINITY, ..Default::default() }, "distance"),
        // Past both ends of humidity's 0..1 from 0.6.
        (Uncertainties { humidity: 0.7, ..Default::default() }, "both ways"),
    ] {
        let e = propagate(&t, &u).unwrap_err().to_string();
        assert!(e.contains(says), "{u:?}: {e}");
    }
    // Temperatures stored as such have no parameters to be uncertain.
    let plain = Thermogram::new(2, 1, vec![20.0, 21.0], SourceFormat::Tiff).unwrap();
    assert!(propagate(&plain, &all()).unwrap_err().to_string().contains("radiometric"));
}

#[test]
fn pixels_without_a_temperature_have_no_uncertainty() {
    // Low emissivity in warm surroundings leaves the cold end without temperatures.
    let b = Builder { stored_emissivity: Some(0.1), ..Builder::gradient(10, 1, -40.0, 60.0) };
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let p = propagate(&t, &Uncertainties { emissivity: 0.01, ..Default::default() }).unwrap().unwrap();
    for x in 0..10 {
        assert_eq!(t.at(x, 0).is_some(), p.at(&t, x, 0).is_some(), "{x}");
        assert_eq!(t.at(x, 0).is_some(), p.map(&t)[x].is_finite(), "{x}");
    }
    assert!(p.at(&t, 10, 0).is_none() && p.at(&t, 0, 1).is_none());
}

#[test]
fn a_pixel_one_way_leaves_without_a_temperature_takes_the_other_way() {
    // A low emissivity and a warm surrounding: warmer still, the coldest pixels have no temperature left.
    let mut t = scene();
    let r = t.metadata.radiometry.unwrap();
    t.set_radiometry(Radiometry { emissivity: 0.3, reflected_c: 20.0, distance_m: 1.0, window_transmission: 1.0, ..r });
    let r = t.metadata.radiometry.unwrap();
    let u = Uncertainties { reflected_k: 15.0, ..Default::default() };
    let p = propagate(&t, &u).unwrap().unwrap();
    let finite = |v: f64| v.is_finite().then_some(v);
    let (mut one_way, mut both) = (0, 0);
    for y in 0..t.height() {
        for x in 0..t.width() {
            let Some(_) = t.at(x, y) else { continue };
            let t0 = temperature(&t, &r, x, y);
            let up = finite(temperature(&t, &moved(&r, Input::Reflected, 15.0), x, y));
            let down = finite(temperature(&t, &moved(&r, Input::Reflected, -15.0), x, y));
            let want = match (up, down) {
                (Some(a), Some(b)) => (a - b).abs() / 2.0,
                (Some(a), None) => (a - t0).abs(),
                (None, Some(b)) => (t0 - b).abs(),
                (None, None) => {
                    assert!(p.at(&t, x, y).is_none());
                    continue;
                }
            };
            if up.is_some() && down.is_some() {
                both += 1
            } else {
                one_way += 1
            }
            let got = p.at(&t, x, y).unwrap().combined_k;
            assert!((got - want).abs() <= want * 1e-5 + 1e-5, "({x}, {y}): {got} vs {want}");
        }
    }
    assert!(one_way > 0 && both > 0, "{one_way} one way, {both} both");
}

#[test]
fn a_tiny_assumed_uncertainty_does_not_read_as_none() {
    assert_eq!(Input::Emissivity.format(0.02), "±0.02");
    assert_eq!(Input::Emissivity.format(0.00004), "±0.00004");
    assert_eq!(Input::Emissivity.format(0.00005), "±0.00005");
    assert_eq!(Input::Emissivity.format(0.00012), "±0.00012");
    assert_eq!(Input::Reflected.format(2.0), "±2 K");
    assert_eq!(Input::Humidity.format(0.05), "±5 % points");
    assert_eq!(Input::Humidity.format(0.0000001), "±0.00001 % points");
}

/// A one-pixel float TIFF (20.5 °C) whose ImageDescription claims `count` bytes it doesn't have.
fn tiff_claiming_a_description(count: u32) -> Vec<u8> {
    tiff_described(count, &[])
}

/// A one-pixel float TIFF (20.5 °C) with `text` after the pixel as its ImageDescription, claimed as `count` bytes.
fn tiff_described(count: u32, text: &[u8]) -> Vec<u8> {
    let entries: [(u16, u16, u32, u32); 11] = [
        (256, 3, 1, 1),                                         // width
        (257, 3, 1, 1),                                         // height
        (258, 3, 1, 32),                                        // bits per sample
        (259, 3, 1, 1),                                         // no compression
        (262, 3, 1, 1),                                         // black is zero
        (270, 2, count, if text.is_empty() { 0 } else { 150 }), // ImageDescription, ASCII, after the pixel
        (273, 4, 1, 146),                                       // strip offset: after the header and the directory
        (277, 3, 1, 1),                                         // samples per pixel
        (278, 3, 1, 1),                                         // rows per strip
        (279, 4, 1, 4),                                         // strip byte count
        (339, 3, 1, 3),                                         // float samples
    ];
    let mut b = b"II*\0".to_vec();
    b.extend(8u32.to_le_bytes());
    b.extend(u16::try_from(entries.len()).unwrap().to_le_bytes());
    for (tag, kind, n, value) in entries {
        b.extend(tag.to_le_bytes());
        b.extend(kind.to_le_bytes());
        b.extend(n.to_le_bytes());
        b.extend(value.to_le_bytes());
    }
    b.extend(0u32.to_le_bytes());
    assert_eq!(b.len(), 146);
    b.extend(20.5f32.to_le_bytes());
    b.extend(text);
    b
}

#[test]
fn a_tiff_claiming_a_huge_description_reads_without_reading_it() {
    for count in [500_000_000, u32::MAX] {
        let t = planck_thermogram::plain::read_tiff(&tiff_claiming_a_description(count)).unwrap();
        assert_eq!(t.at(0, 0), Some(20.5), "{count}");
        assert!(planck_thermogram::plain::read_uncertainty_tiff(&tiff_claiming_a_description(count)).is_err());
    }
}

#[test]
fn the_uncertainty_map_is_known_by_its_marker_whatever_follows_it() {
    use planck_thermogram::plain::{UNCERTAINTY_DESCRIPTION, read_tiff, read_uncertainty_tiff};
    let marker = UNCERTAINTY_DESCRIPTION.as_bytes();
    let len = u32::try_from(marker.len()).unwrap();
    let with = |tail: &[u8]| [marker, tail].concat();
    // The marker, then nothing, one NUL, nine NULs, or a count claiming far more than the file holds.
    for (count, text) in [(len, with(b"")), (len + 1, with(b"\0")), (len + 9, with(&[0; 9])), (u32::MAX, with(b"\0"))] {
        let b = tiff_described(count, &text);
        assert!(read_tiff(&b).unwrap_err().to_string().contains("uncertainty map"), "{count}");
        assert_eq!(read_uncertainty_tiff(&b).unwrap().at(0, 0), Some(20.5), "{count}");
        assert!(!planck_thermogram::probe_bytes("u.tif", &b), "passed over in a folder: {count}");
    }
    // Other descriptions, or the marker going on as other text: temperatures.
    for text in [b"ImageJ=1.54\0".to_vec(), with(b" and more\0")] {
        let b = tiff_described(u32::try_from(text.len()).unwrap(), &text);
        assert_eq!(read_tiff(&b).unwrap().at(0, 0), Some(20.5));
        assert!(planck_thermogram::probe_bytes("t.tif", &b));
    }
}

/// [`tiff_described`] in big-endian (MM) byte order.
fn tiff_described_mm(count: u32, text: &[u8]) -> Vec<u8> {
    let le = tiff_described(count, text);
    let mut b = b"MM\0*".to_vec();
    b.extend(8u32.to_be_bytes());
    let n = u16::from_le_bytes([le[8], le[9]]);
    b.extend(n.to_be_bytes());
    for e in le[10..10 + 12 * usize::from(n)].as_chunks::<12>().0 {
        let (tag, kind) = (u16::from_le_bytes([e[0], e[1]]), u16::from_le_bytes([e[2], e[3]]));
        let (count, value) = (u32::from_le_bytes([e[4], e[5], e[6], e[7]]), u32::from_le_bytes([e[8], e[9], e[10], e[11]]));
        b.extend(tag.to_be_bytes());
        b.extend(kind.to_be_bytes());
        b.extend(count.to_be_bytes());
        // A SHORT value sits in the field's first two bytes.
        if kind == 3 {
            b.extend(u16::try_from(value).unwrap().to_be_bytes());
            b.extend([0, 0]);
        } else {
            b.extend(value.to_be_bytes());
        }
    }
    b.extend(0u32.to_be_bytes());
    b.extend(20.5f32.to_be_bytes());
    b.extend(text);
    b
}

#[test]
fn a_big_endian_map_and_a_real_export_are_known_too() {
    use planck_thermogram::plain::{UNCERTAINTY_DESCRIPTION, is_uncertainty_map, read_tiff, uncertainty_tiff_bytes};
    let text = [UNCERTAINTY_DESCRIPTION.as_bytes(), b"\0"].concat();
    let mm = tiff_described_mm(u32::try_from(text.len()).unwrap(), &text);
    assert!(is_uncertainty_map(std::io::Cursor::new(&mm)));
    let other = tiff_described_mm(4, b"abc\0");
    assert_eq!(read_tiff(&other).unwrap().at(0, 0), Some(20.5), "an MM TIFF of temperatures still reads");
    // What planck writes: known, refused as temperatures, and passed over in a folder.
    let t = scene();
    let bytes = uncertainty_tiff_bytes(&t).unwrap();
    assert!(is_uncertainty_map(std::io::Cursor::new(&bytes)));
    assert!(!planck_thermogram::probe_bytes("u.tiff", &bytes));
    assert!(read_tiff(&bytes).is_err());
    assert!(planck_thermogram::probe_bytes("t.tiff", &planck_thermogram::plain::tiff_bytes(&t).unwrap()));
}

#[test]
fn the_surface_humidity_map_is_known_by_its_marker_and_never_read_as_temperatures() {
    use planck_thermogram::plain::{Map, map_of, map_tiff_bytes, read_tiff, read_uncertainty_tiff};
    let t = planck_thermogram::Thermogram::new(2, 1, vec![55.0, 101.5], planck_thermogram::SourceFormat::Tiff).unwrap();
    let b = map_tiff_bytes(&t, Map::SurfaceHumidity).unwrap();
    assert_eq!(map_of(std::io::Cursor::new(&b)), Some(Map::SurfaceHumidity));
    assert!(read_tiff(&b).unwrap_err().to_string().contains("surface humidity map"));
    assert!(read_uncertainty_tiff(&b).is_err());
    assert!(!planck_thermogram::probe_bytes("h.tif", &b));
    let f = map_tiff_bytes(&t, Map::Frsi).unwrap();
    assert_eq!(map_of(std::io::Cursor::new(&f)), Some(Map::Frsi));
    assert!(read_tiff(&f).unwrap_err().to_string().contains("fRsi map"));
    assert!(!planck_thermogram::probe_bytes("f.tif", &f));
    let u = map_tiff_bytes(&t, Map::Uncertainty).unwrap();
    assert_eq!(map_of(std::io::Cursor::new(&u)), Some(Map::Uncertainty));
    assert_eq!(read_uncertainty_tiff(&u).unwrap().at(1, 0), Some(101.5));
}
