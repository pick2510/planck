//! Verification of the radiometry against values computed independently of planck's code (docs/radiometry.md).
//!
//! - Worked examples: one test per correction, against numbers printed by `docs/radiometry-reference.py`.
//! - Round trips: synthetic scenes (known object, emissivity, surroundings, air, window) through a second
//!   implementation of the measurement equation ([`reference`]) and back through planck, over a grid of conditions.
//! - Files: temperatures read from generated files equal the reference for the stored raw values.
//! - Bounds: every result is a temperature above absolute zero or a stated absence, never infinite or silent.
//! - Sensitivity: the table in docs/radiometry.md is what planck computes.

use crate::fixture::{Builder, Irb};
use planck_thermogram::radiometry::{Calibration, TABLE_LEN, TablePoint};
use planck_thermogram::{Radiometry, Thermogram};

/// The test fixture's long-wave fitted curve (B = 1430.9 K, about 10 µm).
const CURVE: Calibration = Calibration::Planck { r1: 16716.381, r2: 0.018422224, b: 1430.9, f: 1.0, o: -1351.0 };
/// The test fixture's atmosphere constants: X, α1, α2, β1, β2.
const AIR: (f64, f64, f64, f64, f64) = (1.9, 0.006569, 0.01262, -0.002276, -0.00667);
/// The test fixture's InfraTec-style table: raw values at black-body kelvin, linear in radiance at 12 µm.
const TABLE: [(f64, f64); 5] = [(16000.0, 232.0), (21000.0, 262.0), (25000.0, 282.0), (32000.0, 313.0), (47000.0, 373.0)];

fn table() -> Calibration {
    let mut points = [TablePoint::default(); TABLE_LEN];
    for (p, &(raw, kelvin)) in points.iter_mut().zip(&TABLE) {
        *p = TablePoint { raw, kelvin };
    }
    Calibration::Table { points, len: TABLE.len(), wavelength_um: 12.0 }
}

/// Parameters with no air and no window: only emissivity and reflection act.
fn plain(calibration: Calibration, emissivity: f64, reflected_c: f64) -> Radiometry {
    Radiometry {
        calibration,
        emissivity,
        distance_m: 0.0,
        reflected_c,
        atmosphere_c: 20.0,
        humidity: 0.5,
        window_c: 20.0,
        window_transmission: 1.0,
        atm_alpha1: 0.0,
        atm_alpha2: 0.0,
        atm_beta1: 0.0,
        atm_beta2: 0.0,
        atm_x: 1.0,
    }
}

fn with_air(r: Radiometry, distance_m: f64, humidity: f64, atmosphere_c: f64) -> Radiometry {
    let (x, a1, a2, b1, b2) = AIR;
    Radiometry { distance_m, humidity, atmosphere_c, atm_x: x, atm_alpha1: a1, atm_alpha2: a2, atm_beta1: b1, atm_beta2: b2, ..r }
}

/// Air whose transmission over `distance_m` is exactly `tau` (one band, no humidity term).
fn with_tau(r: Radiometry, tau: f64, distance_m: f64) -> Radiometry {
    Radiometry { distance_m, atm_x: 1.0, atm_alpha1: -tau.ln() / distance_m.sqrt(), atm_alpha2: 0.0, atm_beta1: 0.0, atm_beta2: 0.0, ..r }
}

fn close(got: f64, want: f64, tol: f64, what: &str) {
    assert!((got - want).abs() <= tol, "{what}: {got} vs {want} (tolerance {tol})");
}

/// A second implementation of docs/radiometry.md, written from the equations and not from `radiometry.rs`: the
/// forward measurement equation term by term, and its solution for the object in reverse order.
mod reference {
    use super::{AIR, TABLE};

    const K: f64 = 273.15;
    const C2: f64 = 14_387.77;

    /// How a black body's temperature maps to signal and back, and signal to raw value and back.
    #[derive(Clone, Copy)]
    pub enum Cal {
        Curve { r1: f64, r2: f64, b: f64, f: f64, o: f64 },
        Table,
    }

    impl Cal {
        pub fn w(self, c: f64) -> f64 {
            match self {
                Cal::Curve { r1, r2, b, f, o } => r1 / (r2 * ((b / (c + K)).exp() - f)) - o,
                Cal::Table => radiance(c + K),
            }
        }

        pub fn t(self, s: f64) -> f64 {
            match self {
                Cal::Curve { r1, r2, b, f, o } => b / (r1 / (r2 * (s + o)) + f).ln() - K,
                Cal::Table => C2 / (12.0 * (1.0 / s + 1.0).ln()) - K,
            }
        }

        /// The raw value for a signal; `None` outside the table.
        pub fn raw(self, s: f64) -> Option<f64> {
            match self {
                Cal::Curve { .. } => Some(s),
                Cal::Table => {
                    let pts: Vec<(f64, f64)> = TABLE.iter().map(|&(r, k)| (radiance(k), r)).collect();
                    lerp(&pts, s)
                }
            }
        }

        /// The signal for a raw value; `None` outside the table.
        pub fn signal(self, raw: f64) -> Option<f64> {
            match self {
                Cal::Curve { .. } => Some(raw),
                Cal::Table => {
                    let pts: Vec<(f64, f64)> = TABLE.iter().map(|&(r, k)| (r, radiance(k))).collect();
                    lerp(&pts, raw)
                }
            }
        }
    }

    fn radiance(k: f64) -> f64 {
        1.0 / ((C2 / (12.0 * k)).exp() - 1.0)
    }

    fn lerp(pts: &[(f64, f64)], x: f64) -> Option<f64> {
        let first = pts.first()?.0;
        let last = pts.last()?.0;
        let slack = (last - first) * 1e-9;
        if x < first - slack || x > last + slack {
            return None;
        }
        let seg = pts.windows(2).find(|w| x <= w[1].0).unwrap_or(&pts[pts.len() - 2..]);
        let ((x0, y0), (x1, y1)) = (seg[0], seg[1]);
        Some(y0 + (y1 - y0) * (x - x0) / (x1 - x0))
    }

    /// Atmospheric transmission of the fixture's air (the two-band model).
    pub fn tau(d: f64, rh: f64, t_air: f64) -> f64 {
        let (x, a1, a2, b1, b2) = AIR;
        let h = rh * (1.5587 + 0.06939 * t_air - 0.00027816 * t_air.powi(2) + 0.00000068455 * t_air.powi(3)).exp();
        x * (-d.sqrt() * (a1 + b1 * h.sqrt())).exp() + (1.0 - x) * (-d.sqrt() * (a2 + b2 * h.sqrt())).exp()
    }

    /// A scene: what lies in front of the camera.
    #[derive(Clone, Copy, Debug)]
    pub struct Scene {
        pub object: f64,
        pub eps: f64,
        pub refl: f64,
        pub air: f64,
        pub tau: f64,
        pub window: f64,
        pub window_c: f64,
    }

    /// The signal the camera receives: the object and its reflection, through the first half of the air, the
    /// window (passing `window`, emitting the rest), and the second half of the air (each half `√τ`).
    pub fn signal(cal: Cal, s: &Scene) -> f64 {
        let at_object = s.eps * cal.w(s.object) + (1.0 - s.eps) * cal.w(s.refl);
        if s.window == 1.0 {
            return s.tau * at_object + (1.0 - s.tau) * cal.w(s.air);
        }
        let half = s.tau.sqrt();
        let at_window = half * at_object + (1.0 - half) * cal.w(s.air);
        let behind_window = s.window * at_window + (1.0 - s.window) * cal.w(s.window_c);
        half * behind_window + (1.0 - half) * cal.w(s.air)
    }

    /// The object temperature for a signal, peeling the layers off in reverse.
    pub fn object(cal: Cal, signal: f64, s: &Scene) -> f64 {
        let at_object = if s.window == 1.0 {
            (signal - (1.0 - s.tau) * cal.w(s.air)) / s.tau
        } else {
            let half = s.tau.sqrt();
            let behind_window = (signal - (1.0 - half) * cal.w(s.air)) / half;
            let at_window = (behind_window - (1.0 - s.window) * cal.w(s.window_c)) / s.window;
            (at_window - (1.0 - half) * cal.w(s.air)) / half
        };
        cal.t((at_object - (1.0 - s.eps) * cal.w(s.refl)) / s.eps)
    }
}

use reference::{Cal, Scene};

const REF_CURVE: Cal = Cal::Curve { r1: 16716.381, r2: 0.018422224, b: 1430.9, f: 1.0, o: -1351.0 };

// ---- Worked examples: numbers from docs/radiometry-reference.py ----

#[test]
fn the_emissivity_correction_matches_the_worked_example() {
    let r = plain(CURVE, 0.7, 20.0);
    close(r.converter().raw(60.0), 12213.4497, 1e-4, "raw of 60 °C");
    close(r.converter().celsius(15000.0), 82.4623144, 1e-6, "object at raw 15000");
    // ε = 1 is a black body: the raw value is the calibration's.
    let black = plain(CURVE, 1.0, 20.0);
    close(black.converter().celsius(15000.0), black.celsius_from_raw(15000.0), 1e-9, "black body");
}

#[test]
fn the_reflected_temperature_correction_matches_the_worked_example() {
    for (refl, raw, object) in [(-10.0, 11321.2306, 89.0260826), (80.0, 14949.8008, 60.4366955)] {
        let r = plain(CURVE, 0.7, refl);
        close(r.converter().raw(60.0), raw, 1e-4, &format!("raw of 60 °C, reflected {refl} °C"));
        close(r.converter().celsius(15000.0), object, 1e-6, &format!("object at raw 15000, reflected {refl} °C"));
    }
}

#[test]
fn the_atmospheric_transmission_matches_the_worked_example() {
    let base = plain(CURVE, 0.95, 20.0);
    for (d, tau) in [(1.0, 0.992594585), (10.0, 0.976146996), (30.0, 0.957863305), (100.0, 0.920050727)] {
        close(with_air(base, d, 0.6, 25.0).transmission(d), tau, 1e-9, &format!("τ at {d} m"));
    }
    let r = with_air(base, 30.0, 0.6, 25.0);
    close(r.converter().raw(80.0), 16614.6359, 1e-4, "raw of 80 °C at 30 m");
    close(r.converter().celsius(15000.0), 70.2404138, 1e-6, "object at raw 15000, 30 m");
    // No coefficients: the air lets everything through, whatever the distance.
    assert_eq!(plain(CURVE, 0.95, 20.0).transmission(1000.0), 1.0);
}

#[test]
fn the_external_window_correction_matches_the_worked_example() {
    let r = Radiometry { window_transmission: 0.6, window_c: 35.0, ..with_air(plain(CURVE, 0.95, 20.0), 30.0, 0.6, 25.0) };
    close(r.converter().raw(80.0), 14025.2626, 1e-4, "raw of 80 °C behind a window");
    close(r.converter().celsius(15000.0), 89.2554069, 1e-6, "object at raw 15000 behind a window");
}

#[test]
fn the_calibration_table_matches_the_worked_example() {
    let r = plain(table(), 0.9, 20.0);
    close(r.converter().raw(30.0), 29377.37, 1e-4, "raw of 30 °C");
    close(r.converter().celsius(30000.0), 32.9118912, 1e-6, "object at raw 30000");
}

// ---- Round trips over synthetic scenes ----

/// Scenes over the conditions planck is used in, and well past them: −40 to 500 °C, emissivity 1 down to 0.1,
/// surroundings colder and warmer than the object, no air to 100 m of humid air, no window to one passing 30 %.
fn scenes() -> Vec<Scene> {
    let mut out = Vec::new();
    for object in [-40.0, -10.0, 0.0, 20.0, 37.0, 60.0, 100.0, 250.0, 500.0] {
        for eps in [1.0, 0.95, 0.7, 0.3, 0.1] {
            for refl in [-20.0, 20.0, 60.0] {
                for (d, rh, air) in [(0.0, 0.5, 20.0), (1.0, 0.3, -10.0), (10.0, 0.8, 25.0), (100.0, 0.8, 35.0)] {
                    for (window, window_c) in [(1.0, 20.0), (0.8, 10.0), (0.3, 40.0)] {
                        let tau = if d == 0.0 { 1.0 } else { reference::tau(d, rh, air) };
                        out.push(Scene { object, eps, refl, air, tau, window, window_c });
                    }
                }
            }
        }
    }
    out
}

/// planck's parameters for a scene, with air reproducing the scene's transmission.
fn radiometry(calibration: Calibration, s: &Scene) -> Radiometry {
    let r = Radiometry { window_transmission: s.window, window_c: s.window_c, ..plain(calibration, s.eps, s.refl) };
    let r = Radiometry { atmosphere_c: s.air, ..r };
    if s.tau == 1.0 { r } else { with_tau(r, s.tau, 10.0) }
}

#[test]
fn synthetic_scenes_come_back_within_a_thousandth_of_a_kelvin() {
    let mut checked = 0;
    for (cal, reference) in [(CURVE, REF_CURVE), (table(), Cal::Table)] {
        for s in scenes() {
            let Some(raw) = reference.raw(reference::signal(reference, &s)) else { continue };
            let r = radiometry(cal, &s);
            assert!(r.problem().is_none(), "{s:?}: {:?}", r.problem());
            let conv = r.converter();
            // Forward: planck's raw value for the object is the reference's.
            close(conv.raw(s.object), raw, 1e-9 * raw.abs().max(1.0), &format!("raw for {s:?}"));
            // Back: the object temperature for that raw value is the object's.
            close(conv.celsius(raw), s.object, 0.001, &format!("object for {s:?}"));
            checked += 1;
        }
    }
    // The table covers −41 to 100 °C black-body; scenes past it in raw value are skipped, the rest are checked.
    assert!(checked > 2900, "{checked} scenes checked");
}

#[test]
fn the_atmosphere_model_stays_physical_up_to_500_m_in_ordinary_air() {
    // With the fixture's (typical) constants the second band's coefficient is negative (1 − X < 0) and its
    // exponent grows with humidity; far enough away τ rises or falls below 0 (from about 870 m in saturated air
    // at 40 °C). Up to 500 m from −20 to 40 °C at any humidity it falls with distance and stays within 0..1.
    let r = with_air(plain(CURVE, 0.95, 20.0), 0.0, 0.0, 0.0);
    for air in [-20.0, 0.0, 20.0, 30.0, 40.0] {
        for humidity in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let r = Radiometry { atmosphere_c: air, humidity, ..r };
            let mut last = 1.0;
            for d in 0..=500 {
                let tau = r.transmission(f64::from(d));
                assert!(tau > 0.0 && tau <= last, "{air} °C, {humidity}, {d} m: {tau} after {last}");
                close(tau, reference::tau(f64::from(d), humidity, air), 1e-12, "τ");
                last = tau;
            }
        }
    }
    // Past that, planck keeps τ within 0..1, and refuses air that lets nothing through.
    let saturated = Radiometry { atmosphere_c: 40.0, humidity: 1.0, distance_m: 2000.0, ..r };
    assert_eq!(saturated.transmission(2000.0), 0.0);
    assert!(saturated.problem().is_some_and(|p| p.starts_with("hardly any")));
}

#[test]
fn a_curves_scale_and_offset_do_not_change_what_a_parameter_change_does() {
    // The measurement equation's weights add up to 1, so for a given scene only B and F shape the result of
    // reading it with other parameters (docs/radiometry.md, 2): the sensitivity table holds for any R1, R2, O.
    let other = Calibration::Planck { r1: 401_000.0, r2: 0.7, b: 1430.9, f: 1.0, o: 2500.0 };
    for s in scenes() {
        let (a, b) = (radiometry(CURVE, &s), radiometry(other, &s));
        let (raw_a, raw_b) = (a.converter().raw(s.object), b.converter().raw(s.object));
        let read = |r: Radiometry, raw: f64| {
            Radiometry { emissivity: (r.emissivity - 0.05).max(0.05), reflected_c: r.reflected_c + 7.0, ..r }.converter().celsius(raw)
        };
        let (ta, tb) = (read(a, raw_a), read(b, raw_b));
        assert_eq!(ta.is_nan(), tb.is_nan(), "{s:?}: {ta} vs {tb}");
        if ta.is_finite() {
            close(tb, ta, 1e-6 * ta.abs().max(1.0), &format!("{s:?}"));
        }
    }
}

#[test]
fn transmission_of_a_scene_is_what_the_parameters_give() {
    let s = Scene { object: 0.0, eps: 1.0, refl: 0.0, air: 0.0, tau: 0.8, window: 1.0, window_c: 0.0 };
    close(radiometry(CURVE, &s).transmission(10.0), 0.8, 1e-12, "τ");
}

// ---- Files ----

#[test]
fn a_radiometric_jpeg_gives_the_reference_temperature_of_each_stored_raw_value() {
    let b = Builder { realistic_atmosphere: true, ..Builder::gradient(24, 16, -20.0, 120.0) };
    let t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let r = b.radiometry();
    let s = Scene {
        object: 0.0,
        eps: r.emissivity,
        refl: r.reflected_c,
        air: r.atmosphere_c,
        tau: reference::tau(r.distance_m, r.humidity, r.atmosphere_c),
        window: 1.0,
        window_c: 20.0,
    };
    for y in 0..16 {
        for x in 0..24 {
            let raw = f64::from(t.raw_at(x, y).unwrap());
            let want = reference::object(REF_CURVE, raw, &s);
            // Temperatures are kept as f32: a few µK at these values.
            close(f64::from(t.at(x, y).unwrap()), want, 0.001, &format!("({x},{y})"));
            // The stored raw value is the object's rounded to a whole number: within half a raw step.
            let step = (reference::object(REF_CURVE, raw + 0.5, &s) - reference::object(REF_CURVE, raw - 0.5, &s)).abs();
            close(f64::from(t.at(x, y).unwrap()), f64::from(b.celsius_at(x, y)), step / 2.0 + 0.001, &format!("({x},{y}) vs scene"));
        }
    }
}

#[test]
fn pixels_outside_an_irb_table_are_named_also_when_other_stored_values_are_unusable() {
    let mut irb = Irb { emissivity: 0.0, ..Irb::ramp(10, 1) };
    irb.raw[0] = 100;
    let mut t = Thermogram::from_bytes(&irb.bytes()).unwrap();
    let notes = &t.metadata.notes;
    assert!(notes.iter().any(|n| n == "1 pixel lies outside the calibration table: no temperature there"), "{notes:?}");
    assert!(notes.iter().any(|n| n.starts_with("stored emissivity")), "{notes:?}");
    // Corrected, the other pixels get temperatures; the one outside the table stays without.
    let r = Radiometry { emissivity: 0.9, ..t.metadata.radiometry.unwrap() };
    t.set_radiometry(r);
    assert_eq!((t.without_temperature(), t.outside_calibration()), (1, 1));
}

#[test]
fn an_irb_file_gives_the_reference_temperature_of_each_stored_raw_value() {
    let irb = Irb::ramp(40, 2);
    let mut t = Thermogram::from_bytes(&irb.bytes()).unwrap();
    for eps in [1.0, 0.9, 0.5] {
        let mut r = t.metadata.radiometry.unwrap();
        r.emissivity = eps;
        t.set_radiometry(r);
        let s = Scene { object: 0.0, eps, refl: r.reflected_c, air: 20.0, tau: 1.0, window: 1.0, window_c: 20.0 };
        for x in 0..40 {
            let raw = f64::from(t.raw_at(x, 0).unwrap());
            let want = reference::object(Cal::Table, Cal::Table.signal(raw).unwrap(), &s);
            // Where the reference has no temperature (less signal than the reflection alone), planck has none.
            match t.at(x, 0) {
                Some(got) => close(f64::from(got), want, 0.001, &format!("x {x}, ε {eps}")),
                None => assert!(want.is_nan(), "x {x}, ε {eps}: none, the reference has {want}"),
            }
        }
    }
}

// ---- Bounds ----

/// Every temperature is above absolute zero or absent (NaN); none is infinite.
fn defined(t: f64) -> bool {
    t.is_nan() || (t.is_finite() && t > -273.15)
}

#[test]
fn parameters_that_cannot_give_temperatures_are_refused_with_a_reason() {
    let ok = plain(CURVE, 0.95, 20.0);
    let cases = [
        (Radiometry { emissivity: 0.0, ..ok }, "emissivity"),
        (Radiometry { emissivity: -0.1, ..ok }, "emissivity"),
        (Radiometry { emissivity: 1.01, ..ok }, "emissivity"),
        (Radiometry { emissivity: f64::NAN, ..ok }, "emissivity"),
        (Radiometry { reflected_c: -273.15, ..ok }, "reflected temperature"),
        (Radiometry { reflected_c: f64::INFINITY, ..ok }, "reflected temperature"),
        (Radiometry { window_transmission: 0.0, ..ok }, "window transmission"),
        (Radiometry { window_transmission: 0.5, window_c: -300.0, ..ok }, "window temperature"),
        (Radiometry { atmosphere_c: f64::NAN, ..with_air(ok, 10.0, 0.5, 20.0) }, "air temperature"),
        // Air that lets (almost) nothing through: the object cannot be told apart from rounding.
        (with_tau(ok, 1e-17, 10.0), "= 9.5e-18; air transmission 0.000 at 10 m"),
        (Radiometry { window_transmission: 1e-17, ..ok }, "= 9.5e-18; air transmission 1.000 at 0 m"),
        (Radiometry { emissivity: 1e-17, ..ok }, "hardly any of the object's radiation reaches the camera (emissivity × air"),
        (plain(Calibration::Planck { r1: 0.0, r2: 1.0, b: 1430.0, f: 1.0, o: 0.0 }, 0.95, 20.0), "calibration"),
        (plain(Calibration::Planck { r1: 1.0, r2: 1.0, b: -1.0, f: 1.0, o: 0.0 }, 0.95, 20.0), "calibration"),
    ];
    for (r, why) in cases {
        let p = r.problem();
        assert!(p.as_deref().is_some_and(|p| p.contains(why)), "{why}: {p:?}");
    }
    assert!(ok.problem().is_none());
}

#[test]
fn every_raw_value_gives_a_temperature_above_absolute_zero_or_none() {
    let conditions = [
        plain(CURVE, 0.95, 20.0),
        plain(CURVE, 1e-6, 20.0),
        plain(CURVE, 0.1, 500.0),
        plain(CURVE, 0.95, -273.0),
        with_tau(plain(CURVE, 0.95, 20.0), 1e-9, 10.0),
        Radiometry { window_transmission: 1e-9, window_c: 100.0, ..plain(CURVE, 0.95, 20.0) },
        with_air(plain(CURVE, 0.95, 20.0), 1000.0, 0.5, 20.0),
        plain(table(), 0.95, 20.0),
        plain(table(), 0.1, 60.0),
        // Curves with F above and below 1: no temperature from beyond the pole, none past the curve's top.
        plain(Calibration::Planck { r1: 16716.381, r2: 0.018422224, b: 1430.9, f: 1.5, o: -1351.0 }, 0.01, 150.0),
        plain(Calibration::Planck { r1: 16716.381, r2: 0.018422224, b: 1430.9, f: 0.5, o: -1351.0 }, 0.95, 20.0),
        // Negative scale (R1/R2 < 0), with F at and above 1: the curve is turned upside down.
        plain(Calibration::Planck { r1: -16716.381, r2: 0.018422224, b: 1430.9, f: 1.0, o: -30000.0 }, 0.95, 20.0),
        plain(Calibration::Planck { r1: -16716.381, r2: 0.018422224, b: 1430.9, f: 1.5, o: -30000.0 }, 0.95, 20.0),
        // Hostile constants: temperatures beyond f64's reach or at absolute zero are none.
        plain(Calibration::Planck { r1: 1.0, r2: 1.0, b: 1e300, f: 1.0, o: 0.0 }, 0.95, 20.0),
        plain(Calibration::Planck { r1: 1.0, r2: 1.0, b: 1e-300, f: 1.0, o: 0.0 }, 0.95, 20.0),
    ];
    for r in conditions {
        assert!(r.problem().is_none(), "{:?}", r.problem());
        let conv = r.converter();
        // Where there is a temperature, it moves with the raw value in one direction: up, unless the curve's scale
        // R1/R2 is negative.
        let falling = matches!(r.calibration, Calibration::Planck { r1, r2, .. } if r1 / r2 < 0.0);
        let mut last = None;
        let mut with_temperature = 0;
        for raw in 0..=65535 {
            let t = conv.celsius(f64::from(raw));
            assert!(defined(t), "raw {raw} → {t} with {r:?}");
            if !t.is_nan() {
                if let Some(l) = last {
                    assert!(if falling { t <= l } else { t >= l }, "raw {raw}: {t} after {l} with {r:?}");
                }
                last = Some(t);
                with_temperature += 1;
            }
        }
        if falling {
            assert!(with_temperature > 1000, "{with_temperature} raw values with a temperature, {r:?}");
        }
    }
}

#[test]
fn a_curve_with_a_negative_scale_still_gives_temperatures() {
    // R1/R2 < 0 turns the curve upside down; the inversion follows it.
    let r = plain(Calibration::Planck { r1: -1.0, r2: 1.0, b: 1000.0, f: 1.0, o: 0.0 }, 1.0, 20.0);
    close(r.celsius_from_raw(r.raw_from_celsius(20.0)), 20.0, 1e-9, "black body");
    close(r.converter().celsius(r.converter().raw(60.0)), 60.0, 1e-9, "object");
    // With F > 1 too, and still nothing from beyond the pole: a signal past the curve's zero has no temperature.
    let r = plain(Calibration::Planck { r1: -1.0, r2: 1.0, b: 1000.0, f: 1.5, o: 0.0 }, 1.0, 20.0);
    close(r.celsius_from_raw(r.raw_from_celsius(20.0)), 20.0, 1e-9, "F 1.5");
    assert!(r.celsius_from_raw(0.5).is_nan() && r.celsius_from_raw(5.0).is_nan());
    // With F < 1 the limit for infinite temperature, R1 / (R2·(1 − F)) − O = −2 here, bounds the curve from below.
    let r = plain(Calibration::Planck { r1: -1.0, r2: 1.0, b: 1000.0, f: 0.5, o: 0.0 }, 1.0, 20.0);
    close(r.celsius_from_raw(-1.0), 1000.0 / 1.5f64.ln() - 273.15, 1e-9, "above the limit");
    assert!(r.celsius_from_raw(-2.0).is_nan() && r.celsius_from_raw(-3.0).is_nan(), "at and below the limit");
}

#[test]
fn temperatures_past_floating_point_or_at_absolute_zero_are_none() {
    // An overflowing B, and a B so small the temperature rounds to 0 K.
    let huge = plain(Calibration::Planck { r1: 1.0, r2: 1.0, b: 1e308, f: 1.0, o: 0.0 }, 0.95, 20.0);
    assert!(huge.converter().celsius(2.0).is_nan());
    let tiny = plain(Calibration::Planck { r1: 100.0, r2: 1.0, b: f64::from_bits(1), f: 0.5, o: 0.0 }, 0.95, 20.0);
    assert!(tiny.converter().celsius(11.0).is_nan());
}

#[test]
fn a_raw_value_the_reflection_alone_exceeds_has_no_temperature() {
    // Hot surroundings, low emissivity: a cold object's signal is less than the reflection alone gives.
    let r = plain(CURVE, 0.3, 80.0);
    let reflection_alone = 0.7 * r.raw_from_celsius(80.0) + 0.3 * r.raw_from_celsius(-273.0);
    assert!(r.converter().celsius(reflection_alone - 10.0).is_nan());
    assert!(r.converter().celsius(reflection_alone + 10.0).is_finite());
    // The table says nothing outside its points.
    let t = plain(table(), 1.0, 20.0);
    assert!(t.converter().celsius(15999.0).is_nan() && t.converter().celsius(47001.0).is_nan());
}

#[test]
fn pixels_left_without_a_temperature_are_counted_and_named() {
    // Low emissivity and warm surroundings leave the image's cold end without temperatures.
    let b = Builder { stored_emissivity: Some(0.1), ..Builder::gradient(10, 1, -40.0, 60.0) };
    let mut t = Thermogram::from_bytes(&b.jpeg()).unwrap();
    let n = t.without_temperature();
    assert!(n > 0 && n < 10, "{n}");
    assert!(t.metadata.notes.iter().any(|m| m == &format!("{n} pixels have no temperature with the stored parameters")), "{:?}", t.metadata.notes);
    let mut r = t.metadata.radiometry.unwrap();
    r.emissivity = 0.95;
    t.set_radiometry(r);
    assert_eq!(t.without_temperature(), 0);
}

// ---- Sensitivity ----

/// How much the object temperature moves per step of each parameter, by central differences through planck's
/// converter: the scene's raw value is fixed, one parameter changes by ±half a step.
fn sensitivity_table() -> String {
    let tau = 0.95;
    let base = |eps: f64| with_tau(plain(CURVE, eps, 20.0), tau, 10.0);
    let mut out = String::from("| Object | ε | ε +0.01 | T_refl +1 K | T_atm +1 K | τ +0.01 |\n|---:|---:|---:|---:|---:|---:|\n");
    for object in [0.0, 20.0, 50.0, 100.0, 300.0] {
        for eps in [0.95, 0.7, 0.3] {
            let r = base(eps);
            let raw = r.converter().raw(object);
            let diff = |change: &dyn Fn(Radiometry, f64) -> Radiometry, step: f64| {
                let at = |h: f64| change(r, h).converter().celsius(raw);
                at(step / 2.0) - at(-step / 2.0)
            };
            let d_eps = diff(&|r, h| Radiometry { emissivity: r.emissivity + h, ..r }, 0.01);
            let d_refl = diff(&|r, h| Radiometry { reflected_c: r.reflected_c + h, ..r }, 1.0);
            let d_atm = diff(&|r, h| Radiometry { atmosphere_c: r.atmosphere_c + h, ..r }, 1.0);
            let d_tau = diff(&|r, h| with_tau(r, tau + h, 10.0), 0.01);
            // Rounded to a thousandth of a kelvin, without a sign on zero.
            let k = |v: f64| match (v * 1000.0).round() / 1000.0 {
                0.0 => "0.000 K".to_owned(),
                v => format!("{v:+.3} K"),
            };
            out += &format!("| {object} °C | {eps} | {} | {} | {} | {} |\n", k(d_eps), k(d_refl), k(d_atm), k(d_tau));
        }
    }
    out
}

#[test]
fn the_sensitivity_table_in_the_docs_is_what_planck_computes() {
    let docs = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/radiometry.md")).unwrap();
    let (begin, end) = ("<!-- sensitivity:begin -->\n", "<!-- sensitivity:end -->");
    let start = docs.find(begin).expect("begin marker") + begin.len();
    let stop = docs[start..].find(end).expect("end marker") + start;
    let want = sensitivity_table();
    assert!(docs[start..stop] == want, "docs/radiometry.md's sensitivity table is out of date; it should read:\n{want}");
}

#[test]
fn parameters_are_their_own_key_even_with_a_number_that_is_none() {
    let t = Thermogram::from_bytes(&Irb::ramp(40, 2).bytes()).unwrap();
    let r = t.metadata.radiometry.unwrap();
    // An unused field without a number: never equal as numbers, the same as a key.
    let odd = Radiometry { atmosphere_c: f64::NAN, ..r };
    assert_ne!(odd, odd);
    assert_eq!(odd.key(), odd.key());
    // Any number changed, however little: another key.
    assert_ne!(r.key(), Radiometry { emissivity: r.emissivity + f64::EPSILON, ..r }.key());
    assert_ne!(r.key(), odd.key());
    assert_eq!(r.key(), Radiometry { ..r }.key());
    // Compared so: the same as itself, not as other parameters; missing only as missing.
    assert!(odd.same(&odd) && r.same(&r) && !r.same(&odd) && !odd.same(&r));
    assert!(Radiometry::same_or_none(Some(&odd), Some(&odd)) && Radiometry::same_or_none(None, None));
    assert!(!Radiometry::same_or_none(Some(&r), None) && !Radiometry::same_or_none(None, Some(&r)));
}
