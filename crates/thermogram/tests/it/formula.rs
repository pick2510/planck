//! Custom formulas: the grammar, the names, the units and the values (`docs/measurements.md`, "Formulas").

use planck_thermogram::formula::{self, Expr, Formula, Inputs, MAX_ARGS, MAX_DEPTH, MAX_TEXT, MAX_TOKENS, Scope};
use planck_thermogram::measure::{MAX_LABEL, Reading};
use planck_thermogram::units::Unit;

use crate::fixture::Builder;

fn reading(min: f32, max: f32, mean: f32) -> Reading {
    Reading { min, max, mean, pixels: 12, median: mean + 0.5, p5: min + 0.25, p95: max - 0.25, std_dev: 2.0, variance: 4.0 }
}

fn names(ns: &[&str]) -> Vec<String> {
    ns.iter().map(|s| (*s).to_owned()).collect()
}

/// The value of `text` over two measurements, `Bx1` (10 to 30 °C, mean 20) and `Sp1` (25 °C), in `unit`.
fn eval_in(text: &str, unit: Unit) -> Result<Option<f64>, String> {
    let ms = names(&["Bx1", "Sp1"]);
    let scope = Scope { measurements: &ms, formulas: &[], names: None };
    let e = Expr::parse(text, &scope)?;
    let readings = [Some(reading(10.0, 30.0, 20.0)), Some(reading(25.0, 25.0, 25.0))];
    let r = Builder::gradient(2, 2, 0.0, 1.0).radiometry();
    Ok(e.value(&Inputs { readings: &readings, sizes: &[], parameters: Some(&r), building: None, at_risk: &[], unit }, &[]))
}

fn eval(text: &str) -> f64 {
    eval_in(text, Unit::Celsius).unwrap_or_else(|e| panic!("{text}: {e}")).unwrap_or_else(|| panic!("{text}: no value"))
}

#[test]
fn arithmetic_binds_as_usual() {
    assert_eq!(eval("1 + 2 * 3"), 7.0);
    assert_eq!(eval("(1 + 2) * 3"), 9.0);
    assert_eq!(eval("10 - 4 - 3"), 3.0, "left to right");
    assert_eq!(eval("64 / 4 / 2"), 8.0, "left to right");
    assert_eq!(eval("2 ^ 3 ^ 2"), 512.0, "right to left");
    assert_eq!(eval("-2 ^ 2"), -4.0, "the power before the sign");
    assert_eq!(eval("2 ^ -1"), 0.5, "a signed exponent");
    assert_eq!(eval("(-2) ^ 2"), 4.0);
    assert_eq!(eval("--3"), 3.0);
    assert_eq!(eval("1.5e1 + .5 + 2E-1"), 15.7);
    assert_eq!(eval("abs(-3) + sqrt(16) + pow(2, 10)"), 3.0 + 4.0 + 1024.0);
    assert_eq!(eval("min(3, 1, 2) + max(3, 1, 2) * 10 + avg(1, 2, 6)"), 1.0 + 30.0 + 3.0);
    assert_eq!(eval("MAX(1,2)"), 2.0, "names ignore case");
}

#[test]
fn measurements_give_their_statistics_and_a_bare_one_its_maximum() {
    assert_eq!(eval("Bx1"), 30.0);
    assert_eq!(eval("bx1.MIN"), 10.0);
    assert_eq!(eval("Bx1.mean + Bx1.median"), 20.0 + 20.5);
    assert_eq!(eval("Bx1.p5 + Bx1.p95"), 10.25 + 29.75);
    assert_eq!(eval("Bx1.std + Bx1.var + Bx1.pixels"), 2.0 + 4.0 + 12.0);
    assert_eq!(eval("Bx1.max - Sp1"), 5.0);
    assert_eq!(eval("m[0].min + m[1]"), 35.0, "by place, from 0");
    assert_eq!(eval("m [ 1 ] . max"), 25.0, "spaces between the tokens");
    assert_eq!(eval("(Sp1 - reflected) / (Bx1.max - reflected)"), 0.5, "the fixture's reflected temperature is 20 °C");
}

#[test]
fn temperatures_count_in_the_unit_asked_and_spans_as_spans() {
    let f = |t: &str| eval_in(t, Unit::Fahrenheit).unwrap().unwrap();
    let k = |t: &str| eval_in(t, Unit::Kelvin).unwrap().unwrap();
    assert!((f("Bx1") - 86.0).abs() < 1e-9);
    assert!((k("Bx1") - 303.15).abs() < 1e-9);
    assert!((f("reflected") - 68.0).abs() < 1e-9);
    assert!((k("air") - 293.15).abs() < 1e-9);
    assert!((f("Bx1.std") - 3.6).abs() < 1e-9, "a span: × 1.8, no offset");
    assert!((f("Bx1.var") - 4.0 * 3.24).abs() < 1e-9, "a span squared");
    assert!((k("Bx1.std") - 2.0).abs() < 1e-9);
    assert_eq!(f("Bx1.pixels"), 12.0);
    // Differences of temperatures don't care for an offset; ratios of them do.
    assert!((f("Bx1 - Sp1") - 9.0).abs() < 1e-9);
    assert!((f("(Sp1 - reflected) / (Bx1 - reflected)") - 0.5).abs() < 1e-9);
    // Parameters that aren't temperatures stay as they are.
    for unit in [Unit::Celsius, Unit::Fahrenheit, Unit::Kelvin] {
        let v = |t: &str| eval_in(t, unit).unwrap().unwrap();
        assert!((v("emissivity") - 0.95).abs() < 1e-12);
        assert_eq!(v("distance"), 1.0);
        assert_eq!(v("humidity"), 50.0, "per cent");
        assert_eq!(v("window"), 1.0);
    }
}

#[test]
fn a_value_is_missing_where_an_input_or_the_arithmetic_has_none() {
    assert_eq!(eval_in("1 / 0", Unit::Celsius), Ok(None));
    assert_eq!(eval_in("0 / 0", Unit::Celsius), Ok(None));
    assert_eq!(eval_in("sqrt(-1)", Unit::Celsius), Ok(None));
    assert_eq!(eval_in("10 ^ 400", Unit::Celsius), Ok(None), "overflow");
    let ms = names(&["Bx1"]);
    let scope = Scope { measurements: &ms, formulas: &[], names: None };
    let e = Expr::parse("Bx1 + 1", &scope).unwrap();
    assert_eq!(
        e.value(&Inputs { readings: &[None], sizes: &[], parameters: None, building: None, at_risk: &[], unit: Unit::Celsius }, &[]),
        None,
        "no temperature"
    );
    let e = Expr::parse("emissivity", &scope).unwrap();
    assert_eq!(
        e.value(&Inputs { readings: &[None], sizes: &[], parameters: None, building: None, at_risk: &[], unit: Unit::Celsius }, &[]),
        None,
        "no parameters"
    );
}

#[test]
fn formulas_use_those_above_them() {
    let ms = names(&["Bx1"]);
    let fs = names(&["Spread", "Half"]);
    let parse = |text: &str, above: usize| Expr::parse(text, &Scope { measurements: &ms, formulas: &fs[..above], names: None });
    let list = vec![
        Formula { name: fs[0].clone(), expr: parse("Bx1.max - Bx1.min", 0).unwrap() },
        Formula { name: fs[1].clone(), expr: parse("spread / 2", 1).unwrap() },
        Formula { name: "Again".into(), expr: parse("f[1] + f[0]", 2).unwrap() },
    ];
    let readings = [Some(reading(10.0, 30.0, 20.0))];
    let x = Inputs { readings: &readings, sizes: &[], parameters: None, building: None, at_risk: &[], unit: Unit::Celsius };
    assert_eq!(formula::values(&list, &x), vec![Some(20.0), Some(10.0), Some(30.0)]);
    // A formula can't use itself or one below it: no cycles.
    assert!(parse("Half", 1).unwrap_err().contains("no measurement, formula above or parameter named"));
    assert!(parse("f[1]", 1).unwrap_err().contains("no formula above"));
    // A missing value carries on down.
    let x = Inputs { readings: &[None], sizes: &[], parameters: None, building: None, at_risk: &[], unit: Unit::Celsius };
    assert_eq!(formula::values(&list, &x), vec![None, None, None]);
}

#[test]
fn names_are_resolved_or_refused_with_a_reason() {
    let ms = names(&["Bx1", "Box 1", "air", "Twin", "say \"hi\"", "max"]);
    let fs = names(&["Twin"]);
    let scope = Scope { measurements: &ms, formulas: &fs, names: None };
    let parse = |t: &str| Expr::parse(t, &scope);
    assert_eq!(parse("\"Box 1\".mean"), Ok(Expr::Measurement { index: 1, stat: Some(formula::Quantity::Mean) }));
    assert_eq!(parse("\"say \"\"hi\"\"\""), Ok(Expr::Measurement { index: 4, stat: None }), "a doubled quote is one");
    assert_eq!(parse("air"), Ok(Expr::Param(formula::Param::Air)), "a parameter's name is the parameter");
    assert_eq!(parse("\"air\""), Ok(Expr::Measurement { index: 2, stat: None }), "in quotes, a name");
    assert_eq!(parse("max"), Ok(Expr::Measurement { index: 5, stat: None }), "a function only with brackets");
    assert!(parse("Twin").unwrap_err().contains("write m[i] or f[i]"));
    assert_eq!(parse("m[3] + f[0]").map(|e| e.stored()), Ok("m[3] + f[0]".to_owned()));
    for (bad, says) in [
        ("Nope", "no measurement, formula above or parameter named \"Nope\""),
        ("air.max", "only a measurement has statistics"),
        ("Bx1.hottest", "hottest is no statistic"),
        ("Bx1.", "a statistic follows"),
        ("foo(1)", "foo is no function"),
        ("pow(1)", "pow takes 2 values, not 1"),
        ("pow(1, 2, 3)", "pow takes 2 values, not more"),
        ("abs(1, 2)", "abs takes one value, not more"),
        ("x²", "\"²\" has no meaning"),
        ("m[9]", "there is no measurement m[9]"),
        ("m[x]", "a place in the list"),
        ("\"Bx1", "closing \""),
        ("1 +", "ends where a value should follow"),
        ("(1", "\")\" expected"),
        ("1 2", "where the formula should end"),
        ("2e", "an exponent needs digits"),
        ("1e999", "too large"),
        ("1 % 2", "\"%\" has no meaning"),
        ("1 \u{7}", "U+0007 has no meaning"),
        ("", "ends where a value should follow"),
        (")", "where a value should be"),
    ] {
        let e = parse(bad).expect_err(bad);
        assert!(e.contains(says), "{bad}: {e}");
    }
}

#[test]
fn shown_and_saved_text_reads_back_as_the_same_formula() {
    let ms = names(&["Bx1", "Box 1", "air", "Twin", "say \"hi\"", "max"]);
    let fs = names(&["Twin", "F2"]);
    let scope = Scope { measurements: &ms, formulas: &fs, names: None };
    for text in [
        "1 + 2 * 3",
        "(1 + 2) * 3",
        "1 - (2 - 3)",
        "1 - (2 + 3)",
        "8 / (4 / 2)",
        "2^3^2",
        "(2^3)^2",
        "-2^2",
        "(-2)^2",
        "2^-1",
        "--3",
        "1 - -3",
        "-(1 + 2)",
        "0.1 + 1e-7 + 1e300 + 123456789",
        "\"Box 1\".mean - \"air\" + air",
        "\"say \"\"hi\"\"\" * max",
        "m[3] + f[0] + F2",
        "avg(Bx1, Bx1.min, min(1, 2)) / abs(-Bx1.std)",
        "pow(Bx1.var, 0.5) + sqrt(Bx1.pixels)",
        "windowTemperature + emissivity + distance + humidity + window + reflected",
    ] {
        let e = Expr::parse(text, &scope).unwrap_or_else(|err| panic!("{text}: {err}"));
        let shown = e.text(&scope);
        assert_eq!(Expr::parse(&shown, &scope).as_ref(), Ok(&e), "{text} shown as {shown}");
        let saved = e.stored();
        assert!(!saved.contains("Bx1") && !saved.contains('"'), "saved by place: {saved}");
        assert_eq!(Expr::parse(&saved, &scope).as_ref(), Ok(&e), "{text} saved as {saved}");
    }
    let e = Expr::parse("Bx1.max - \"Box 1\" + m[3]", &scope).unwrap();
    assert_eq!(e.text(&scope), "Bx1.max - \"Box 1\" + m[3]", "Twin is a measurement and a formula, so by place");
    // Renamed: the formula shows the new name.
    let renamed = names(&["Hot", "Box 1", "air", "Twin", "say \"hi\"", "max"]);
    assert_eq!(e.text(&Scope { measurements: &renamed, formulas: &fs, names: None }), "Hot.max - \"Box 1\" + m[3]");
    // A formula as long as it may be, over names as long as they may be: shown and saved, it reads back.
    let long = names(&[&format!("{}{}", "Q\"x y".repeat(12), "Q\"x ")]);
    assert_eq!(long[0].chars().count(), MAX_LABEL);
    let scope = Scope { measurements: &long, formulas: &[], names: None };
    let text = vec!["m[0]"; MAX_TOKENS / 2].join("+");
    let e = Expr::parse(&text, &scope).unwrap();
    let shown = e.text(&scope);
    assert!(shown.chars().count() > 30_000, "{}", shown.chars().count());
    assert_eq!(Expr::parse(&shown, &scope).as_ref(), Ok(&e));
    assert_eq!(Expr::parse(&e.stored(), &scope).as_ref(), Ok(&e));
    let scope = Scope { measurements: &ms, formulas: &fs, names: None };
    let e = Expr::parse("Bx1.max - \"Box 1\" + m[3]", &scope).unwrap();
    // Renamed to a parameter's name: in quotes. To another's name: by place.
    let clash = names(&["Emissivity", "Bx1", "air", "Twin", "say \"hi\"", "Bx1"]);
    assert_eq!(e.text(&Scope { measurements: &clash, formulas: &fs, names: None }), "\"Emissivity\".max - m[1] + m[3]");
}

/// A label longer than a typed name may be (one read from a file) is shown by place, so the shown text of a formula
/// as long as it may be stays readable; showing many formulas at once (`text_in`) gives the same text as one by one.
#[test]
fn long_labels_go_by_place_and_formulas_shown_together_read_as_alone() {
    let label = "L".repeat(MAX_LABEL + 200);
    let ms = names(&[&label, "Bx1", "Box 1", "Twin", "emissivity", "Dup", "dup"]);
    let fs = names(&["Twin", "F2", "Late"]);
    let scope = Scope { measurements: &ms, formulas: &fs, names: None };
    let text = vec!["m[0]"; MAX_TOKENS / 2].join("+");
    let e = Expr::parse(&text, &scope).unwrap();
    let shown = e.text(&scope);
    assert!(!shown.contains(&label) && shown.chars().count() <= MAX_TEXT, "by place");
    assert_eq!(Expr::parse(&shown, &scope).as_ref(), Ok(&e));
    // Typed in by its full name, it is still read.
    assert_eq!(Expr::parse(&format!("{label} + 1"), &scope).map(|e| e.stored()), Ok("m[0] + 1".to_owned()));
    let all = formula::Names::new(&ms, &fs);
    for (index, text) in [
        (0, "m[0] + Bx1 + \"Box 1\" + m[3] + m[4] + m[5] + m[6] + emissivity"),
        (1, "f[0] + m[3] + Bx1.p95"),
        (2, "F2 + f[0] + \"Box 1\".min"),
        (3, "Late + F2"),
    ] {
        let above = Scope { measurements: &ms, formulas: &fs[..index.min(fs.len())], names: None };
        let e = Expr::parse(text, &above).unwrap_or_else(|err| panic!("{text}: {err}"));
        assert_eq!(e.text_in(&all, index), e.text(&above), "{text}");
    }
    // Read with the names indexed, formulas joining one by one, a formula means and is refused as without.
    let mut grown = formula::Names::new(&ms, &[]);
    for index in 0..=fs.len() {
        let plain = Scope { measurements: &ms, formulas: &fs[..index], names: None };
        let indexed = Scope { names: Some(&grown), ..plain };
        for text in ["Bx1 + \"Box 1\".min", "Twin", "twin", "dup", "Dup", "DUP", "f2", "Late", "emissivity", "\"emissivity\"", "nope", "F2 + late"] {
            assert_eq!(Expr::parse(text, &indexed), Expr::parse(text, &plain), "{text} above {index}");
        }
        if let Some(f) = fs.get(index) {
            grown.push_formula(f);
        }
    }
}

#[test]
fn removing_a_measurement_or_formula_drops_or_moves_the_references() {
    let ms = names(&["A", "B", "C"]);
    let fs = names(&["F1", "F2"]);
    let scope = Scope { measurements: &ms, formulas: &fs, names: None };
    let e = Expr::parse("A + C.min * f[1]", &scope).unwrap();
    assert_eq!(e.after_removal(Some(1), None).map(|e| e.stored()), Some("m[0] + m[1].min * f[1]".to_owned()));
    assert_eq!(e.after_removal(Some(0), None), None);
    assert_eq!(e.after_removal(Some(2), None), None);
    assert_eq!(e.after_removal(None, Some(0)).map(|e| e.stored()), Some("m[0] + m[2].min * f[0]".to_owned()));
    assert_eq!(e.after_removal(None, Some(1)), None);
    assert_eq!(e.after_removal(None, None), Some(e.clone()));
}

#[test]
fn hostile_formulas_are_refused_without_harm() {
    let scope = Scope::default();
    // What was typed is quoted short, however long.
    let long = "x".repeat(10_000);
    for text in [long.clone(), format!("\"{long}\""), format!("{long}(1)"), format!("m[0].{long}"), format!("1 {long}"), "9".repeat(400)] {
        let ms = names(&["A"]);
        let e = Expr::parse(&text, &Scope { measurements: &ms, formulas: &[], names: None }).unwrap_err();
        assert!(e.chars().count() < 200, "{e}");
    }
    // A name as long as a name may be, refused as another's: quoted short too.
    let name = "N".repeat(MAX_LABEL);
    let e = formula::check_formula_name(&name, 1, std::slice::from_ref(&name), &[]).unwrap_err();
    assert!(!e.contains(&name) && e.contains('…'), "{e}");
    let deep = format!("{}1{}", "(".repeat(MAX_DEPTH + 1), ")".repeat(MAX_DEPTH + 1));
    assert!(Expr::parse(&deep, &scope).unwrap_err().contains("nests at most"));
    let ok = format!("{}1{}", "(".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH));
    assert_eq!(Expr::parse(&ok, &scope), Ok(Expr::Number(1.0)));
    assert!(Expr::parse(&format!("{}1", "-".repeat(MAX_DEPTH + 1)), &scope).unwrap_err().contains("nests at most"));
    assert!(Expr::parse(&format!("{}2", "2^".repeat(MAX_DEPTH + 1)), &scope).unwrap_err().contains("nests at most"));
    assert!(Expr::parse(&"1".repeat(MAX_TEXT + 1), &scope).unwrap_err().contains("at most"));
    let args = vec!["1"; MAX_ARGS + 1].join(",");
    assert!(Expr::parse(&format!("max({args})"), &scope).unwrap_err().contains("max takes 1 to 100 values, not more"));
    let args = vec!["1"; MAX_ARGS].join(",");
    assert_eq!(
        Expr::parse(&format!("max({args})"), &scope)
            .map(|e| e.value(&Inputs { readings: &[], sizes: &[], parameters: None, building: None, at_risk: &[], unit: Unit::Celsius }, &[])),
        Ok(Some(1.0))
    );
    let tokens = vec!["1"; MAX_TOKENS / 2 + 1].join("+");
    assert!(Expr::parse(&tokens, &scope).unwrap_err().contains(&format!("at most {MAX_TOKENS} numbers")));
    let args = vec!["1"; MAX_ARGS + 1].join(",");
    assert!(Expr::parse(&format!("abs({args})"), &scope).unwrap_err().contains("abs takes one value"));
    // A long flat sum is fine; every kind of junk is an error, never a panic.
    let sum = vec!["1"; 400].join("+");
    assert_eq!(
        Expr::parse(&sum, &scope)
            .map(|e| e.value(&Inputs { readings: &[], sizes: &[], parameters: None, building: None, at_risk: &[], unit: Unit::Celsius }, &[])),
        Ok(Some(400.0))
    );
    for junk in ["((((", "))))", ",,,", "...", "m[", "m[99999999999999999999999]", "f[0]", "\"", "^^", "e5", "1e", "max(", "max(,)", "\u{0}"] {
        let _ = Expr::parse(junk, &scope);
    }
}

#[test]
fn formula_names_are_checked_and_numbered() {
    let fs = names(&["F1", "Spread"]);
    let ms = names(&["Bx1", "F3"]);
    assert_eq!(formula::check_formula_name("  Index ", 2, &fs, &ms), Ok("Index".to_owned()));
    assert_eq!(formula::check_formula_name("spread", 1, &fs, &ms), Ok("spread".to_owned()), "its own name, in other case");
    assert!(formula::check_formula_name("SPREAD", 0, &fs, &ms).unwrap_err().contains("already a formula's"));
    assert!(formula::check_formula_name("bx1", 2, &fs, &ms).unwrap_err().contains("already a measurement's"));
    assert!(formula::check_formula_name("Reflected", 2, &fs, &ms).unwrap_err().contains("parameter's name"));
    assert!(formula::check_formula_name(" ", 2, &fs, &ms).is_err());
    assert_eq!(formula::next_name(&fs, &ms), "F2");
    assert_eq!(formula::next_name(&names(&["F1", "F2"]), &ms), "F4", "F3 is a measurement");
}

#[test]
fn a_measurements_length_and_area_are_its_size_on_the_object_in_metres() {
    use planck_thermogram::size::Size;
    let ms = names(&["Li1", "Bx1", "Sp1"]);
    let scope = Scope { measurements: &ms, formulas: &[], names: None };
    // A line 2.5 m long with no temperature, a box of 0.08 m², a spot.
    let readings = [None, Some(reading(10.0, 30.0, 20.0)), Some(reading(25.0, 25.0, 25.0))];
    let sizes = [Some((Size::Length(50.0), 2.5)), Some((Size::Area(50.0), 0.08)), Some((Size::Pixel, 0.04))];
    let value = |text: &str, sizes: &[Option<(Size, f64)>], unit: Unit| {
        Expr::parse(text, &scope).unwrap().value(&Inputs { readings: &readings, sizes, parameters: None, building: None, at_risk: &[], unit }, &[])
    };
    assert_eq!(value("Li1.length", &sizes, Unit::Celsius), Some(2.5), "a length needs no temperature");
    assert_eq!(value("Bx1.AREA", &sizes, Unit::Celsius), Some(0.08));
    // Metres whatever the unit temperatures count in.
    assert_eq!(value("Bx1.area * 100", &sizes, Unit::Fahrenheit), Some(8.0));
    // A shape without that size has none: a box's length, a line's area, a spot's either.
    for text in ["Bx1.length", "Li1.area", "Sp1.length", "Sp1.area"] {
        assert_eq!(value(text, &sizes, Unit::Celsius), None, "{text}");
    }
    // Without a size (no field of view or distance), none either; a line without a reading still has no temperature.
    assert_eq!(value("Bx1.area", &[None, None, None], Unit::Celsius), None);
    assert_eq!(value("Li1.max", &sizes, Unit::Celsius), None);
    // Shown as typed, and named in the refusal of an unknown statistic.
    assert_eq!(Expr::parse("Li1.Length", &scope).unwrap().text_in(&formula::Names::new(&ms, &[]), 0), "Li1.length");
    assert!(Expr::parse("Bx1.perimeter", &scope).unwrap_err().contains("pixels, length, area, surfaceRh, frsi or atRisk are"));
    // Whether it reads a size: anywhere in it, not by a bare name or another statistic.
    for (text, uses) in [("Li1.length", true), ("abs(-(1 + 2 * Bx1.area))", true), ("Bx1 + Bx1.pixels", false), ("max(1, 2)", false)] {
        assert_eq!(Expr::parse(text, &scope).unwrap().uses_size(), uses, "{text}");
    }
    // Whether it reads a share at risk, likewise.
    for (text, uses) in [("Bx1.atRisk", true), ("max(1, -Bx1.atrisk / 2)", true), ("Bx1.frsi + Bx1.surfaceRh", false), ("Li1.length", false)] {
        assert_eq!(Expr::parse(text, &scope).unwrap().uses_risk(), uses, "{text}");
    }
}
