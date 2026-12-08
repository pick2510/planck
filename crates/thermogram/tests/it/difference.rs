//! Temperature differences: one measurement's statistic less another's, kept right as measurements are removed.

use planck_thermogram::difference::{Difference, Stat, Term};
use planck_thermogram::measure::{Measurement, Shape};
use planck_thermogram::{SourceFormat, Thermogram};

fn term(index: usize, stat: Stat) -> Term {
    Term { index, stat }
}

#[test]
fn a_difference_is_one_reading_less_the_other_and_reads_as_it_is_taken() {
    // 6 × 4, each pixel 10 °C + 3 × its column + its row.
    let (w, h) = (6, 4);
    #[allow(clippy::cast_precision_loss)]
    let celsius = (0..w * h).map(|i| 10.0 + 3.0 * (i % w) as f32 + (i / w) as f32).collect();
    let t = Thermogram::new(w, h, celsius, SourceFormat::Tiff).unwrap();
    let ms = vec![
        Measurement { label: "Bx1".into(), shape: Shape::Area { x: 0.0, y: 0.0, w: 3.0, h: 2.0 }, parameters: None },
        Measurement { label: "Sp1".into(), shape: Shape::Spot { x: 5.5, y: 3.5 }, parameters: None },
    ];
    let readings: Vec<_> = ms.iter().map(|m| m.read(&t)).collect();
    let (bx, sp) = (readings[0].unwrap(), readings[1].unwrap());
    for (a, b) in [(Stat::Max, Stat::Max), (Stat::Min, Stat::Mean), (Stat::Median, Stat::Min), (Stat::Mean, Stat::Median)] {
        let d = Difference { a: term(0, a), b: term(1, b) };
        assert_eq!(d.value(&readings), Some(a.of(&bx) - b.of(&sp)), "{a:?} − {b:?}");
        // The other way round: the same, negated.
        let back = Difference { a: term(1, b), b: term(0, a) };
        assert_eq!(back.value(&readings), d.value(&readings).map(|v| -v));
    }
    // A region less itself: its spread.
    let spread = Difference { a: term(0, Stat::Max), b: term(0, Stat::Min) };
    assert_eq!(spread.value(&readings), Some(bx.max - bx.min));
    // A spot's name alone (one temperature), a region's with what is taken; a missing side, by its number.
    assert_eq!(Difference { a: term(0, Stat::Median), b: term(1, Stat::Min) }.label(&ms), "Bx1 median − Sp1");
    assert_eq!(Difference { a: term(0, Stat::Max), b: term(7, Stat::Max) }.label(&ms), "Bx1 max − measurement 8");
    // No temperature on a side, or no such measurement: no difference.
    assert_eq!(Difference { a: term(0, Stat::Max), b: term(2, Stat::Max) }.value(&readings), None);
    assert_eq!(Difference { a: term(0, Stat::Max), b: term(1, Stat::Max) }.value(&[readings[0], None]), None);
    // Statistics by name, any case.
    for s in Stat::ALL {
        assert_eq!(Stat::parse(&s.id().to_uppercase()), Some(s));
    }
    assert_eq!(Stat::parse("p95"), None);
}

#[test]
fn a_measurement_removed_takes_its_differences_and_the_others_keep_theirs() {
    let d = Difference { a: term(1, Stat::Max), b: term(3, Stat::Min) };
    assert_eq!(d.after_removal(0), Some(Difference { a: term(0, Stat::Max), b: term(2, Stat::Min) }));
    assert_eq!(d.after_removal(2), Some(Difference { a: term(1, Stat::Max), b: term(2, Stat::Min) }));
    assert_eq!(d.after_removal(4), Some(d));
    assert_eq!(d.after_removal(1), None);
    assert_eq!(d.after_removal(3), None);
}
