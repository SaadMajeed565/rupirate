use std::str::FromStr;

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use chrono_tz::Tz;
use serde_json::{json, Map, Value};

use crate::builder::OpeningHoursBuilder;
use crate::error::OpeningHoursError;
use crate::schedule::{
    parse_full_date, parse_month_day, parse_weekday_name, split_range_key, weekday_from_monday,
    weekday_name, ExceptionKey, OpeningHours,
};
use crate::time::{OpeningHoursForDay, TimeRange};

/// Largest definition / structured-data input accepted, measured
/// as total string bytes plus node count. Definitions are small;
/// a megabyte of JSON is already far beyond a real schedule.
pub(crate) const MAX_DEFINITION_SIZE: usize = 1024 * 1024;
/// Largest `data` metadata value on one day/range. Exception ranges
/// clone the day (data included) once per date, so unbounded data
/// amplifies by the range length.
const MAX_DATA_SIZE: usize = 64 * 1024;
/// Most exceptions one schedule may hold, however they were added.
pub(crate) const MAX_EXCEPTIONS: usize = 10_000;

/// Iteratively measure a JSON value (string bytes + nodes), with a
/// depth cap, and refuse it past `limit`.
pub(crate) fn check_value_size(value: &Value, limit: usize) -> Result<(), OpeningHoursError> {
    let mut total = 0usize;
    let mut stack: Vec<(&Value, usize)> = vec![(value, 0)];
    while let Some((value, depth)) = stack.pop() {
        if depth > 64 {
            return Err(OpeningHoursError::InvalidDefinition(
                "definition is nested too deeply".to_string(),
            ));
        }
        total = total.saturating_add(1);
        match value {
            Value::String(s) => total = total.saturating_add(s.len()),
            Value::Array(items) => {
                for item in items {
                    stack.push((item, depth + 1));
                }
            }
            Value::Object(map) => {
                for (key, item) in map {
                    total = total.saturating_add(key.len());
                    stack.push((item, depth + 1));
                }
            }
            _ => {}
        }
        if total > limit {
            return Err(OpeningHoursError::InvalidDefinition(format!(
                "definition exceeds {limit} bytes"
            )));
        }
    }
    Ok(())
}

/// Parse one range item from a JSON definition: a string
/// (`"09:00-17:00"`) or an object with `"hours"` and optional `"data"`.
fn parse_range_item(value: &Value) -> Result<TimeRange, OpeningHoursError> {
    match value {
        Value::String(s) => TimeRange::parse(s),
        Value::Object(map) => {
            for key in map.keys() {
                if key != "hours" && key != "data" {
                    return Err(OpeningHoursError::InvalidDefinition(format!(
                        "unknown key {key:?} in a range object: only \"hours\" and \"data\" are allowed"
                    )));
                }
            }
            let hours = map.get("hours").and_then(|v| v.as_str()).ok_or_else(|| {
                OpeningHoursError::InvalidDefinition(
                    "a range object needs a string \"hours\" value".to_string(),
                )
            })?;
            let mut range = TimeRange::parse(hours)?;
            if let Some(data) = map.get("data") {
                check_value_size(data, MAX_DATA_SIZE)?;
                range = range.with_data(data.clone());
            }
            Ok(range)
        }
        _ => Err(OpeningHoursError::InvalidDefinition(
            "a range must be a string or an object with \"hours\"".to_string(),
        )),
    }
}

/// Parse the `"hours"` value of a day definition: one string or a list
/// of range items.
fn parse_hours_value(value: &Value) -> Result<Vec<TimeRange>, OpeningHoursError> {
    match value {
        Value::String(s) => Ok(vec![TimeRange::parse(s)?]),
        Value::Array(items) => {
            if items.len() > 128 {
                return Err(OpeningHoursError::InvalidDefinition(
                    "a day has too many ranges".to_string(),
                ));
            }
            items.iter().map(parse_range_item).collect()
        }
        _ => Err(OpeningHoursError::InvalidDefinition(
            "\"hours\" must be a string or a list of ranges".to_string(),
        )),
    }
}

/// Parse a day definition: a list of ranges, or an object with a
/// `"hours"` key plus optional `"data"`.
pub(crate) fn parse_day_definition(
    value: &Value,
    merge: bool,
    ignore_data: bool,
) -> Result<OpeningHoursForDay, OpeningHoursError> {
    let (ranges, data) = match value {
        Value::Array(_) => (parse_hours_value(value)?, None),
        Value::Object(map) => {
            for key in map.keys() {
                if key != "hours" && key != "data" {
                    return Err(OpeningHoursError::InvalidDefinition(format!(
                        "unknown key {key:?} in a day object: only \"hours\" and \"data\" are allowed"
                    )));
                }
            }
            let hours = map.get("hours").ok_or_else(|| {
                OpeningHoursError::InvalidDefinition(
                    "a day object needs an \"hours\" key".to_string(),
                )
            })?;
            let ranges = parse_hours_value(hours)?;
            if let Some(data) = map.get("data") {
                check_value_size(data, MAX_DATA_SIZE)?;
            }
            (ranges, map.get("data").cloned())
        }
        _ => {
            return Err(OpeningHoursError::InvalidDefinition(
                "a day must be a list of ranges or an object with \"hours\"".to_string(),
            ));
        }
    };
    let mut day = if merge {
        OpeningHoursForDay::from_merged_ranges(ranges, ignore_data)?
    } else {
        OpeningHoursForDay::from_ranges(ranges)?
    };
    if let Some(data) = data {
        day = day.with_data(data);
    }
    Ok(day)
}

/// Parse a day key from a JSON definition: one weekday name, or a range
/// such as `"monday to friday"` or `"monday - wednesday"`.
fn parse_day_key(key: &str) -> Result<Vec<Weekday>, OpeningHoursError> {
    let lower = key.to_lowercase();
    if let Ok(day) = parse_weekday_name(&lower) {
        return Ok(vec![day]);
    }
    let (start_s, end_s) = lower
        .split_once(" to ")
        .or_else(|| lower.split_once(" - "))
        .ok_or_else(|| OpeningHoursError::InvalidDay(key.to_string()))?;
    let start = parse_weekday_name(start_s.trim())?;
    let end = parse_weekday_name(end_s.trim())?;
    let start_n = start.num_days_from_monday();
    let end_n = end.num_days_from_monday();
    if start_n > end_n {
        return Err(OpeningHoursError::InvalidDay(format!(
            "day range {key:?} is reversed"
        )));
    }
    Ok((start_n..=end_n).map(weekday_from_monday).collect())
}

/// Parse an IANA timezone name.
fn parse_timezone_name(s: &str) -> Result<Tz, OpeningHoursError> {
    Tz::from_str(s).map_err(|_| OpeningHoursError::InvalidTimezone(s.to_string()))
}

/// Insert one exception into a builder, erroring on duplicates.
fn insert_exception(
    builder: OpeningHoursBuilder,
    key: ExceptionKey,
    day: OpeningHoursForDay,
) -> Result<OpeningHoursBuilder, OpeningHoursError> {
    builder.set_exception(key, day)
}

/// Expand an exception date-range key (`"12-24 to 12-26"` or
/// `"2024-06-25 to 2024-07-01"`) into single-date keys. Reversed ranges
/// error; full-date ranges longer than 366 days error.
fn expand_exception_range(
    start_s: &str,
    end_s: &str,
) -> Result<Vec<ExceptionKey>, OpeningHoursError> {
    if let (Some(start), Some(end)) = (parse_full_date(start_s), parse_full_date(end_s)) {
        if end < start {
            return Err(OpeningHoursError::InvalidDate(format!(
                "exception range {start_s:?} to {end_s:?} is reversed"
            )));
        }
        let span = (end - start).num_days();
        if span > 366 {
            return Err(OpeningHoursError::InvalidDate(format!(
                "exception range {start_s:?} to {end_s:?} spans more than 366 days"
            )));
        }
        let mut keys = Vec::with_capacity((span + 1) as usize);
        let mut date = start;
        loop {
            keys.push(ExceptionKey::Full(date));
            if date >= end {
                break;
            }
            date = date.checked_add_signed(Duration::days(1)).ok_or_else(|| {
                OpeningHoursError::InvalidDate(format!(
                    "exception range {start_s:?} to {end_s:?} overflows the calendar"
                ))
            })?;
        }
        return Ok(keys);
    }
    if let (Some(start), Some(end)) = (parse_month_day(start_s), parse_month_day(end_s)) {
        if end < start {
            return Err(OpeningHoursError::InvalidDate(format!(
                "exception range {start_s:?} to {end_s:?} is reversed; split year-end holidays into two ranges"
            )));
        }
        let mut keys = Vec::new();
        let mut current = start;
        loop {
            keys.push(ExceptionKey::Recurring(current.0, current.1));
            if current >= end {
                break;
            }
            let date =
                NaiveDate::from_ymd_opt(2024, current.0, current.1).unwrap() + Duration::days(1);
            current = (date.month(), date.day());
        }
        return Ok(keys);
    }
    Err(OpeningHoursError::InvalidDate(format!(
        "exception range {start_s:?} to {end_s:?}: both sides must be full dates or both month/day dates"
    )))
}

impl OpeningHours {
    /// Build a schedule from a JSON definition, usually written with
    /// `serde_json::json!`. Days are English weekday names (or ranges
    /// such as `"monday to friday"`); exceptions map date keys to day
    /// definitions. Overlapping ranges on one day are an error: use
    /// [`create_and_merge_overlapping_ranges`](Self::create_and_merge_overlapping_ranges)
    /// to merge them instead.
    ///
    /// ```rust
    /// use rupirate_opening_hours::OpeningHours;
    /// use serde_json::json;
    ///
    /// let hours = OpeningHours::create(json!({
    ///     "monday": ["09:00-12:00", "13:00-18:00"],
    ///     "exceptions": {
    ///         "2016-12-25": [],
    ///         "01-01": [],
    ///         "12-25": ["09:00-12:00"]
    ///     }
    /// })).unwrap();
    /// assert!(hours.is_open_on("monday").unwrap());
    /// ```
    pub fn create(definition: Value) -> Result<Self, OpeningHoursError> {
        Self::create_inner(definition, false, false)
    }

    /// Like [`create`](Self::create), but overlapping ranges on a day
    /// are merged instead of erroring. With `ignore_data` false, only
    /// ranges with equal metadata are merged; ranges left overlapping
    /// because their metadata differs still error.
    pub fn create_and_merge_overlapping_ranges(
        definition: Value,
        ignore_data: bool,
    ) -> Result<Self, OpeningHoursError> {
        Self::create_inner(definition, true, ignore_data)
    }

    /// Merge the overlapping ranges in a JSON definition and return the
    /// merged definition. With `ignore_data` false, only ranges with
    /// equal metadata are merged.
    pub fn merge_overlapping_ranges(
        definition: Value,
        ignore_data: bool,
    ) -> Result<Value, OpeningHoursError> {
        let hours = Self::create_and_merge_overlapping_ranges(definition, ignore_data)?;
        Ok(hours.to_definition())
    }

    fn create_inner(
        definition: Value,
        merge: bool,
        ignore_data: bool,
    ) -> Result<Self, OpeningHoursError> {
        check_value_size(&definition, MAX_DEFINITION_SIZE)?;
        let object = definition.as_object().ok_or_else(|| {
            OpeningHoursError::InvalidDefinition("definition must be a JSON object".to_string())
        })?;
        let mut builder = OpeningHoursBuilder {
            merge_overlapping: merge,
            ignore_data,
            ..Default::default()
        };
        for (key, value) in object {
            match key.as_str() {
                "overflow" => {
                    let overflow = value.as_bool().ok_or_else(|| {
                        OpeningHoursError::InvalidDefinition(
                            "\"overflow\" must be a boolean".to_string(),
                        )
                    })?;
                    builder = builder.overflow(overflow);
                }
                "timezone" => {
                    builder = parse_timezone_value(builder, value)?;
                }
                "exceptions" => {
                    let exceptions = value.as_object().ok_or_else(|| {
                        OpeningHoursError::InvalidDefinition(
                            "\"exceptions\" must be a JSON object".to_string(),
                        )
                    })?;
                    if exceptions.len() > MAX_EXCEPTIONS {
                        return Err(OpeningHoursError::InvalidDefinition(
                            "too many exceptions".to_string(),
                        ));
                    }
                    for (exc_key, exc_value) in exceptions {
                        let day = parse_day_definition(exc_value, merge, ignore_data)?;
                        if let Some((start_s, end_s)) = split_range_key(exc_key) {
                            for exc in expand_exception_range(&start_s, &end_s)? {
                                builder = insert_exception(builder, exc, day.clone())?;
                            }
                        } else if let Some(date) = parse_full_date(exc_key) {
                            builder = insert_exception(builder, ExceptionKey::Full(date), day)?;
                        } else if let Some((month, day_num)) = parse_month_day(exc_key) {
                            builder = insert_exception(
                                builder,
                                ExceptionKey::Recurring(month, day_num),
                                day,
                            )?;
                        } else {
                            return Err(OpeningHoursError::InvalidDate(exc_key.clone()));
                        }
                    }
                }
                _ => {
                    let days = parse_day_key(key)?;
                    let day = parse_day_definition(value, merge, ignore_data)?;
                    for weekday in days {
                        builder = builder.set_day_checked(weekday, day.clone())?;
                    }
                }
            }
        }
        Ok(builder.build())
    }

    /// Serialize the schedule back to a JSON definition (the same shape
    /// [`create`](Self::create) reads). Filters cannot be serialized
    /// and are left out.
    pub fn to_definition(&self) -> Value {
        let mut map = Map::new();
        for (i, day) in self.days.iter().enumerate() {
            map.insert(
                weekday_name(weekday_from_monday(i as u32)).to_string(),
                day_to_json(day),
            );
        }
        if !self.exceptions.is_empty() {
            let mut exceptions = Map::new();
            for (key, day) in &self.exceptions {
                exceptions.insert(key.formatted(), day_to_json(day));
            }
            map.insert("exceptions".to_string(), Value::Object(exceptions));
        }
        if self.overflow {
            map.insert("overflow".to_string(), json!(true));
        }
        match (self.timezone, self.output_timezone) {
            (Some(input), Some(output)) => {
                map.insert(
                    "timezone".to_string(),
                    json!({"input": input.name(), "output": output.name()}),
                );
            }
            (Some(input), None) => {
                map.insert("timezone".to_string(), json!(input.name()));
            }
            (None, Some(output)) => {
                map.insert("timezone".to_string(), json!({"output": output.name()}));
            }
            (None, None) => {}
        }
        Value::Object(map)
    }
}

/// Serialize one day to its JSON definition form.
fn day_to_json(day: &OpeningHoursForDay) -> Value {
    let hours: Vec<Value> = day
        .ranges
        .iter()
        .map(|r| match &r.data {
            Some(data) => json!({"hours": r.to_string(), "data": data}),
            None => Value::String(r.to_string()),
        })
        .collect();
    match &day.data {
        Some(data) => json!({"hours": hours, "data": data}),
        None => Value::Array(hours),
    }
}

/// Parse the `"timezone"` value of a JSON definition: a string, or an
/// object with `"input"` and/or `"output"` IANA names.
fn parse_timezone_value(
    mut builder: OpeningHoursBuilder,
    value: &Value,
) -> Result<OpeningHoursBuilder, OpeningHoursError> {
    match value {
        Value::String(s) => {
            builder = builder.timezone(parse_timezone_name(s)?);
        }
        Value::Object(map) => {
            for (key, val) in map {
                let name = val.as_str().ok_or_else(|| {
                    OpeningHoursError::InvalidDefinition(
                        "timezone names must be strings".to_string(),
                    )
                })?;
                match key.as_str() {
                    "input" => builder = builder.timezone(parse_timezone_name(name)?),
                    "output" => builder = builder.output_timezone(parse_timezone_name(name)?),
                    _ => {
                        return Err(OpeningHoursError::InvalidDefinition(format!(
                            "unknown timezone key {key:?}"
                        )));
                    }
                }
            }
        }
        _ => {
            return Err(OpeningHoursError::InvalidDefinition(
                "\"timezone\" must be a string or an object with \"input\"/\"output\"".to_string(),
            ));
        }
    }
    Ok(builder)
}
