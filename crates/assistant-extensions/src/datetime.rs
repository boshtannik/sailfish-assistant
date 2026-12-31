//! Small, dependency-free date/time helpers for command rules.
//!
//! Sailfish's `date` implementation does not support `-d`, so calendar math and
//! clock parsing are done locally in Rust from the phone-local date/time strings.

use crate::rules::{parse_duration_text, parse_number};

fn words(input: &str) -> Vec<String> {
    input
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn parse_ymd(text: &str) -> Option<(i32, u32, u32)> {
    let mut parts = text.trim().split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u32>().ok()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

fn format_ymd((year, month, day): (i32, u32, u32)) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

// Howard Hinnant's proleptic Gregorian civil-day conversions.
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = year - i32::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month = month as i32;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day as i32 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era as i64 * 146_097 + doe as i64 - 719_468
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe as i32 + era as i32 * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (mp + if mp < 10 { 3 } else { -9 }) as u32;
    year += i32::from(month <= 2);
    (year, month, day)
}

#[derive(Debug, Clone, Copy, Default)]
struct DateDelta {
    days: i64,
    months: i64,
    years: i64,
}

fn parse_delta_tokens(mut tokens: Vec<String>) -> Option<DateDelta> {
    if tokens.is_empty() {
        return None;
    }
    // Drop polite/filler tails.
    while matches!(tokens.last().map(String::as_str), Some("please" | "pls")) {
        tokens.pop();
    }

    let mut negative = false;
    if tokens.len() >= 2 && tokens[tokens.len() - 2] == "from" && tokens[tokens.len() - 1] == "now"
    {
        tokens.truncate(tokens.len() - 2);
    }
    if tokens.last().map(String::as_str) == Some("ago") {
        tokens.pop();
        negative = true;
    }
    while let Some(first) = tokens.first().map(String::as_str) {
        match first {
            "what" | "date" | "is" | "it" | "will" | "be" | "was" | "that" | "on" | "the"
            | "for" | "about" => {
                tokens.remove(0);
            }
            "in" | "after" | "within" => {
                tokens.remove(0);
            }
            _ => break,
        }
    }
    if tokens.is_empty() {
        return None;
    }
    let cleaned = tokens.join(" ");
    match cleaned.as_str() {
        "today" | "tonight" | "now" | "this day" | "current day" => {
            return Some(DateDelta::default())
        }
        "tomorrow" => {
            return Some(DateDelta {
                days: 1,
                ..Default::default()
            })
        }
        "yesterday" => {
            return Some(DateDelta {
                days: -1,
                ..Default::default()
            })
        }
        "day after tomorrow" => {
            return Some(DateDelta {
                days: 2,
                ..Default::default()
            })
        }
        "day before yesterday" => {
            return Some(DateDelta {
                days: -2,
                ..Default::default()
            })
        }
        "this week" | "this month" | "this year" => return Some(DateDelta::default()),
        _ => {}
    }

    let first = tokens.first()?.as_str();
    if matches!(first, "next" | "last" | "coming") {
        let sign = if first == "last" { -1 } else { 1 };
        let unit = tokens.get(1).map(String::as_str)?;
        if tokens.len() != 2 {
            return None;
        }
        return delta_for_unit(sign, unit);
    }

    let mut index = 1;
    let quantity_i64 = match first {
        "a" | "an" | "one" | "single" => 1,
        "few" => 3,
        "couple" => {
            if tokens.get(1).map(String::as_str) == Some("of") {
                index = 2;
            }
            2
        }
        _ => {
            let mut quantity = parse_small_number(first)?;
            if matches!(tokens.get(1).map(String::as_str), Some("few" | "couple")) {
                // Handles "a few" / "a couple (of)".
                if quantity != 1 {
                    return None;
                }
                let word = tokens[1].as_str();
                quantity = if word == "few" { 3 } else { 2 };
                index = 2;
                if word == "couple" && tokens.get(index).map(String::as_str) == Some("of") {
                    index += 1;
                }
            }
            quantity
        }
    };
    if matches!(
        tokens.get(index).map(String::as_str),
        Some("few" | "couple")
    ) {
        if quantity_i64 != 1 {
            return None;
        }
        let word = tokens[index].as_str();
        let value = if word == "few" { 3 } else { 2 };
        index += 1;
        if word == "couple" && tokens.get(index).map(String::as_str) == Some("of") {
            index += 1;
        }
        let unit = tokens.get(index).map(String::as_str)?;
        if index + 1 != tokens.len() {
            return None;
        }
        return delta_for_unit(if negative { -value } else { value }, unit);
    }
    let unit = tokens.get(index).map(String::as_str)?;
    if index + 1 != tokens.len() {
        return None;
    }
    let signed = if negative {
        -quantity_i64
    } else {
        quantity_i64
    };
    delta_for_unit(signed, unit)
}

fn parse_delta(phrase: &str) -> Option<DateDelta> {
    parse_delta_tokens(words(phrase))
}

/// Parse a relative date phrase from already-tokenized lowercased words and
/// return `(days, months, years)`.
pub fn parse_date_delta_tokens(tokens: &[&str]) -> Option<(i64, i64, i64)> {
    let words: Vec<String> = tokens
        .iter()
        .filter(|token| !token.is_empty())
        .map(|token| token.to_lowercase())
        .collect();
    parse_delta_tokens(words).map(|delta| (delta.days, delta.months, delta.years))
}

fn parse_small_number(token: &str) -> Option<i64> {
    if token == "few" {
        return Some(3);
    }
    if token == "couple" {
        return Some(2);
    }
    parse_number(token).and_then(|value| i64::try_from(value).ok())
}

fn delta_for_unit(amount: i64, unit: &str) -> Option<DateDelta> {
    match unit {
        "day" | "days" => Some(DateDelta {
            days: amount,
            ..Default::default()
        }),
        "week" | "weeks" => Some(DateDelta {
            days: amount * 7,
            ..Default::default()
        }),
        "month" | "months" => Some(DateDelta {
            months: amount,
            ..Default::default()
        }),
        "year" | "years" => Some(DateDelta {
            years: amount,
            ..Default::default()
        }),
        _ => None,
    }
}

fn apply_delta((year, month, day): (i32, u32, u32), delta: DateDelta) -> (i32, u32, u32) {
    let total_months =
        i64::from(year) * 12 + i64::from(month - 1) + delta.years * 12 + delta.months;
    let year = total_months.div_euclid(12) as i32;
    let month = (total_months.rem_euclid(12) + 1) as u32;
    let day = day.min(days_in_month(year, month));
    let days = days_from_civil(year, month, day) + delta.days;
    civil_from_days(days)
}

/// Resolve a relative date offset against `today` (`YYYY-MM-DD`).
/// Returns `(date, label, verb)` for a reply like `"Tomorrow is 2026-12-30."`.
pub fn resolve_date_offset(
    today: &str,
    days: i64,
    months: i64,
    years: i64,
) -> Option<(String, String, String)> {
    let today_date = parse_ymd(today)?;
    let delta = DateDelta {
        days,
        months,
        years,
    };
    let target = apply_delta(today_date, delta);
    let day_diff = days_from_civil(target.0, target.1, target.2)
        - days_from_civil(today_date.0, today_date.1, today_date.2);
    let (label, verb) = match day_diff {
        0 => ("Today", "is"),
        1 => ("Tomorrow", "is"),
        -1 => ("Yesterday", "was"),
        _ => ("It", "is"),
    };
    Some((format_ymd(target), label.to_string(), verb.to_string()))
}

/// Resolve a relative date phrase against `today` (`YYYY-MM-DD`).
/// Returns `(date, label, verb)` for a reply like `"Tomorrow is 2026-12-30."`.
pub fn resolve_date_phrase(today: &str, phrase: &str) -> Option<(String, String, String)> {
    let delta = parse_delta(phrase)?;
    resolve_date_offset(today, delta.days, delta.months, delta.years)
}

fn parse_hms(text: &str) -> Option<i64> {
    let mut parts = text.trim().split(':');
    let hour = parts.next()?.parse::<i64>().ok()?;
    let minute = parts.next()?.parse::<i64>().ok()?;
    let second = parts.next().unwrap_or("0").parse::<i64>().ok()?;
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) {
        return None;
    }
    Some(hour * 3600 + minute * 60 + second)
}

fn format_hm(total_seconds: i64) -> String {
    let seconds = total_seconds.rem_euclid(24 * 3600);
    let hour = seconds / 3600;
    let minute = (seconds % 3600) / 60;
    format!("{hour:02}:{minute:02}")
}

/// Parse a relative time phrase such as `in 2 hours`, `30 minutes ago`,
/// `after half an hour`, `2 hours from now`.
pub fn parse_time_offset_phrase(phrase: &str) -> Option<i64> {
    parse_time_offset_words(words(phrase))
}

/// Parse a relative time phrase from already-tokenized words.
pub fn parse_time_offset_tokens(tokens: &[&str]) -> Option<i64> {
    let words: Vec<String> = tokens
        .iter()
        .filter(|token| !token.is_empty())
        .map(|token| token.to_lowercase())
        .collect();
    parse_time_offset_words(words)
}

fn parse_time_offset_words(mut tokens: Vec<String>) -> Option<i64> {
    if tokens.is_empty() {
        return None;
    }
    let mut negative = false;
    if tokens.last().map(String::as_str) == Some("ago") {
        tokens.pop();
        negative = true;
    } else if tokens.len() >= 2
        && tokens[tokens.len() - 2] == "from"
        && tokens[tokens.len() - 1] == "now"
    {
        tokens.truncate(tokens.len() - 2);
    }
    while let Some(first) = tokens.first().map(String::as_str) {
        if matches!(
            first,
            "is" | "it" | "will" | "be" | "was" | "in" | "after" | "for"
        ) {
            tokens.remove(0);
        } else {
            break;
        }
    }
    if tokens.is_empty() {
        return None;
    }
    let magnitude = parse_duration_text(&tokens.join(" "))? as i64;
    Some(if negative { -magnitude } else { magnitude })
}

pub fn local_time_plus(now_hms: &str, offset_seconds: i64) -> Option<String> {
    let now = parse_hms(now_hms)?;
    Some(format_hm(now + offset_seconds))
}

/// Add a positive offset to a local `HH:MM:SS` time and return `(hour, minute, second)`.
pub fn local_hms_plus(now_hms: &str, offset_seconds: u64) -> Option<(u32, u32, u32)> {
    let now = parse_hms(now_hms)?;
    let total = (now + offset_seconds as i64).rem_euclid(24 * 3600);
    Some((
        (total / 3600) as u32,
        ((total % 3600) / 60) as u32,
        (total % 60) as u32,
    ))
}

struct ClockTime {
    hour: u32,
    minute: u32,
    period: Option<ClockPeriod>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClockPeriod {
    Am,
    Pm,
    Night,
}

fn parse_clock_number(token: &str) -> Option<u32> {
    if token == "oh" {
        return Some(0);
    }
    // Avoid the homophone aliases in the duration parser treating "to"/"for" as numbers.
    if matches!(token, "to" | "too" | "for" | "fore" | "ate" | "won") {
        return None;
    }
    parse_number(token).and_then(|value| u32::try_from(value).ok())
}

fn parse_clock_phrase(phrase: &str) -> Option<ClockTime> {
    parse_clock_words(words(phrase))
}

/// Parse a clock phrase from already-tokenized words into
/// `(hour, minute, period)` where period is `"am"`, `"pm"`, `"night"` or None.
pub fn parse_clock_tokens(tokens: &[&str]) -> Option<(u32, u32, Option<&'static str>)> {
    let words: Vec<String> = tokens
        .iter()
        .filter(|token| !token.is_empty())
        .map(|token| token.to_lowercase())
        .collect();
    // Duration words mean this span is not a clock time ("2 hours", "40 minutes").
    if words.iter().any(|word| {
        matches!(
            word.as_str(),
            "s" | "sec"
                | "secs"
                | "second"
                | "seconds"
                | "m"
                | "min"
                | "mins"
                | "minute"
                | "minutes"
                | "h"
                | "hr"
                | "hrs"
                | "hour"
                | "hours"
                | "day"
                | "days"
        )
    }) {
        return None;
    }
    let clock = parse_clock_words(words)?;
    if clock.hour > 23 || clock.minute > 59 {
        return None;
    }
    let period = match clock.period {
        Some(ClockPeriod::Am) => Some("am"),
        Some(ClockPeriod::Pm) => Some("pm"),
        Some(ClockPeriod::Night) => Some("night"),
        None => None,
    };
    Some((clock.hour, clock.minute, period))
}

fn parse_clock_words(tokens: Vec<String>) -> Option<ClockTime> {
    if tokens.is_empty() {
        return None;
    }
    if tokens.iter().any(|token| token == "noon") {
        return Some(ClockTime {
            hour: 12,
            minute: 0,
            period: Some(ClockPeriod::Pm),
        });
    }
    if tokens.iter().any(|token| token == "midnight") {
        return Some(ClockTime {
            hour: 0,
            minute: 0,
            period: Some(ClockPeriod::Am),
        });
    }
    let has = |word: &str| tokens.iter().any(|token| token == word);
    let period = if has("am") {
        Some(ClockPeriod::Am)
    } else if has("pm") {
        Some(ClockPeriod::Pm)
    } else if has("morning") {
        Some(ClockPeriod::Am)
    } else if has("night") {
        Some(ClockPeriod::Night)
    } else if has("afternoon") || has("evening") {
        Some(ClockPeriod::Pm)
    } else {
        None
    };
    let mut numbers = Vec::new();
    for token in &tokens {
        if matches!(
            token.as_str(),
            "at" | "in"
                | "the"
                | "o"
                | "clock"
                | "oclock"
                | "sharp"
                | "exactly"
                | "on"
                | "am"
                | "pm"
                | "morning"
                | "afternoon"
                | "evening"
                | "night"
                | "a"
                | "an"
        ) {
            continue;
        }
        if let Some(value) = parse_clock_number(token) {
            numbers.push(value);
        }
    }
    let hour = *numbers.first()?;
    let minute = numbers.get(1).copied().unwrap_or(0);
    if minute > 59 {
        return None;
    }
    Some(ClockTime {
        hour,
        minute,
        period,
    })
}

fn clock_targets(time: &ClockTime) -> Option<Vec<u32>> {
    if time.minute > 59 {
        return None;
    }
    match time.period {
        Some(period) => {
            if time.hour > 23 {
                return None;
            }
            let hour = match (period, time.hour) {
                (ClockPeriod::Am, 12) | (ClockPeriod::Night, 12) => 0,
                (ClockPeriod::Am, h) if h <= 11 => h,
                (ClockPeriod::Pm, 12) => 12,
                (ClockPeriod::Pm, h) if h <= 11 => h + 12,
                (ClockPeriod::Pm | ClockPeriod::Night, h) if (13..=23).contains(&h) => h,
                (ClockPeriod::Night, h) if h <= 11 => h + 12,
                _ => return None,
            };
            Some(vec![hour])
        }
        None => {
            if time.hour > 23 {
                return None;
            }
            if time.hour > 12 {
                Some(vec![time.hour])
            } else if time.hour == 0 {
                Some(vec![0])
            } else if time.hour == 12 {
                Some(vec![12, 0])
            } else {
                Some(vec![time.hour, time.hour + 12])
            }
        }
    }
}

/// Parse a clock phrase (`6 am`, `6 pm`, `6 in morning`, `6 in the evening`,
/// `18 30`, `6:30 pm`) and return `(hour, minute, second, seconds_until)` for
/// its next occurrence relative to `now_hms`.
pub fn clock_alarm_from_now(now_hms: &str, phrase: &str) -> Option<(u32, u32, u32, u64)> {
    let clock = parse_clock_phrase(phrase)?;
    clock_alarm_from_clock(now_hms, clock)
}

/// Compute the next occurrence from a typed clock capture
/// `(hour, minute, period)`.
pub fn clock_alarm_from_parts(
    now_hms: &str,
    hour: u32,
    minute: u32,
    period: Option<&str>,
) -> Option<(u32, u32, u32, u64)> {
    let period = match period.map(str::to_lowercase).as_deref() {
        Some("am") => Some(ClockPeriod::Am),
        Some("pm") => Some(ClockPeriod::Pm),
        Some("night") => Some(ClockPeriod::Night),
        _ => None,
    };
    let clock = ClockTime {
        hour,
        minute,
        period,
    };
    clock_alarm_from_clock(now_hms, clock)
}

fn clock_alarm_from_clock(now_hms: &str, clock: ClockTime) -> Option<(u32, u32, u32, u64)> {
    let now = parse_hms(now_hms)?;
    let targets = clock_targets(&clock)?;
    let mut best: Option<(u32, i64)> = None;
    for hour in targets {
        let target = i64::from(hour) * 3600 + i64::from(clock.minute) * 60;
        let mut delta = target - now;
        if delta <= 0 {
            delta += 24 * 3600;
        }
        if best.is_none_or(|(_, current)| delta < current) {
            best = Some((hour, delta));
        }
    }
    best.map(|(hour, delta)| (hour, clock.minute, 0, delta as u64))
}

pub fn format_duration_human(seconds: u64) -> String {
    assistant_extension_sdk::format_duration_human(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock_duration_from_now(now_hms: &str, phrase: &str) -> Option<u64> {
        clock_alarm_from_now(now_hms, phrase).map(|(_, _, _, seconds)| seconds)
    }

    #[test]
    fn relative_dates_cover_days_weeks_months_years() {
        let today = "2026-12-29";
        let cases = [
            ("today", "2026-12-29", "Today", "is"),
            ("tomorrow", "2026-12-30", "Tomorrow", "is"),
            ("yesterday", "2026-12-28", "Yesterday", "was"),
            ("what date will be tomorrow", "2026-12-30", "Tomorrow", "is"),
            ("after a week", "2027-01-05", "It", "is"),
            ("in a week", "2027-01-05", "It", "is"),
            ("in two weeks", "2027-01-12", "It", "is"),
            ("in a month", "2027-01-29", "It", "is"),
            ("in a few months", "2027-03-29", "It", "is"),
            ("in a couple of months", "2027-02-28", "It", "is"),
            ("in 2 years", "2028-12-29", "It", "is"),
            ("next year", "2027-12-29", "It", "is"),
            ("last month", "2026-11-29", "It", "is"),
            ("a week ago", "2026-12-22", "It", "is"),
            ("day after tomorrow", "2026-12-31", "It", "is"),
            ("day before yesterday", "2026-12-27", "It", "is"),
        ];
        for (phrase, date, label, verb) in cases {
            let resolved = resolve_date_phrase(today, phrase).unwrap_or_else(|| panic!("{phrase}"));
            assert_eq!(resolved.0, date, "{phrase}");
            assert_eq!(resolved.1, label, "{phrase}");
            assert_eq!(resolved.2, verb, "{phrase}");
        }
        // Month-end clamping.
        let resolved = resolve_date_phrase("2026-01-31", "in a month").unwrap();
        assert_eq!(resolved.0, "2026-02-28");
        let resolved = resolve_date_phrase("2028-01-31", "in a month").unwrap();
        assert_eq!(resolved.0, "2028-02-29");
    }

    #[test]
    fn relative_time_offsets() {
        assert_eq!(parse_time_offset_phrase("in 2 hours"), Some(7200));
        assert_eq!(parse_time_offset_phrase("after half an hour"), Some(1800));
        assert_eq!(parse_time_offset_phrase("30 minutes ago"), Some(-1800));
        assert_eq!(local_time_plus("23:30:00", 3600).as_deref(), Some("00:30"));
        assert_eq!(local_time_plus("06:45:00", -3600).as_deref(), Some("05:45"));
    }

    #[test]
    fn clock_phrases_convert_to_seconds_until_next_occurrence() {
        let now = "10:00:00";
        assert_eq!(clock_duration_from_now(now, "6 am"), Some(20 * 3600));
        assert_eq!(clock_duration_from_now(now, "6 pm"), Some(8 * 3600));
        assert_eq!(
            clock_duration_from_now(now, "6 in morning"),
            Some(20 * 3600)
        );
        assert_eq!(clock_duration_from_now(now, "6 in evening"), Some(8 * 3600));
        assert_eq!(
            clock_duration_from_now(now, "6 in the evening"),
            Some(8 * 3600)
        );
        assert_eq!(
            clock_duration_from_now(now, "6 30 pm"),
            Some(8 * 3600 + 1800)
        );
        assert_eq!(clock_duration_from_now(now, "18 30"), Some(8 * 3600 + 1800));
        assert_eq!(clock_duration_from_now(now, "11 am"), Some(3600));
        assert_eq!(
            clock_duration_from_now(now, "six thirty pm"),
            Some(8 * 3600 + 1800)
        );
        assert_eq!(clock_duration_from_now("23:00:00", "6 am"), Some(7 * 3600));
        assert_eq!(clock_duration_from_now("06:00:00", "6 am"), Some(24 * 3600));
        assert_eq!(clock_duration_from_now("12:00:00", "noon"), Some(24 * 3600));
        assert_eq!(
            clock_alarm_from_now("10:00:00", "6 pm"),
            Some((18, 0, 0, 8 * 3600))
        );
        assert_eq!(
            clock_alarm_from_now("10:00:00", "6 am"),
            Some((6, 0, 0, 20 * 3600))
        );
        assert_eq!(
            clock_alarm_from_now("19:00:00", "6"),
            Some((6, 0, 0, 11 * 3600))
        );
    }
}
