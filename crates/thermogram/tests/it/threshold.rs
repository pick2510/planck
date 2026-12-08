//! Alarm thresholds: which side of a limit a reading lies on, allowing for its uncertainty, and the measurements a
//! threshold checks as some are removed.

use planck_thermogram::difference::Stat;
use planck_thermogram::measure::{Measurement, Reading, Shape};
use planck_thermogram::threshold::{Threshold, Uncertainty, Verdict, When, check_limit, check_only};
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
    Threshold { name: "T1".into(), when, limit_c, of, only: None }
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
    assert_eq!(threshold(When::Above, 39.0, Stat::Max).verdict(Some(&r), none), Verdict::Crossed);
    assert_eq!(threshold(When::Above, 40.0, Stat::Max).verdict(Some(&r), none), Verdict::Clear);
    // Below: the minimum (10) under 11 crosses, at 10 it does not.
    assert_eq!(threshold(When::Below, 11.0, Stat::Min).verdict(Some(&r), none), Verdict::Crossed);
    assert_eq!(threshold(When::Below, 10.0, Stat::Min).verdict(Some(&r), none), Verdict::Clear);
    // The statistic it is told to check: the mean (25) is under 30 though the maximum is not.
    assert_eq!(threshold(When::Above, 30.0, Stat::Mean).verdict(Some(&r), none), Verdict::Clear);
    assert_eq!(threshold(When::Above, 30.0, Stat::Max).verdict(Some(&r), none), Verdict::Crossed);
    assert_eq!(threshold(When::Below, 26.0, Stat::Median).verdict(Some(&r), none), Verdict::Crossed);
    // No temperature: nothing to check.
    assert_eq!(threshold(When::Above, 0.0, Stat::Max).verdict(None, none), Verdict::NoReading);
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
            assert_eq!(threshold(when, limit, Stat::Max).verdict(Some(&r), Uncertainty::None), Verdict::Clear, "{c} {when:?}");
        }
    }
}

#[test]
fn a_limit_within_twice_the_standard_uncertainty_is_undecided() {
    let r = reading();
    // u(max) = 1 K: a limit within 2 K of 40 °C is undecided, either side of it; further away, decided.
    let b = budget(0.5, 1.0, 0.2);
    let u = Uncertainty::Known(&b);
    let above = |limit| threshold(When::Above, limit, Stat::Max).verdict(Some(&r), u);
    assert_eq!(above(37.9), Verdict::Crossed);
    assert_eq!(above(38.0), Verdict::Undecided);
    assert_eq!(above(39.5), Verdict::Undecided);
    assert_eq!(above(42.0), Verdict::Undecided);
    assert_eq!(above(42.1), Verdict::Clear);
    // Each statistic its own: the minimum's 0.5 K, the mean's 0.2 K.
    assert_eq!(threshold(When::Below, 10.9, Stat::Min).verdict(Some(&r), u), Verdict::Undecided);
    assert_eq!(threshold(When::Below, 11.1, Stat::Min).verdict(Some(&r), u), Verdict::Crossed);
    assert_eq!(threshold(When::Above, 25.5, Stat::Mean).verdict(Some(&r), u), Verdict::Clear);
    // The median has no propagated uncertainty: checked as it is.
    assert_eq!(threshold(When::Above, 24.9, Stat::Median).verdict(Some(&r), u), Verdict::Crossed);
    // Uncertainties given but unknown for this reading: undecided, but for the median.
    assert_eq!(threshold(When::Above, 0.0, Stat::Max).verdict(Some(&r), Uncertainty::Unknown), Verdict::Undecided);
    assert_eq!(threshold(When::Above, 0.0, Stat::Median).verdict(Some(&r), Uncertainty::Unknown), Verdict::Crossed);
    // An uncertainty that is not a number: undecided.
    let nan = budget(f64::NAN, f64::NAN, f64::NAN);
    assert_eq!(threshold(When::Above, 0.0, Stat::Max).verdict(Some(&r), Uncertainty::Known(&nan)), Verdict::Undecided);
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
