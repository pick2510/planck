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

/// The textbook case (an inside climate of 20 °C and 50 %): dew point 9.3 °C, and 80 % at the surface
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

/// The surface temperature at a humidity is the surface humidity inverted, the dew point at 100 %.
#[test]
fn the_surface_at_a_humidity_inverts_the_surface_humidity() {
    for (air, rh) in [(20.0, 50.0), (-10.0, 80.0), (35.0, 30.0), (0.0, 99.0)] {
        let c = Climate::new(air, rh).unwrap();
        for limit in [50.0, 80.0, 95.0, 100.0] {
            let Some(t) = c.surface_at_humidity_c(limit) else { continue };
            assert!((c.surface_humidity_pct(t).unwrap() - limit).abs() < 1e-6, "{air} °C {rh} % at {limit} %: {t}");
            // Above the air's temperature only where the air is more humid than the limit.
            assert_eq!(t > air + 1e-9, limit < rh, "{air} °C {rh} % at {limit} %: {t}");
        }
        assert!((c.surface_at_humidity_c(100.0).unwrap() - c.dew_point_c().unwrap()).abs() < 1e-9);
    }
    let c = Climate::new(20.0, 50.0).unwrap();
    assert_eq!(c.surface_at_humidity_c(0.0), None);
    assert_eq!(c.surface_at_humidity_c(101.0), None);
    assert_eq!(c.surface_at_humidity_c(f64::NAN), None);
    // Above the range: its top, every surface the formula covers (40 °C saturated air reaches 50 % at about 54 °C).
    assert_eq!(Climate::new(40.0, 100.0).unwrap().surface_at_humidity_c(50.0), Some(HIGHEST_C));
    // Below the range: none.
    assert_eq!(Climate::new(-35.0, 5.0).unwrap().surface_at_humidity_c(100.0), None);
}

/// fRsi and the critical temperature (EN ISO 13788's example climate of 20 °C and 50 %, 0 °C outside).
#[test]
fn frsi_and_the_critical_temperature() {
    use planck_thermogram::building::{Building, Limits, check_outside};
    let climate = Climate::new(20.0, 50.0).unwrap();
    let b = Building { climate, outside_c: Some(0.0), limits: Limits::default() };
    assert_eq!(b.frsi(20.0), Some(1.0));
    assert_eq!(b.frsi(0.0), Some(0.0));
    assert_eq!(b.frsi(13.0), Some(0.65));
    assert_eq!(b.frsi(f64::NAN), None);
    let crit = b.critical_c().unwrap();
    assert!((crit - 12.6).abs() < 0.05, "{crit}");
    assert!((b.frsi_min().unwrap() - 0.63).abs() < 0.005, "{:?}", b.frsi_min());
    // An fRsi limit above the humidity's wins; below it, the humidity's.
    let high = Building { limits: Limits::new(80.0, Some(0.75)).unwrap(), ..b };
    assert_eq!(high.critical_c(), Some(15.0));
    let low = Building { limits: Limits::new(80.0, Some(0.5)).unwrap(), ..b };
    assert_eq!(low.critical_c(), Some(crit));
    // Without the outside temperature, no fRsi, and the fRsi limit gives nothing.
    let inside = Building { outside_c: None, ..high };
    assert_eq!((inside.frsi(10.0), inside.frsi_min(), inside.critical_c()), (None, None, Some(crit)));
    // Saturated hot air past the formula's top: everything at risk, no minimum fRsi to tell.
    let sauna = Building { climate: Climate::new(40.0, 100.0).unwrap(), outside_c: Some(0.0), limits: Limits::new(50.0, None).unwrap() };
    assert_eq!((sauna.critical_c(), sauna.frsi_min()), (Some(HIGHEST_C), None));
    // Refused.
    assert!(Limits::new(49.0, None).is_err() && Limits::new(100.5, None).is_err() && Limits::new(f64::NAN, None).is_err());
    assert!(Limits::new(80.0, Some(1.0)).is_err() && Limits::new(80.0, Some(0.0)).is_err() && Limits::new(80.0, Some(f64::NAN)).is_err());
    assert!(check_outside(&climate, 19.5).is_err() && check_outside(&climate, -41.0).is_err() && check_outside(&climate, f64::NAN).is_err());
    assert_eq!(check_outside(&climate, 19.0), Ok(19.0));
}
