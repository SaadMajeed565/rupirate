//! Hostile red-team tests for rupirate-opening-hours: malformed
//! strings, hostile JSON, calendar edges, and DST gaps. Everything here
//! runs against local code and local test data only.

use chrono::{
    Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Weekday,
};
use chrono_tz::Tz;
use rupirate_opening_hours::{OpeningHours, OpeningHoursError, SearchOptions, Time, TimeRange};
use serde_json::json;

fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, m, d)
        .unwrap()
        .and_time(NaiveTime::from_hms_opt(h, min, 0).unwrap())
}

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn shop() -> OpeningHours {
    OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .tuesday("09:00-17:00")
        .unwrap()
        .build()
}

// ------------------------------------------------------- Malformed times

#[test]
fn hostile_time_strings() {
    for s in [
        "",
        " ",
        "-",
        "09:00",
        "09:00-",
        "-17:00",
        "09:00-17:00-18:00",
        "24:00-02:00",
        "24:01-25:00",
        "12:60-13:00",
        "12:00-12:60",
        "ab:cd-ef:gh",
        "09:00–17:00", // en dash, not a hyphen
        "09:00—17:00", // em dash
        "09:00 -17:00 extra",
        "09:00:30-17:00",
        "１２:００-１７:００", // full-width digits
    ] {
        assert!(TimeRange::parse(s).is_err(), "{s:?} should not parse");
    }
    // Whitespace around the pieces is fine.
    assert!(TimeRange::parse(" 09:00 - 17:00 ").is_ok());
    assert!(TimeRange::parse("9:00-17:00").is_ok());
}

#[test]
fn hostile_time_values() {
    for s in [
        "", "9", "9:", ":30", "24:00", "24:01", "99:99", "12:345", "ab:cd",
    ] {
        if s == "24:00" {
            assert!(Time::parse(s).is_ok());
        } else {
            assert!(Time::parse(s).is_err(), "{s:?} should not parse");
        }
    }
}

// -------------------------------------------------------- Hostile JSON

#[test]
fn hostile_json_definitions() {
    for value in [
        json!(null),
        json!("monday"),
        json!(42),
        json!([]),
        json!({"monday": 42}),
        json!({"monday": [42]}),
        json!({"monday": [{"hours": 42}]}),
        json!({"monday": {"data": "no hours"}}),
        json!({"funday": ["09:00-12:00"]}),
        json!({"monday to funday": ["09:00-12:00"]}),
        json!({"friday to monday": ["09:00-12:00"]}),
        json!({"monday": ["09:00-12:00", "11:00-13:00"]}),
        json!({"overflow": "yes"}),
        json!({"timezone": 42}),
        json!({"timezone": "-05:00"}),
        json!({"timezone": {"input": "Not/AZone"}}),
        json!({"timezone": {"bogus": "UTC"}}),
        json!({"exceptions": []}),
        json!({"exceptions": {"not-a-date": []}}),
        json!({"exceptions": {"2026-13-01": []}}),
        json!({"exceptions": {"2026-02-30": []}}),
        json!({"exceptions": {"13-01": []}}),
        json!({"exceptions": {"12-25 to 12-24": []}}),
        json!({"exceptions": {"2026-12-25 to 2026-12-24": []}}),
        json!({"exceptions": {"2026-12-25 to 12-26": []}}),
        json!({"exceptions": {"2020-01-01 to 2021-01-02": []}}),
        json!({"bogus-key": ["09:00-12:00"]}),
    ] {
        assert!(
            OpeningHours::create(value.clone()).is_err(),
            "{value} should not create a schedule"
        );
    }
}

#[test]
fn hostile_exception_range_overlap() {
    // Two exception ranges covering the same date error.
    assert!(matches!(
        OpeningHours::create(json!({
            "exceptions": {
                "12-24 to 12-26": [],
                "12-25": ["09:00-12:00"],
            }
        })),
        Err(OpeningHoursError::DuplicateDefinition(_))
    ));
    // A day range overlapping another day range errors.
    assert!(matches!(
        OpeningHours::create(json!({
            "monday to wednesday": ["09:00-12:00"],
            "tuesday to thursday": ["09:00-12:00"],
        })),
        Err(OpeningHoursError::DuplicateDefinition(_))
    ));
}

#[test]
fn hostile_structured_data() {
    for value in [
        json!(null),
        json!("text"),
        json!(42),
        json!([42]),
        json!([{"dayOfWeek": "Funday", "opens": "08:00", "closes": "12:00"}]),
        json!([{"dayOfWeek": "Monday", "opens": "08:00"}]),
        json!([{"dayOfWeek": "Monday", "closes": "12:00"}]),
        json!([{"dayOfWeek": "Monday", "opens": "25:00", "closes": "12:00"}]),
        json!([{"dayOfWeek": "Monday", "opens": "24:00", "closes": "12:00"}]),
        json!([{"dayOfWeek": "PublicHolidays", "opens": "08:00", "closes": "12:00"}]),
        json!([{"dayOfWeek": "https://schema.org/PublicHolidays", "opens": "08:00", "closes": "12:00"}]),
        json!([{"opens": "08:00", "closes": "12:00"}]),
        json!([{"dayOfWeek": "Monday", "opens": "08:00", "closes": "12:00", "validThrough": "2026-12-25"}]),
        json!([{"dayOfWeek": "Monday", "opens": "08:00", "closes": "12:00", "validFrom": "2026-12-25", "validThrough": "2026-12-24"}]),
        json!([{"dayOfWeek": "Monday", "opens": "08:00", "closes": "12:00", "validFrom": "not-a-date"}]),
        json!([{"dayOfWeek": "Monday", "opens": "08:00", "closes": "12:00", "validFrom": "2026-01-01", "validThrough": "2027-01-03"}]),
        // Two specs with overlapping hours on the same day.
        json!([
            {"dayOfWeek": "Monday", "opens": "08:00", "closes": "12:00"},
            {"dayOfWeek": "Monday", "opens": "11:00", "closes": "13:00"}
        ]),
    ] {
        assert!(
            OpeningHours::create_from_structured_data(value.clone()).is_err(),
            "{value} should not import"
        );
    }
    assert!(OpeningHours::create_from_structured_data_str("{bad json").is_err());
    assert!(OpeningHours::create_from_structured_data_str("[]").is_ok());
}

// ------------------------------------------------------ Calendar edges

#[test]
fn searches_do_not_hang_on_empty_or_full_schedules() {
    let empty = OpeningHours::builder().build();
    assert_eq!(empty.next_open_at(at(2026, 12, 7, 10, 0)), None);
    assert_eq!(empty.next_close_at(at(2026, 12, 7, 10, 0)), None);
    assert_eq!(empty.previous_open_at(at(2026, 12, 7, 10, 0)), None);
    assert_eq!(empty.previous_close_at(at(2026, 12, 7, 10, 0)), None);
    assert_eq!(empty.current_open_range(at(2026, 12, 7, 10, 0)), None);

    // Always open: next close is tomorrow midnight, not a hang.
    let always = OpeningHours::builder()
        .weekdays(
            &[
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
                Weekday::Sat,
                Weekday::Sun,
            ],
            &["00:00-24:00"],
        )
        .unwrap()
        .build();
    assert_eq!(
        always.next_close_at(at(2026, 12, 7, 10, 0)),
        Some(at(2026, 12, 8, 0, 0))
    );
    // And next open skips to the next day's range start.
    assert_eq!(
        always.next_open_at(at(2026, 12, 7, 10, 0)),
        Some(at(2026, 12, 8, 0, 0))
    );
}

#[test]
fn leap_day_and_february_edges() {
    let h = OpeningHours::builder()
        .recurring_exception(2, 29, &["10:00-12:00"])
        .unwrap()
        .monday("09:00-17:00")
        .unwrap()
        .build();
    // 2028-02-29 is a Tuesday: the recurring exception applies.
    assert!(h.is_open_at(at(2028, 2, 29, 11, 0)));
    assert!(!h.is_open_at(at(2028, 2, 29, 13, 0)));
    // 2027 has no Feb 29; nothing special happens.
    assert!(!h.is_open_at(at(2027, 2, 28, 11, 0)));
}

#[test]
fn subsecond_boundaries() {
    let h = shop();
    // 11:59:59.999 is open; 12:00:00.000 is closed.
    let just_before = at(2026, 12, 7, 11, 59) + Duration::nanoseconds(999_999_999);
    assert!(h.is_open_at(just_before));
    assert!(!h.is_open_at(at(2026, 12, 7, 12, 0)));
    // 08:59:59.999 is closed; 09:00:00.000 is open.
    let before_open = at(2026, 12, 7, 8, 59) + Duration::nanoseconds(999_999_999);
    assert!(!h.is_open_at(before_open));
    assert!(h.is_open_at(at(2026, 12, 7, 9, 0)));
}

#[test]
fn search_options_zero_cap_and_until() {
    let h = shop();
    // A cap in the past: the cap comes back instead of a real opening.
    assert_eq!(
        h.next_open_at_with(
            at(2026, 12, 7, 7, 0),
            SearchOptions {
                cap: Some(at(2026, 12, 7, 6, 0)),
                search_until: None,
            },
        ),
        Some(at(2026, 12, 7, 6, 0))
    );
    // search_until exactly at the next opening still counts.
    assert_eq!(
        h.next_open_at_with(
            at(2026, 12, 7, 7, 0),
            SearchOptions {
                cap: None,
                search_until: Some(at(2026, 12, 7, 9, 0)),
            },
        ),
        Some(at(2026, 12, 7, 9, 0))
    );
}

#[test]
fn diff_with_reversed_and_zero_spans() {
    let h = shop();
    assert_eq!(
        h.diff_in_open_seconds(at(2026, 12, 7, 10, 0), at(2026, 12, 7, 10, 0)),
        0.0
    );
    assert_eq!(
        h.diff_in_closed_seconds(at(2026, 12, 7, 10, 0), at(2026, 12, 7, 10, 0)),
        0.0
    );
    // A span that starts and ends inside the same closed gap.
    assert_eq!(
        h.diff_in_open_minutes(at(2026, 12, 7, 12, 0), at(2026, 12, 7, 13, 0)),
        0.0
    );
    assert_eq!(
        h.diff_in_closed_minutes(at(2026, 12, 7, 12, 0), at(2026, 12, 7, 13, 0)),
        60.0
    );
}

#[test]
fn is_open_on_hostile_inputs() {
    let h = shop();
    for s in [
        "",
        " ",
        "mondayy",
        "2026-13-01",
        "2026-02-30",
        "13-40",
        "12/25",
        "Mon",
    ] {
        // "Mon" is accepted (three-letter abbreviation); the rest error.
        if s == "Mon" {
            assert!(h.is_open_on(s).is_ok());
        } else {
            assert!(h.is_open_on(s).is_err(), "{s:?} should error");
        }
    }
    // "13-40" is not a valid month/day; "12/25" is the wrong separator.
    assert!(h.for_day_name("funday").is_err());
    assert!(h.for_day_name("MONDAY").is_ok());
}

#[test]
fn hand_built_midnight_start_range_is_skipped_not_fatal() {
    // TimeRange::new is public, so a caller can build a range starting
    // at 24:00 even though parse rejects it. Queries must skip it,
    // never panic or return a bogus time.
    let h = OpeningHours::builder()
        .day_ranges(
            Weekday::Mon,
            vec![TimeRange::new(
                Time::END_OF_DAY,
                Time::parse("02:00").unwrap(),
            )],
        )
        .unwrap()
        .tuesday("09:00-17:00")
        .unwrap()
        .build();
    assert_eq!(
        h.next_open_at(at(2026, 12, 7, 7, 0)),
        Some(at(2026, 12, 8, 9, 0))
    );
    assert!(!h.is_open_at(at(2026, 12, 7, 10, 0)));
}

#[test]
fn dst_gap_closing_returns_none() {
    // A range closing inside the spring-forward gap has no local
    // closing time: the tz query returns None instead of guessing.
    let mut h = OpeningHours::builder()
        .sunday("01:00-02:30")
        .unwrap()
        .build();
    h.set_timezone(Some(Tz::America__New_York));
    let sunday = Tz::America__New_York
        .with_ymd_and_hms(2026, 3, 8, 1, 15, 0)
        .unwrap();
    assert_eq!(h.next_close_at_tz(sunday), None);
}

#[test]
fn huge_diff_span_terminates() {
    // A year-long diff walks one day at a time; it must finish and be
    // exact. 2026 has 52 Mondays and 52 Tuesdays: 52*3h + 52*8h.
    let h = shop();
    let hours = h.diff_in_open_hours(at(2026, 1, 1, 0, 0), at(2027, 1, 1, 0, 0));
    assert_eq!(hours, 52.0 * 3.0 + 52.0 * 8.0);
}

#[test]
fn midnight_edge_durations() {
    // Table-driven fuzz over adversarial strings.
    for s in [
        "00:00-00:00",
        "00:00-24:00",
        "23:59-24:00",
        "23:59-00:00",
        "00:01-00:00",
        "12:00-12:00",
        "12:00-12:01",
        "00:00-00:01",
    ] {
        let parsed = TimeRange::parse(s).unwrap();
        assert_eq!(parsed.duration_minutes(), {
            let (sh, sm) = (parsed.start().hours(), parsed.start().minutes());
            let (eh, em) = (parsed.end().hours(), parsed.end().minutes());
            let start = sh * 60 + sm;
            let end = eh * 60 + em;
            if end > start {
                end - start
            } else {
                1440 - start + end
            }
        });
    }
}

/// Brute-force oracle check: the search and diff methods must agree
/// with an independent minute-by-minute implementation built from raw
/// range tuples, over a schedule with split days, an overnight range,
/// a same-day range overlapping the spill, and exceptions.
#[test]
fn search_methods_agree_with_minute_oracle() {
    // Raw schedule, as (start, end) minutes since midnight.
    // Overnight ranges have end <= start.
    fn raw_weekday(day: Weekday) -> Vec<(u16, u16)> {
        match day {
            Weekday::Mon => vec![(540, 720), (780, 1020)],
            Weekday::Tue => vec![(540, 1020)],
            Weekday::Fri => vec![(1320, 120)],
            Weekday::Sat => vec![(60, 180)],
            _ => vec![],
        }
    }

    fn raw_for_date(d: NaiveDate) -> Vec<(u16, u16)> {
        if d == date(2026, 12, 7) {
            return vec![]; // closed by exception
        }
        if d.month() == 12 && d.day() == 25 {
            return vec![(600, 840)]; // recurring Christmas hours
        }
        raw_weekday(d.weekday())
    }

    fn oracle_open(t: NaiveDateTime) -> bool {
        let m = t.time().hour() * 60 + t.time().minute();
        let m = m as u16;
        for (s, e) in raw_for_date(t.date()) {
            if e > s && m >= s && m < e {
                return true;
            }
            if e <= s && m >= s {
                return true;
            }
        }
        if let Some(y) = t.date().checked_sub_signed(Duration::days(1)) {
            for (s, e) in raw_for_date(y) {
                if e <= s && m < e {
                    return true;
                }
            }
        }
        false
    }

    fn range_starts_on(d: NaiveDate) -> Vec<NaiveDateTime> {
        raw_for_date(d)
            .into_iter()
            .map(|(s, _)| {
                d.and_time(NaiveTime::from_hms_opt((s / 60) as u32, (s % 60) as u32, 0).unwrap())
            })
            .collect()
    }

    fn range_ends_on(d: NaiveDate) -> Vec<NaiveDateTime> {
        raw_for_date(d)
            .into_iter()
            .map(|(s, e)| {
                // A 24:00 end closes at midnight starting the next day.
                let end_day = if e > s && e != 1440 {
                    d
                } else {
                    d + Duration::days(1)
                };
                let end_time = if e == 1440 {
                    NaiveTime::from_hms_opt(0, 0, 0).unwrap()
                } else {
                    NaiveTime::from_hms_opt((e / 60) as u32, (e % 60) as u32, 0).unwrap()
                };
                end_day.and_time(end_time)
            })
            .collect()
    }

    fn oracle_next_open(t: NaiveDateTime) -> Option<NaiveDateTime> {
        let mut best: Option<NaiveDateTime> = None;
        for offset in 0..8 {
            let d = t.date() + Duration::days(offset);
            for c in range_starts_on(d) {
                if c > t {
                    best = Some(match best {
                        None => c,
                        Some(b) => b.min(c),
                    });
                }
            }
        }
        best
    }

    fn oracle_next_close(t: NaiveDateTime) -> Option<NaiveDateTime> {
        if oracle_open(t) {
            let mut best: Option<NaiveDateTime> = None;
            for (s, e) in raw_for_date(t.date()) {
                let m = (t.time().hour() * 60 + t.time().minute()) as u16;
                if (e > s && m >= s && m < e) || (e <= s && m >= s) {
                    let end_day = if e > s {
                        t.date()
                    } else {
                        t.date() + Duration::days(1)
                    };
                    let end_dt = end_day.and_time(
                        NaiveTime::from_hms_opt((e / 60) as u32, (e % 60) as u32, 0).unwrap(),
                    );
                    best = Some(match best {
                        None => end_dt,
                        Some(b) => b.max(end_dt),
                    });
                }
            }
            if let Some(y) = t.date().checked_sub_signed(Duration::days(1)) {
                let m = (t.time().hour() * 60 + t.time().minute()) as u16;
                for (s, e) in raw_for_date(y) {
                    if e <= s && m < e {
                        let end_dt = t.date().and_time(
                            NaiveTime::from_hms_opt((e / 60) as u32, (e % 60) as u32, 0).unwrap(),
                        );
                        best = Some(match best {
                            None => end_dt,
                            Some(b) => b.max(end_dt),
                        });
                    }
                }
            }
            best
        } else {
            let open = oracle_next_open(t)?;
            oracle_next_close(open)
        }
    }

    fn oracle_previous_open(t: NaiveDateTime) -> Option<NaiveDateTime> {
        let mut best: Option<NaiveDateTime> = None;
        for offset in 0..8 {
            let d = t.date() - Duration::days(offset);
            for c in range_starts_on(d) {
                if c <= t {
                    best = Some(match best {
                        None => c,
                        Some(b) => b.max(c),
                    });
                }
            }
        }
        best
    }

    fn oracle_previous_close(t: NaiveDateTime) -> Option<NaiveDateTime> {
        let mut best: Option<NaiveDateTime> = None;
        for offset in 0..8 {
            let d = t.date() - Duration::days(offset);
            for e in range_ends_on(d) {
                if e <= t {
                    best = Some(match best {
                        None => e,
                        Some(b) => b.max(e),
                    });
                }
            }
        }
        best
    }

    let h = OpeningHours::builder()
        .overflow(true)
        .day(Weekday::Mon, &["09:00-12:00", "13:00-17:00"])
        .unwrap()
        .tuesday("09:00-17:00")
        .unwrap()
        .day(Weekday::Fri, &["22:00-02:00"])
        .unwrap()
        .day(Weekday::Sat, &["01:00-03:00"])
        .unwrap()
        .close_on(date(2026, 12, 7))
        .unwrap()
        .recurring_exception(12, 25, &["10:00-14:00"])
        .unwrap()
        .build();

    // Query every 37 minutes over nine days, plus exact boundaries.
    let mut queries: Vec<NaiveDateTime> = Vec::new();
    let mut t = at(2026, 12, 6, 0, 0);
    while t < at(2026, 12, 15, 0, 0) {
        queries.push(t);
        t += Duration::minutes(37);
    }
    for (d, hh, mm) in [
        (7, 9, 0),
        (7, 12, 0),
        (7, 13, 0),
        (11, 22, 0),
        (12, 2, 0),
        (12, 1, 0),
        (25, 10, 0),
        (25, 14, 0),
    ] {
        queries.push(at(2026, 12, d, hh, mm));
    }

    for q in queries {
        assert_eq!(h.is_open_at(q), oracle_open(q), "is_open_at {q}");
        assert_eq!(h.next_open_at(q), oracle_next_open(q), "next_open_at {q}");
        assert_eq!(
            h.next_close_at(q),
            oracle_next_close(q),
            "next_close_at {q}"
        );
        assert_eq!(
            h.previous_open_at(q),
            oracle_previous_open(q),
            "previous_open_at {q}"
        );
        assert_eq!(
            h.previous_close_at(q),
            oracle_previous_close(q),
            "previous_close_at {q}"
        );
    }

    // Diffs: count open minutes between whole-minute endpoints.
    for (a, b) in [
        (at(2026, 12, 6, 0, 0), at(2026, 12, 13, 0, 0)),
        (at(2026, 12, 11, 21, 0), at(2026, 12, 12, 4, 0)),
        (at(2026, 12, 7, 0, 0), at(2026, 12, 8, 0, 0)),
        (at(2026, 12, 25, 0, 0), at(2026, 12, 26, 0, 0)),
    ] {
        let mut count = 0u32;
        let mut m = a;
        while m < b {
            if oracle_open(m) {
                count += 1;
            }
            m += Duration::minutes(1);
        }
        assert_eq!(h.diff_in_open_minutes(a, b), count as f64, "diff {a}..{b}");
    }
}

// ------------------------------------------------- 0.2.0 hardening pass

#[test]
fn strict_time_and_date_parsing() {
    // Signs, single-digit minutes, and inner whitespace are rejected.
    for s in ["+9:00", "9:5", "09: 00", "09 :00", "009:00"] {
        assert!(Time::parse(s).is_err(), "{s:?} should not parse");
    }
    assert!(Time::parse("9:05").is_ok());
    // Signed or space-padded date parts in definitions are rejected.
    for value in [
        json!({"exceptions": {"+2026-12-25": []}}),
        json!({"exceptions": {"2026-+12-25": []}}),
        json!({"exceptions": {"12-+25": []}}),
        json!({"monday": [{"hours": "09:00-12:00", "datas": 1}]}),
        json!({"monday": {"hours": ["09:00-12:00"], "datas": 1}}),
    ] {
        assert!(
            OpeningHours::create(value.clone()).is_err(),
            "{value} should not create a schedule"
        );
    }
}

#[test]
fn structured_data_strictness_and_full_day_round_trip() {
    for value in [
        json!([{"dayOfWeek": "Monday", "opens": "08:00:99", "closes": "12:00"}]),
        json!([{"dayOfWeek": "Monday", "opens": "08:00:ab", "closes": "12:00"}]),
        json!([{"dayOfWeek": "Monday", "opens": "08:00:00:00", "closes": "12:00"}]),
        json!([{"dayOfWeek": "Monday", "opens": 8, "closes": "12:00"}]),
        json!([{"dayOfWeek": "Monday", "opens": "08:00", "closes": "12:00", "validFrom": 20261225}]),
    ] {
        assert!(
            OpeningHours::create_from_structured_data(value.clone()).is_err(),
            "{value} should not import"
        );
    }
    // Duplicate weekdays in one specification are one weekday.
    let h = OpeningHours::create_from_structured_data(json!([{
        "dayOfWeek": ["Monday", "Monday"],
        "opens": "08:00", "closes": "12:00"
    }]))
    .unwrap();
    assert!(h.is_open_at(at(2026, 12, 7, 10, 0)));
    // A full-day 00:00-00:00 schedule survives structured export/import:
    // it exports as closing at 24:00, not as the closed-all-day form.
    let full = OpeningHours::builder()
        .monday("00:00-00:00")
        .unwrap()
        .build();
    let exported = full.as_structured_data();
    assert_eq!(exported[0]["closes"], json!("24:00"));
    let back = OpeningHours::create_from_structured_data(exported).unwrap();
    assert!(back.is_open_at(at(2026, 12, 7, 10, 0)));
}

#[test]
fn day_limit_is_clamped() {
    let mut h = shop();
    h.set_day_limit(usize::MAX);
    assert_eq!(h.day_limit(), OpeningHours::MAX_DAY_LIMIT);
    // The clamped search still terminates and finds the next opening.
    assert_eq!(
        h.next_open_at(at(2026, 12, 7, 7, 0)),
        Some(at(2026, 12, 7, 9, 0))
    );
    let built = OpeningHours::builder().day_limit(usize::MAX).build();
    assert_eq!(built.day_limit(), OpeningHours::MAX_DAY_LIMIT);
}

#[test]
fn schedule_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<OpeningHours>();
    let h = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .filter(|_| None)
        .build();
    let shared = std::sync::Arc::new(h);
    let clone = std::sync::Arc::clone(&shared);
    let handle = std::thread::spawn(move || clone.is_open_at(at(2026, 12, 7, 10, 0)));
    assert!(handle.join().unwrap());
}

#[test]
fn diff_weekly_arithmetic_matches_the_walk() {
    // Monday 09:00-17:00 plus a Sunday overnight range that spills
    // across the week boundary into Monday.
    let h = OpeningHours::builder()
        .overflow(true)
        .monday("09:00-17:00")
        .unwrap()
        .sunday("22:00-02:00")
        .unwrap()
        .build();
    // One week Monday 00:00 to Monday 00:00: spill 2h + Monday 8h +
    // Sunday evening 2h = 12h.
    assert_eq!(
        h.diff_in_open_hours(at(2026, 12, 7, 0, 0), at(2026, 12, 14, 0, 0)),
        12.0
    );
    // 52 whole weeks through the arithmetic path.
    assert_eq!(
        h.diff_in_open_hours(at(2026, 12, 7, 0, 0), at(2027, 12, 6, 0, 0)),
        52.0 * 12.0
    );
    // A long span with partial head and tail, checked against a
    // brute-force minute count.
    let start = at(2026, 12, 9, 6, 30);
    let end = at(2027, 3, 31, 18, 45);
    let mut minutes = 0u64;
    let mut cursor = start;
    while cursor < end {
        if h.is_open_at(cursor) {
            minutes += 1;
        }
        cursor += Duration::minutes(1);
    }
    assert_eq!(h.diff_in_open_minutes(start, end), minutes as f64);
    // A century of a plain weekday schedule stays exact and fast.
    let weekdays = OpeningHours::builder()
        .weekdays(
            &[
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
            ],
            &["09:00-17:00"],
        )
        .unwrap()
        .build();
    // 2026-12-07 is a Monday; 100 years of weeks is not a whole number
    // of weeks, so compare two spans 52 weeks apart instead.
    let a = weekdays.diff_in_open_hours(at(2026, 12, 7, 0, 0), at(2126, 12, 7, 0, 0));
    let b = weekdays.diff_in_open_hours(at(2027, 12, 6, 0, 0), at(2127, 12, 6, 0, 0));
    assert_eq!(a, b);
    assert!(a > 200_000.0);
}
