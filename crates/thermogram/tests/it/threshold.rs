//! Alarm thresholds: which side of a limit a reading lies on, allowing for its uncertainty, and the measurements a
//! threshold checks as some are removed.

use planck_thermogram::difference::Stat;
use planck_thermogram::measure::{Measurement, Reading, Shape};
use planck_thermogram::threshold::{On, Threshold, Uncertainty, Verdict, When, check_limit, check_only};
use planck_thermogram::uncertainty::{Budget, ReadingBudget};
use planck_thermogram::{SourceFormat, Thermogram};

/// A 4 × 1 box over 10, 20, 30 and 40 °C: min 10, max 40, mean and median 25.
fn reading() -> Reading {
    let t = Thermogram::new(4, 1, vec![10.0, 20.0, 30.0, 40.0], SourceFormat::Tiff).unwrap();
    let m = Measurement { label: "Bx1".into(), shape: Shape::Area { x: 0.0, y: 0.0, w: 4.0, h: 1.0 }, parameters: None };
    let r = m.read(&t).unwrap();
    assert_eq!((r.min, r.max, r.mean, r.median), (10.0, 40.0, 25.0, 25.0), "the premise");
    r
}

fn threshold(when: When, limit_c: f64, of: Stat) -> Threshold {
    Threshold { name: "T1".into(), when, limit: limit_c, of, only: None, on: On::Temperature }
}

fn budget(min: f64, max: f64, mean: f64) -> ReadingBudget {
    let b = |k| Budget { combined_k: k, contributions: Vec::new() };
    ReadingBudget { min: b(min), max: b(max), mean: b(mean) }
}

#[test]
fn a_reading_past_the_limit_crosses_it_and_one_at_the_limit_is_clear() {
    let r = reading();
    let none = Uncertainty::None;
    // Above: the maximum (40) past 39 crosses, at 40 it does not.
    assert_eq!(threshold(When::Above, 39.0, Stat::Max).verdict(Some(&r), none, None), Verdict::Crossed);
    assert_eq!(threshold(When::Above, 40.0, Stat::Max).verdict(Some(&r), none, None), Verdict::Clear);
    // Below: the minimum (10) under 11 crosses, at 10 it does not.
    assert_eq!(threshold(When::Below, 11.0, Stat::Min).verdict(Some(&r), none, None), Verdict::Crossed);
    assert_eq!(threshold(When::Below, 10.0, Stat::Min).verdict(Some(&r), none, None), Verdict::Clear);
    // The statistic it is told to check: the mean (25) is under 30 though the maximum is not.
    assert_eq!(threshold(When::Above, 30.0, Stat::Mean).verdict(Some(&r), none, None), Verdict::Clear);
    assert_eq!(threshold(When::Above, 30.0, Stat::Max).verdict(Some(&r), none, None), Verdict::Crossed);
    assert_eq!(threshold(When::Below, 26.0, Stat::Median).verdict(Some(&r), none, None), Verdict::Crossed);
    // No temperature: nothing to check.
    assert_eq!(threshold(When::Above, 0.0, Stat::Max).verdict(None, none, None), Verdict::NoReading);
    // The default statistic of each side.
    assert_eq!(When::Above.default_stat(), Stat::Max);
    assert_eq!(When::Below.default_stat(), Stat::Min);
}

#[test]
fn a_limit_given_as_a_reading_reads_is_at_it_not_past_it() {
    // 30.1 and 30.3 are kept as 32-bit floats a little over and under them: a limit typed as shown is the reading.
    for c in [30.1f32, 30.3, 34.94737] {
        let t = Thermogram::new(1, 1, vec![c], SourceFormat::Tiff).unwrap();
        let r = Measurement { label: "Sp1".into(), shape: Shape::Spot { x: 0.5, y: 0.5 }, parameters: None }.read(&t).unwrap();
        let limit = format!("{c}").parse::<f64>().unwrap();
        for when in [When::Above, When::Below] {
            assert_eq!(threshold(when, limit, Stat::Max).verdict(Some(&r), Uncertainty::None, None), Verdict::Clear, "{c} {when:?}");
        }
    }
}

#[test]
fn a_limit_within_twice_the_standard_uncertainty_is_undecided() {
    let r = reading();
    // u(max) = 1 K: a limit within 2 K of 40 °C is undecided, either side of it; further away, decided.
    let b = budget(0.5, 1.0, 0.2);
    let u = Uncertainty::Known(&b);
    let above = |limit| threshold(When::Above, limit, Stat::Max).verdict(Some(&r), u, None);
    assert_eq!(above(37.9), Verdict::Crossed);
    assert_eq!(above(38.0), Verdict::Undecided);
    assert_eq!(above(39.5), Verdict::Undecided);
    assert_eq!(above(42.0), Verdict::Undecided);
    assert_eq!(above(42.1), Verdict::Clear);
    // Each statistic its own: the minimum's 0.5 K, the mean's 0.2 K.
    assert_eq!(threshold(When::Below, 10.9, Stat::Min).verdict(Some(&r), u, None), Verdict::Undecided);
    assert_eq!(threshold(When::Below, 11.1, Stat::Min).verdict(Some(&r), u, None), Verdict::Crossed);
    assert_eq!(threshold(When::Above, 25.5, Stat::Mean).verdict(Some(&r), u, None), Verdict::Clear);
    // The median has no propagated uncertainty: checked as it is.
    assert_eq!(threshold(When::Above, 24.9, Stat::Median).verdict(Some(&r), u, None), Verdict::Crossed);
    // Uncertainties given but unknown for this reading: undecided, but for the median.
    assert_eq!(threshold(When::Above, 0.0, Stat::Max).verdict(Some(&r), Uncertainty::Unknown, None), Verdict::Undecided);
    assert_eq!(threshold(When::Above, 0.0, Stat::Median).verdict(Some(&r), Uncertainty::Unknown, None), Verdict::Crossed);
    // An uncertainty that is not a number: undecided.
    let nan = budget(f64::NAN, f64::NAN, f64::NAN);
    assert_eq!(threshold(When::Above, 0.0, Stat::Max).verdict(Some(&r), Uncertainty::Known(&nan), None), Verdict::Undecided);
}

#[test]
fn the_measurements_checked_follow_removals_and_a_threshold_with_none_left_goes() {
    let only = |o: &[usize]| Threshold { only: Some(o.to_vec()), ..threshold(When::Above, 60.0, Stat::Max) };
    // Before them: they move one place nearer. One of them: it drops out. After them: nothing changes.
    assert_eq!(only(&[1, 3]).after_removal(0).unwrap().only, Some(vec![0, 2]));
    assert_eq!(only(&[1, 3]).after_removal(1).unwrap().only, Some(vec![2]));
    assert_eq!(only(&[1, 3]).after_removal(4).unwrap().only, Some(vec![1, 3]));
    // The last one removed: the threshold goes with it.
    assert_eq!(only(&[2]).after_removal(2), None);
    // Every measurement: it stays whatever is removed.
    assert_eq!(threshold(When::Above, 60.0, Stat::Max).after_removal(0).unwrap().only, None);
    // Which it checks.
    assert!(only(&[1, 3]).applies_to(3) && !only(&[1, 3]).applies_to(2));
    assert!(threshold(When::Above, 60.0, Stat::Max).applies_to(99));
}

#[test]
fn limits_and_lists_are_checked_as_given() {
    assert_eq!(check_limit(60.5), Ok(60.5));
    assert_eq!(check_limit(-273.15), Ok(-273.15));
    for bad in [f64::NAN, f64::INFINITY, 1e6, -1e6] {
        assert!(check_limit(bad).is_err(), "{bad}");
    }
    // Sorted, each once; none, or one past the measurements, refused.
    assert_eq!(check_only(vec![2, 0, 2], 3), Ok(vec![0, 2]));
    assert!(check_only(vec![], 3).is_err());
    assert_eq!(check_only(vec![3], 3), Err("no measurement 4".to_owned()));
    // How a threshold reads.
    assert_eq!(threshold(When::Below, 5.5, Stat::Mean).rule(), "mean below 5.5");
    assert_eq!(Verdict::NoReading.id(), "no reading");
}

#[test]
fn an_alarm_on_frsi_or_the_difference_scales_the_reading_and_its_uncertainty() {
    use planck_thermogram::building::{Building, Limits};
    use planck_thermogram::humidity::Climate;
    let r = reading();
    // 30 °C inside, 10 °C outside: the minimum 10 °C is fRsi 0, the maximum 40 °C fRsi 1.5; θi − θe = 20 K.
    let inside = Building { climate: Climate::new(30.0, 50.0).unwrap(), outside_c: None, limits: Limits::default() };
    let b = Building { outside_c: Some(10.0), ..inside };
    let on = |on: On, when: When, limit: f64, of: Stat| Threshold { on, ..threshold(when, limit, of) };
    let none = Uncertainty::None;
    assert_eq!(on(On::Frsi, When::Below, 0.1, Stat::Min).verdict(Some(&r), none, Some(&b)), Verdict::Crossed);
    assert_eq!(on(On::Frsi, When::Below, 0.0, Stat::Min).verdict(Some(&r), none, Some(&b)), Verdict::Clear);
    assert_eq!(on(On::Frsi, When::Above, 1.4, Stat::Max).verdict(Some(&r), none, Some(&b)), Verdict::Crossed);
    assert_eq!(on(On::InsideDifference, When::Below, -15.0, Stat::Min).verdict(Some(&r), none, Some(&inside)), Verdict::Crossed);
    assert_eq!(on(On::InsideDifference, When::Below, -25.0, Stat::Min).verdict(Some(&r), none, Some(&inside)), Verdict::Clear);
    // Without what it needs: no climate; no reading comes first.
    assert_eq!(on(On::Frsi, When::Below, 0.1, Stat::Min).verdict(Some(&r), none, Some(&inside)), Verdict::NoClimate);
    assert_eq!(on(On::InsideDifference, When::Below, 0.1, Stat::Min).verdict(Some(&r), none, None), Verdict::NoClimate);
    assert_eq!(on(On::Frsi, When::Below, 0.1, Stat::Min).verdict(None, none, None), Verdict::NoReading);
    assert_eq!(threshold(When::Below, 11.0, Stat::Min).verdict(Some(&r), none, None), Verdict::Crossed, "the temperature needs none");
    // u(min) = 1 K is 0.05 in fRsi: undecided within 0.1 of fRsi 0, decided beyond; the difference keeps 1 K.
    let budget = budget(1.0, 1.0, 1.0);
    let u = Uncertainty::Known(&budget);
    assert_eq!(on(On::Frsi, When::Below, 0.1, Stat::Min).verdict(Some(&r), u, Some(&b)), Verdict::Undecided);
    assert_eq!(on(On::Frsi, When::Below, 0.11, Stat::Min).verdict(Some(&r), u, Some(&b)), Verdict::Crossed);
    assert_eq!(on(On::InsideDifference, When::Below, -18.5, Stat::Min).verdict(Some(&r), u, Some(&inside)), Verdict::Undecided);
    assert_eq!(on(On::InsideDifference, When::Below, -17.9, Stat::Min).verdict(Some(&r), u, Some(&inside)), Verdict::Crossed);
    // Where each limit lies on the temperature scale, and back.
    assert_eq!(on(On::Frsi, When::Below, 0.7, Stat::Min).limit_temperature_c(Some(&b)), Some(24.0));
    assert_eq!(on(On::InsideDifference, When::Below, -5.0, Stat::Min).limit_temperature_c(Some(&inside)), Some(25.0));
    assert_eq!(on(On::Frsi, When::Below, 0.7, Stat::Min).limit_temperature_c(Some(&inside)), None);
    assert_eq!(On::Frsi.of_temperature(24.0, Some(&b)), Some(0.7));
    // How they read.
    assert_eq!(on(On::Frsi, When::Below, 0.7, Stat::Min).rule(), "fRsi of min below 0.7");
    assert_eq!(on(On::InsideDifference, When::Below, -5.0, Stat::Mean).rule(), "mean − inside air below -5");
    assert_eq!(On::parse("INSIDEDIFFERENCE"), Some(On::InsideDifference));
    assert_eq!(On::parse("kelvin"), None);
}

#[test]
fn a_limit_on_frsi_or_the_difference_says_what_it_says_on_the_temperature_at_the_reading() {
    use planck_thermogram::building::{Building, Limits};
    use planck_thermogram::humidity::Climate;
    // 12.6 °C kept as a reading is 12.6000003815: at a limit of 12.6 °C, not past it, nor at fRsi 0.63 (20 °C inside,
    // 0 °C outside) or 7.4 K below the inside air, its same place on the temperature scale.
    let t = Thermogram::new(1, 1, vec![12.6], SourceFormat::Tiff).unwrap();
    let m = Measurement { label: "Sp1".into(), shape: Shape::Area { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, parameters: None };
    let r = m.read(&t).unwrap();
    let b = Building { climate: Climate::new(20.0, 50.0).unwrap(), outside_c: Some(0.0), limits: Limits::default() };
    for (on, limit) in [(On::Temperature, 12.6), (On::Frsi, 0.63), (On::InsideDifference, -7.4)] {
        for when in [When::Above, When::Below] {
            let t = Threshold { on, ..threshold(when, limit, Stat::Max) };
            assert_eq!(t.verdict(Some(&r), Uncertainty::None, Some(&b)), Verdict::Clear, "{on:?} {when:?}");
        }
    }
}

#[test]
fn a_limit_moved_to_frsi_or_the_difference_lies_where_it_lay_as_a_verdict_reads_it() {
    use planck_thermogram::building::{Building, Limits};
    use planck_thermogram::humidity::Climate;
    // 20 °C inside, -10 °C outside: 0 °C is fRsi 1/3. To a billionth, 0.333333333, it lies 1e-8 K below 0 °C, and a
    // reading of 0 °C would be past it; the limit kept lies at 0 °C.
    let b = Building { climate: Climate::new(20.0, 50.0).unwrap(), outside_c: Some(-10.0), limits: Limits::default() };
    let t = Thermogram::new(1, 1, vec![0.0], SourceFormat::Tiff).unwrap();
    let m = Measurement { label: "Sp1".into(), shape: Shape::Area { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, parameters: None };
    let r = m.read(&t).unwrap();
    // -1e-20 °C is below 0 °C: below that limit, not above it.
    let near = Thermogram::new(1, 1, vec![-1e-20], SourceFormat::Tiff).unwrap();
    let near = m.read(&near).unwrap();
    for when in [When::Above, When::Below] {
        let limit = On::Frsi.limit_at(0.0, when, Some(&b)).unwrap();
        assert_eq!(On::Frsi.temperature_at(limit, Some(&b)).map(|c| c as f32), Some(0.0), "{when:?}: 0 °C is reached");
        let crossed = if when == When::Below { Verdict::Crossed } else { Verdict::Clear };
        let t = Threshold { on: On::Frsi, limit, ..threshold(when, 0.0, Stat::Max) };
        assert_eq!(t.verdict(Some(&near), Uncertainty::None, Some(&b)), crossed, "{when:?}");
        assert_ne!(limit, 0.333_333_333);
        assert!((limit - 1.0 / 3.0).abs() < 1e-12, "{limit}");
        let t = Threshold { on: On::Frsi, limit, ..threshold(when, 0.0, Stat::Max) };
        assert_eq!(t.verdict(Some(&r), Uncertainty::None, Some(&b)), Verdict::Clear, "{when:?}");
    }
    // To a billionth where that keeps it: 12.6 °C is fRsi 0.753333333 here, -7.4 K from the inside air.
    assert_eq!(On::InsideDifference.limit_at(12.6, When::Below, Some(&b)), Some(-7.4));
    assert_eq!(On::Temperature.limit_at(12.6, When::Below, None), Some(12.6));
    assert_eq!(On::Frsi.limit_at(12.6, When::Below, None), None);
    // Every temperature in a sweep, for a few climates: where the verdict reads it, the same 32-bit temperature, or
    // where 64 bits don't reach it (fRsi at 0 °C with 21.3 °C inside and -7.7 °C outside, a hair off), on the side that
    // keeps a reading of 0 °C as it was.
    for (inside, outside) in [(20.0, -10.0), (21.3, -7.7), (22.0, 3.0), (19.9, 0.1)] {
        let b = Building { climate: Climate::new(inside, 50.0).unwrap(), outside_c: Some(outside), limits: Limits::default() };
        for i in -400..400 {
            let c = f64::from(i as f32 * 0.05_f32);
            for on in [On::Frsi, On::InsideDifference] {
                for when in [When::Above, When::Below] {
                    let v = on.limit_at(c, when, Some(&b)).unwrap();
                    let back = on.temperature_at(v, Some(&b)).unwrap() as f32;
                    let kept = match when {
                        _ if i != 0 || (on, outside) != (On::Frsi, -7.7) => back == c as f32,
                        When::Above => (0.0..1e-12).contains(&back),
                        When::Below => back <= 0.0 && -1e-12 < back,
                    };
                    assert!(kept, "{on:?} {when:?} at {c} with {inside}/{outside}: {v} lies at {back}");
                }
            }
        }
    }
}
