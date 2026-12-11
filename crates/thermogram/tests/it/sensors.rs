use std::panic::{AssertUnwindSafe, catch_unwind};

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveDateTime, TimeZone};
use planck_thermogram::sensors::{Column, Columns, MAX_COLUMN, first_line, read};

/// A day's readings every `step` minutes from midnight, written as `time(at)` gives it: the values change linearly
/// with the time, so any time between two readings has a known climate.
fn log(sep: char, step: i64, time: impl Fn(NaiveDateTime) -> String, decimal_comma: bool) -> Vec<u8> {
    let mut s = format!("Time{sep}Room temp{sep}Room RH{sep}Outdoor temp\n");
    let start = day().and_hms_opt(0, 0, 0).unwrap();
    for i in 0..(24 * 60 / step) {
        let at = start + Duration::minutes(i * step);
        let (air, rh, out) = climate(i * step);
        let n = |v: f64| if decimal_comma { format!("{v}").replace('.', ",") } else { format!("{v}") };
        s += &format!("{}{sep}{}{sep}{}{sep}{}\n", time(at), n(air), n(rh), n(out));
    }
    s.into_bytes()
}

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, 5).unwrap()
}

/// The climate `minutes` after midnight: warming inside, drying, cooling outside.
fn climate(minutes: i64) -> (f64, f64, f64) {
    let m = minutes as f64;
    (18.0 + m / 240.0, 60.0 - m / 120.0, 2.0 - m / 360.0)
}

fn columns() -> Columns {
    Columns {
        time: Column::Named("time".into()),
        air: Column::Named("Room temp".into()),
        humidity: Column::Named("room rh".into()),
        outside: Some(Column::Named("Outdoor temp".into())),
    }
}

fn at(h: u32, m: u32, zone_h: i32) -> DateTime<FixedOffset> {
    FixedOffset::east_opt(zone_h * 3600).unwrap().from_local_datetime(&day().and_hms_opt(h, m, 0).unwrap()).unwrap()
}

fn iso(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%dT%H:%M:%S").to_string()
}

#[test]
fn a_time_between_two_readings_takes_the_climate_between_them() {
    let l = read(&log(',', 10, iso, false), &columns()).unwrap();
    assert_eq!(l.len(), 144);
    let gap = Duration::minutes(30);
    // 14:37 lies between 14:30 and 14:40: linear values give the climate at the time itself.
    let s = l.at(at(14, 37, 1), Duration::zero(), gap).unwrap();
    let (air, rh, out) = climate(14 * 60 + 37);
    for (got, want) in [(s.air_c, air), (s.humidity_pct, rh), (s.outside_c.unwrap(), out)] {
        assert!((got - want).abs() < 1e-9, "{got} vs {want}");
    }
    assert!(s.from < s.to && s.to.signed_duration_since(s.from) == Duration::minutes(10));
    // On a reading: that reading, from and to alike.
    let r = l.at(at(14, 30, 1), Duration::zero(), gap).unwrap();
    assert_eq!((r.air_c, r.from), (climate(14 * 60 + 30).0, r.to));
}

#[test]
fn readings_too_far_apart_or_a_time_off_the_log_give_no_climate() {
    let l = read(&log(',', 60, iso, false), &columns()).unwrap();
    let t = at(10, 20, 0);
    let refused = l.at(t, Duration::zero(), Duration::minutes(30)).unwrap_err();
    assert!(refused.contains("60 min apart") && refused.contains("30 min"), "{refused}");
    assert!(l.at(t, Duration::zero(), Duration::minutes(60)).is_ok());
    let before = l.at(at(0, 0, 0) - Duration::minutes(1), Duration::zero(), Duration::hours(2)).unwrap_err();
    assert!(before.contains("runs from"), "{before}");
    assert!(l.at(at(23, 30, 0), Duration::zero(), Duration::hours(2)).is_err());
}

#[test]
fn a_clock_offset_moves_the_log_against_the_capture_time() {
    let l = read(&log(',', 10, iso, false), &columns()).unwrap();
    let gap = Duration::minutes(30);
    // The logger ran 25 minutes behind: its 14:12 was 14:37 on the camera's clock.
    let shifted = l.at(at(14, 37, 1), Duration::minutes(25), gap).unwrap();
    let plain = l.at(at(14, 12, 1), Duration::zero(), gap).unwrap();
    assert_eq!((shifted.air_c, shifted.humidity_pct, shifted.outside_c), (plain.air_c, plain.humidity_pct, plain.outside_c));
}

#[test]
fn times_with_an_offset_compare_as_instants_without_as_the_wall_clock() {
    let gap = Duration::minutes(30);
    // The log written in UTC with Z, the capture at +02:00: 16:37 there is 14:37 UTC.
    let zoned = read(&log(',', 10, |t| format!("{}Z", iso(t)), false), &columns()).unwrap();
    assert!(zoned.zoned());
    let z = zoned.at(at(16, 37, 2), Duration::zero(), gap).unwrap();
    // Without offsets, the log's clock is the camera's wall clock: 14:37 local, whatever the capture's zone.
    let local = read(&log(',', 10, iso, false), &columns()).unwrap();
    assert!(!local.zoned());
    let l = local.at(at(14, 37, 2), Duration::zero(), gap).unwrap();
    assert_eq!(z.air_c, l.air_c);
    // An offset such as +01:00 reads the same instant as UTC.
    let plus_one = read(&log(',', 10, |t| format!("{}+01:00", iso(t + Duration::hours(1))), false), &columns()).unwrap();
    assert_eq!(plus_one.at(at(16, 37, 2), Duration::zero(), gap).unwrap().air_c, z.air_c);
}

#[test]
fn loggers_layouts_read_alike() {
    let want = read(&log(',', 10, iso, false), &columns()).unwrap();
    let swiss = |t: NaiveDateTime| t.format("%d.%m.%Y %H:%M").to_string();
    let slashes = |t: NaiveDateTime| format!("\"{}\"", t.format("%Y/%m/%d %H:%M:%S"));
    let spaced = |t: NaiveDateTime| t.format("%Y-%m-%d %H:%M:%S%.3f").to_string();
    for data in [log(';', 10, swiss, true), log('\t', 10, slashes, true), log(',', 10, spaced, false)] {
        assert_eq!(read(&data, &columns()).unwrap(), want, "{}", String::from_utf8_lossy(&data[..80]));
    }
    // Latin-1 text (a Windows program's `°C`), and quoted decimal commas where `,` separates the fields.
    let latin: Vec<u8> = String::from_utf8(log(',', 10, iso, false))
        .unwrap()
        .replacen("Room temp", "Room °C", 1)
        .chars()
        .map(|c| u8::try_from(u32::from(c)).unwrap())
        .collect();
    let cols = Columns { air: Column::Named("Room °C".into()), ..columns() };
    assert_eq!(read(&latin, &cols).unwrap(), want);
    // With a UTF-8 byte order mark before it: the first header is still found by its name.
    let marked = [b"\xef\xbb\xbf".as_slice(), &latin].concat();
    assert_eq!(read(&marked, &cols).unwrap(), want);
    let quoted = String::from_utf8(log(',', 10, iso, false))
        .unwrap()
        .lines()
        .enumerate()
        .map(|(i, l)| {
            if i == 0 {
                return l.to_owned();
            }
            let f: Vec<&str> = l.split(',').collect();
            format!("{},\"{}\",{},{}", f[0], f[1].replace('.', ","), f[2], f[3])
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(read(quoted.as_bytes(), &columns()).unwrap(), want);
    // An offset without a colon after a `T`.
    let compact = read(&log(',', 10, |t| format!("{}+0000", iso(t)), false), &columns()).unwrap();
    assert!(compact.zoned() && compact.len() == want.len());
    // Seconds since 1970 are instants.
    let epoch = log(',', 10, |t| t.and_utc().timestamp().to_string(), false);
    let e = read(&epoch, &columns()).unwrap();
    assert!(e.zoned() && e.len() == want.len());
    // By number, from 1, and without the outside temperature.
    let numbered = Columns { time: Column::Number(1), air: Column::Number(2), humidity: Column::Number(3), outside: None };
    let n = read(&log(',', 10, iso, false), &numbered).unwrap();
    assert!(!n.has_outside() && want.has_outside());
    assert_eq!(n.at(at(9, 5, 0), Duration::zero(), Duration::hours(1)).unwrap().outside_c, None);
    assert_eq!(first_line(&log(';', 10, iso, false)).unwrap(), ["Time", "Room temp", "Room RH", "Outdoor temp"]);
}

#[test]
fn gaps_are_passed_over_and_bad_lines_named() {
    let text = "time,t,rh,out\n2026-01-05 10:00,20,50,1\n2026-01-05 10:10,,50,1\n2026-01-05 10:20,22,50,\n2026-01-05 10:30,23,50,4\n";
    let cols = Columns { time: Column::Number(1), air: Column::Number(2), humidity: Column::Number(3), outside: Some(Column::Number(4)) };
    let l = read(text.as_bytes(), &cols).unwrap();
    assert_eq!((l.len(), l.gaps), (3, 1));
    // Between 10:00 and 10:20 (the 10:10 line a gap); no outside at 10:20, so none between.
    let s = l.at(at(10, 10, 0), Duration::zero(), Duration::minutes(30)).unwrap();
    assert!(s.air_c > 20.0 && s.air_c < 22.0 && s.outside_c.is_none());
    for (bad, says) in [
        (text.replace("10:30,23", "10:30,warm"), "line 5"),
        (text.replace("2026-01-05 10:20", "yesterday"), "line 4"),
        (text.replace("2026-01-05 10:30", "2026-01-05T10:30:00Z"), "offset"),
    ] {
        let e = read(bad.as_bytes(), &cols).unwrap_err();
        assert!(e.contains(says), "{e}");
    }
    let named = Columns { air: Column::Named("temperature".into()), ..cols.clone() };
    assert!(read(text.as_bytes(), &named).unwrap_err().contains("\"temperature\""));
    assert!(read(b"time t rh\n", &cols).unwrap_err().contains("separated"));
    assert!(read(b"time,t,rh\n", &cols).is_err());
    assert!(read(text.as_bytes(), &Columns { time: Column::Number(0), ..cols }).is_err());
}

#[test]
fn hostile_logs_never_panic() {
    let input = log(';', 180, |t| t.format("%d.%m.%Y %H:%M").to_string(), true);
    let mut seed = 0x2545_f491_4f6c_dd1du64;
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
            let _ = first_line(&case);
            if let Ok(l) = read(&case, &columns()) {
                for h in [0, 7, 13, 23] {
                    let _ = l.at(at(h, 0, 0), Duration::minutes(-90), Duration::hours(4));
                    let _ = l.at(at(h, 0, 0), Duration::MAX, Duration::MAX);
                }
            }
        }));
        assert!(ok.is_ok(), "{case:?}");
    }
}

#[test]
fn a_named_column_counts_only_within_the_columns_kept() {
    // The 1001st header names the outside air: refused as a number past the last is, not read as a column of none.
    let mut header: Vec<String> = (1..=MAX_COLUMN).map(|i| format!("c{i}")).collect();
    header.push("outside".into());
    let mut data = header.join(",") + "\n";
    let mut row: Vec<String> = vec!["0".into(); MAX_COLUMN + 1];
    row[0] = "2020-03-17T21:00:00".into();
    (row[1], row[2]) = ("20".into(), "50".into());
    data += &(row.join(",") + "\n");
    let cols =
        Columns { time: Column::Number(1), air: Column::Number(2), humidity: Column::Number(3), outside: Some(Column::Named("outside".into())) };
    let e = read(data.as_bytes(), &cols).unwrap_err();
    assert!(e.contains("no column \"outside\""), "{e}");
}

#[test]
fn readings_less_than_a_millisecond_apart_are_weighed_by_their_fraction() {
    let data = "time,air,rh\n2020-03-17T10:00:00.000000,20,50\n2020-03-17T10:00:00.001500,23,50\n";
    let cols = Columns { time: Column::Number(1), air: Column::Number(2), humidity: Column::Number(3), outside: None };
    let log = read(data.as_bytes(), &cols).unwrap();
    let at = |us: u32| {
        let t = chrono::NaiveDate::from_ymd_opt(2020, 3, 17).unwrap().and_hms_micro_opt(10, 0, 0, us).unwrap();
        chrono::FixedOffset::east_opt(0).unwrap().from_local_datetime(&t).unwrap()
    };
    let gap = chrono::Duration::minutes(30);
    let (a, b) = (log.at(at(500), chrono::Duration::zero(), gap).unwrap(), log.at(at(1000), chrono::Duration::zero(), gap).unwrap());
    // A third and two thirds of the way: the second further on, and below the later reading.
    assert!(a.air_c > 20.0 && a.air_c < b.air_c && b.air_c < 23.0, "{} {}", a.air_c, b.air_c);
    assert!(((b.air_c - 20.0) - 2.0 * (a.air_c - 20.0)).abs() < 1e-6, "{} {}", a.air_c, b.air_c);
}
