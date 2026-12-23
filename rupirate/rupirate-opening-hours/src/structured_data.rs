use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use serde_json::{json, Value};

use crate::error::OpeningHoursError;
use crate::schedule::{
    parse_full_date, parse_weekday_name, weekday_name_capitalized, ExceptionKey, OpeningHours,
};
use crate::time::{OpeningHoursForDay, Time, TimeRange};

impl OpeningHours {
    /// Build a schedule from schema.org `OpeningHoursSpecification`
    /// data: a JSON array of specifications, or a single specification
    /// object. `dayOfWeek` takes names (`"Monday"`) or schema.org URLs
    /// (`"https://schema.org/Monday"`). `validFrom` / `validThrough`
    /// turn a specification into date exceptions. `00:00-00:00` means
    /// closed all day, `23:59` as a closing time means the end of the
    /// day, seconds in times are stripped, and overnight ranges are
    /// allowed. `PublicHolidays` is not supported and errors.
    pub fn create_from_structured_data(value: Value) -> Result<Self, OpeningHoursError> {
        crate::definition::check_value_size(&value, crate::definition::MAX_DEFINITION_SIZE)
            .map_err(|e| OpeningHoursError::InvalidStructuredData(e.to_string()))?;
        let specs = match value {
            Value::Array(specs) => specs,
            Value::Object(_) => vec![value],
            _ => {
                return Err(OpeningHoursError::InvalidStructuredData(
                    "structured data must be an object or an array of objects".to_string(),
                ));
            }
        };
        if specs.len() > 1000 {
            return Err(OpeningHoursError::InvalidStructuredData(
                "too many specifications".to_string(),
            ));
        }
        let mut days: [Vec<TimeRange>; 7] = Default::default();
        let mut exceptions: BTreeMap<ExceptionKey, OpeningHoursForDay> = BTreeMap::new();
        for spec in &specs {
            parse_structured_spec(spec, &mut days, &mut exceptions)?;
        }
        let mut built_days: [OpeningHoursForDay; 7] = Default::default();
        for (i, ranges) in days.into_iter().enumerate() {
            built_days[i] = OpeningHoursForDay::from_ranges(ranges)?;
        }
        Ok(OpeningHours {
            days: built_days,
            exceptions,
            overflow: true,
            ..Default::default()
        })
    }

    /// Like [`create_from_structured_data`](Self::create_from_structured_data),
    /// but from a JSON string.
    pub fn create_from_structured_data_str(s: &str) -> Result<Self, OpeningHoursError> {
        if s.len() > crate::definition::MAX_DEFINITION_SIZE {
            return Err(OpeningHoursError::InvalidStructuredData(
                "structured data is too large".to_string(),
            ));
        }
        let value: Value = serde_json::from_str(s)
            .map_err(|e| OpeningHoursError::InvalidStructuredData(format!("invalid JSON: {e}")))?;
        Self::create_from_structured_data(value)
    }

    /// Export the schedule as schema.org `OpeningHoursSpecification`
    /// data: one specification per distinct set of weekday hours, plus
    /// one per full-date exception. Recurring exceptions and metadata
    /// are not included. Closed days are omitted; a closed exception
    /// date is exported as `00:00-00:00`.
    pub fn as_structured_data(&self) -> Value {
        let mut specs: Vec<Value> = Vec::new();
        for (weekdays, day) in self.for_week_combined() {
            if day.is_empty() {
                continue;
            }
            let day_of_week: Vec<Value> = weekdays
                .iter()
                .map(|d| {
                    json!(format!(
                        "https://schema.org/{}",
                        weekday_name_capitalized(*d)
                    ))
                })
                .collect();
            for range in day.iter() {
                specs.push(json!({
                    "@type": "OpeningHoursSpecification",
                    "dayOfWeek": day_of_week,
                    "opens": range.start.to_string(),
                    // A full-day 00:00-00:00 range exports as closing
                    // at 24:00: on import, 00:00-00:00 means closed.
                    "closes": structured_close(range),
                }));
            }
        }
        for (key, day) in &self.exceptions {
            if let ExceptionKey::Full(date) = key {
                let date_str = date.format("%Y-%m-%d").to_string();
                if day.is_empty() {
                    specs.push(json!({
                        "@type": "OpeningHoursSpecification",
                        "validFrom": date_str,
                        "validThrough": date_str,
                        "opens": "00:00",
                        "closes": "00:00",
                    }));
                } else {
                    for range in day.iter() {
                        specs.push(json!({
                            "@type": "OpeningHoursSpecification",
                            "validFrom": date_str,
                            "validThrough": date_str,
                            "opens": range.start.to_string(),
                            "closes": structured_close(range),
                        }));
                    }
                }
            }
        }
        Value::Array(specs)
    }
}

/// The `closes` value for exporting a range: a full-day
/// `00:00-00:00` range closes at `24:00`, because `00:00-00:00` means
/// closed all day on import.
fn structured_close(range: &TimeRange) -> String {
    if range.is_full_day() && range.end.is_midnight() {
        Time::END_OF_DAY.to_string()
    } else {
        range.end.to_string()
    }
}

/// Parse one schema.org `OpeningHoursSpecification` object into the
/// accumulating weekly ranges and exceptions.
fn parse_structured_spec(
    spec: &Value,
    days: &mut [Vec<TimeRange>; 7],
    exceptions: &mut BTreeMap<ExceptionKey, OpeningHoursForDay>,
) -> Result<(), OpeningHoursError> {
    let invalid = |msg: &str| OpeningHoursError::InvalidStructuredData(msg.to_string());
    let object = spec
        .as_object()
        .ok_or_else(|| invalid("each specification must be a JSON object"))?;

    // dayOfWeek: names or schema.org URLs, one or many.
    let mut weekdays: Vec<Weekday> = Vec::new();
    if let Some(day_of_week) = object.get("dayOfWeek") {
        let names: Vec<&str> = match day_of_week {
            Value::String(s) => vec![s.as_str()],
            Value::Array(items) => {
                if items.len() > 32 {
                    return Err(invalid("dayOfWeek has too many entries"));
                }
                let mut names = Vec::with_capacity(items.len());
                for item in items {
                    names.push(
                        item.as_str()
                            .ok_or_else(|| invalid("dayOfWeek entries must be strings"))?,
                    );
                }
                names
            }
            _ => return Err(invalid("dayOfWeek must be a string or a list of strings")),
        };
        for name in names {
            let short = name
                .trim()
                .strip_prefix("https://schema.org/")
                .or_else(|| name.trim().strip_prefix("http://schema.org/"))
                .unwrap_or(name.trim());
            if short.eq_ignore_ascii_case("PublicHolidays") {
                return Err(invalid(
                    "PublicHolidays is not supported in structured data",
                ));
            }
            let weekday = parse_weekday_name(short)
                .map_err(|_| invalid(&format!("unknown dayOfWeek {name:?}")))?;
            if !weekdays.contains(&weekday) {
                weekdays.push(weekday);
            }
        }
    }

    // opens / closes: "HH:MM" or "HH:MM:SS"; seconds are stripped.
    // A present but non-string value is an error, not a missing one.
    for key in ["opens", "closes", "validFrom", "validThrough"] {
        if let Some(value) = object.get(key) {
            if !value.is_string() {
                return Err(invalid(&format!("\"{key}\" must be a string")));
            }
        }
    }
    let opens = object.get("opens").and_then(|v| v.as_str());
    let closes = object.get("closes").and_then(|v| v.as_str());
    let (opens, closes) = match (opens, closes) {
        (Some(o), Some(c)) => (o, c),
        (None, None) => {
            return Err(invalid("a specification needs \"opens\" and \"closes\""));
        }
        _ => {
            return Err(invalid(
                "a specification needs both \"opens\" and \"closes\"",
            ));
        }
    };
    let open_time = parse_structured_time(opens, false)?;
    let mut close_time = parse_structured_time(closes, true)?;

    // "23:59" as a closing time means the end of the day.
    if closes.trim() == "23:59" || closes.trim().starts_with("23:59:") {
        close_time = Time::END_OF_DAY;
    }

    // validFrom / validThrough: "YYYY-MM-DD", time parts ignored.
    let valid_from = match object.get("validFrom").and_then(|v| v.as_str()) {
        Some(s) => Some(parse_structured_date(s)?),
        None => None,
    };
    let valid_through = match object.get("validThrough").and_then(|v| v.as_str()) {
        Some(s) => Some(parse_structured_date(s)?),
        None => None,
    };
    if valid_through.is_some() && valid_from.is_none() {
        return Err(invalid("\"validThrough\" needs a \"validFrom\""));
    }
    if let (Some(from), Some(through)) = (valid_from, valid_through) {
        if through < from {
            return Err(invalid("validThrough is before validFrom"));
        }
    }

    // 00:00-00:00 means closed all day.
    let closed_all_day = open_time == Time::MIDNIGHT && close_time == Time::MIDNIGHT;
    let range = if closed_all_day {
        None
    } else {
        Some(TimeRange::new(open_time, close_time))
    };

    match (valid_from, weekdays.is_empty()) {
        (Some(from), _) => {
            let through = valid_through.unwrap_or(from);
            let span = (through - from).num_days();
            if span > 366 {
                return Err(invalid(
                    "a validity period longer than 366 days is not supported",
                ));
            }
            let mut date = from;
            loop {
                let applies = weekdays.is_empty() || weekdays.contains(&date.weekday());
                if applies {
                    let key = ExceptionKey::Full(date);
                    if exceptions.len() >= crate::definition::MAX_EXCEPTIONS {
                        return Err(invalid("too many exceptions"));
                    }
                    if exceptions.contains_key(&key) {
                        return Err(OpeningHoursError::DuplicateDefinition(key.formatted()));
                    }
                    let day = match &range {
                        Some(r) => OpeningHoursForDay::from_ranges(vec![r.clone()])?,
                        None => OpeningHoursForDay::new(),
                    };
                    exceptions.insert(key, day);
                }
                if date >= through {
                    break;
                }
                date = date
                    .checked_add_signed(Duration::days(1))
                    .ok_or_else(|| invalid("validity period overflows the calendar"))?;
            }
        }
        (None, false) => {
            let range = match range {
                Some(r) => r,
                None => return Ok(()), // Closed all day: nothing to add.
            };
            for weekday in weekdays {
                days[weekday.num_days_from_monday() as usize].push(range.clone());
            }
        }
        (None, true) => {
            return Err(invalid(
                "a specification needs \"dayOfWeek\" or \"validFrom\"",
            ));
        }
    }
    Ok(())
}

/// Parse a structured-data time: `"HH:MM"` or `"HH:MM:SS"`. Seconds
/// are stripped. `24:00` is accepted as a closing time when
/// `allow_end_of_day` is set.
fn parse_structured_time(s: &str, allow_end_of_day: bool) -> Result<Time, OpeningHoursError> {
    let s = s.trim();
    let invalid = || OpeningHoursError::InvalidTime(s.to_string());
    let mut parts = s.split(':');
    let hour_s = parts.next().ok_or_else(invalid)?;
    let minute_s = parts.next().ok_or_else(invalid)?;
    // Optional seconds are stripped, but they must be a real seconds
    // value: "08:00:99" and "08:00:abc" are errors, as is a fourth part.
    if let Some(seconds_s) = parts.next() {
        let seconds: u32 = if seconds_s.len() == 2 && seconds_s.bytes().all(|b| b.is_ascii_digit())
        {
            seconds_s.parse().map_err(|_| invalid())?
        } else {
            return Err(invalid());
        };
        if seconds >= 60 || parts.next().is_some() {
            return Err(invalid());
        }
    }
    if hour_s.is_empty()
        || hour_s.len() > 2
        || !hour_s.bytes().all(|b| b.is_ascii_digit())
        || minute_s.len() != 2
        || !minute_s.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(invalid());
    }
    let hour: u32 = hour_s.parse().map_err(|_| invalid())?;
    let minute: u32 = minute_s.parse().map_err(|_| invalid())?;
    // 24:00 is only a closing time, never an opening time.
    if hour == 24 {
        if minute == 0 && allow_end_of_day {
            return Ok(Time::END_OF_DAY);
        }
        return Err(OpeningHoursError::InvalidTime(s.to_string()));
    }
    Time::from_hms(hour, minute).ok_or_else(|| OpeningHoursError::InvalidTime(s.to_string()))
}

/// Parse a structured-data date: `"YYYY-MM-DD"`, ignoring any time part
/// after a `T` or a space.
fn parse_structured_date(s: &str) -> Result<NaiveDate, OpeningHoursError> {
    let date_part = s.trim().split(['T', ' ']).next().unwrap_or("");
    parse_full_date(date_part).ok_or_else(|| OpeningHoursError::InvalidDate(s.to_string()))
}
