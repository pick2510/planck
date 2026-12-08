use planck_thermogram::humidity::{Climate, HIGHEST_C, LOWEST_C, saturation_hpa};

/// Saturation vapour pressure over water (hPa) by Wagner and Pruß (2002, J. Phys. Chem. Ref. Data 31(2), 387–535,
/// the IAPWS saturation equation; from 0 °C up).
fn wagner_pruss(t: f64) -> f64 {
    let (tc, pc) = (647.096, 220_640.0);
    let k = t + 273.15;
    let tau = 1.0 - k / tc;
    let a = [-7.85951783, 1.84408259, -11.7866497, 22.6807411, -15.9618719, 1.80122502];
    let s = a[0] * tau + a[1] * tau.powf(1.5) + a[2] * tau.powi(3) + a[3] * tau.powf(3.5) + a[4] * tau.powi(4) + a[5] * tau.powf(7.5);
    pc * (tc / k * s).exp()
}

/// Over supercooled water (hPa) by Murphy and Koop (2005, Q. J. R. Meteorol. Soc. 131, 1539–1565, their eq. 10).
fn murphy_koop(t: f64) -> f64 {
    let k = t + 273.15;
    let ln = 54.842763 - 6763.22 / k - 4.210 * k.ln()
        + 0.000367 * k
        + (0.0415 * (k - 218.8)).tanh() * (53.878 - 1331.22 / k - 9.44523 * k.ln() + 0.014025 * k);
    ln.exp() / 100.0
}

/// Within the 0.4 % Alduchov and Eskridge give for their fit over its whole range, against the two references.
#[test]
fn saturation_pressure_is_within_the_papers_error_of_the_references() {
    let mut t = LOWEST_C;
    while t <= HIGHEST_C {
        let reference = if t >= 0.0 { wagner_pruss(t) } else { murphy_koop(t) };
        let e = saturation_hpa(t);
        assert!((e - reference).abs() / reference < 0.004, "{t} °C: {e} hPa vs {reference}");
        t += 0.5;
    }
    // The references agree with each other where both hold.
    assert!((wagner_pruss(20.0) - murphy_koop(20.0)).abs() < 0.01);
}

/// The textbook case (EN ISO 13788's inside climate of 20 °C and 50 %): dew point 9.3 °C, and 80 % at the surface
/// (the mould criterion) at 12.6 °C.
#[test]
fn twenty_degrees_and_fifty_percent() {
    let c = Climate::new(20.0, 50.0).unwrap();
    let d = c.dew_point_c().unwrap();
    assert!((d - 9.26).abs() < 0.05, "{d}");
    let s = c.surface_humidity_pct(12.6).unwrap();
    assert!((s - 80.0).abs() < 0.3, "{s}");
    assert!((c.surface_humidity_pct(20.0).unwrap() - 50.0).abs() < 1e-9, "at the air's temperature, the air's");
}

#[test]
fn at_the_dew_point_the_surface_is_saturated() {
    for (t, rh) in [(20.0, 50.0), (-10.0, 80.0), (35.0, 20.0), (5.0, 100.0)] {
        let c = Climate::new(t, rh).unwrap();
        let d = c.dew_point_c().unwrap();
        assert!((c.surface_humidity_pct(d).unwrap() - 100.0).abs() < 1e-9, "{t} °C {rh} %: dew point {d}");
        assert!(c.surface_humidity_pct(d - 1.0).unwrap() > 100.0, "colder than the dew point: condenses");
    }
    // Saturated air: its dew point is its temperature, at the range's ends too (rounding put 50 °C's above it).
    for t in [-40.0, 5.0, 50.0] {
        assert!((Climate::new(t, 100.0).unwrap().dew_point_c().unwrap() - t).abs() < 1e-9, "{t}");
    }
    let mut t = LOWEST_C;
    while t <= HIGHEST_C {
        assert!(Climate::new(t, 100.0).unwrap().dew_point_c().is_some(), "{t}");
        t += 0.01;
    }
}

#[test]
fn outside_the_formulas_range_there_is_none() {
    assert!(Climate::new(50.5, 50.0).is_err());
    assert!(Climate::new(-41.0, 50.0).is_err());
    assert!(Climate::new(f64::NAN, 50.0).is_err());
    for rh in [0.0, -1.0, 100.5, f64::NAN, f64::INFINITY] {
        assert!(Climate::new(20.0, rh).is_err(), "{rh}");
    }
    // Dry cold air: its dew point is below −40 °C; so is that of air so dry its humidity rounds to nothing.
    assert_eq!(Climate::new(-30.0, 5.0).unwrap().dew_point_c(), None);
    for rh in [1e-323, 1e-300, f64::MIN_POSITIVE] {
        assert_eq!(Climate::new(20.0, rh).unwrap().dew_point_c(), None, "{rh}");
    }
    let c = Climate::new(20.0, 50.0).unwrap();
    for s in [-40.5, 50.5, f64::NAN, f64::NEG_INFINITY] {
        assert_eq!(c.surface_humidity_pct(s), None, "{s}");
    }
}
