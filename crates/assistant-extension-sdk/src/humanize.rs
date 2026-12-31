//! Human-readable labels shared by the host runtime and WASM extensions.
//!
//! Internal ids (`42`, `t3`, `timed:249`) stay in capability payloads for
//! actions, while user-facing replies use note titles (first line, limited
//! words) and timer names/durations/alarm times. Duplicate note titles or
//! identical timer labels are disambiguated by creation order.

use std::collections::HashMap;

use serde_json::Value;

pub const TIMER_KIND_ALARM: &str = "alarm";
pub const TIMER_KIND_COUNTDOWN: &str = "countdown";

/// Format a duration in full English words, e.g. `5 minutes`,
/// `1 hour 30 minutes`, `40 seconds`.
pub fn format_duration_human(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    let mut parts = Vec::new();
    if hours > 0 {
        parts.push(format!("{hours} {}", plural(hours, "hour")));
    }
    if minutes > 0 {
        parts.push(format!("{minutes} {}", plural(minutes, "minute")));
    }
    if secs > 0 || parts.is_empty() {
        parts.push(format!("{secs} {}", plural(secs, "second")));
    }
    parts.join(" ")
}

fn plural(count: u64, singular: &str) -> String {
    if count == 1 {
        singular.to_string()
    } else {
        format!("{singular}s")
    }
}

/// Format seconds since local midnight as `HH:MM` (or `HH:MM:SS` when seconds
/// are non-zero).
pub fn format_clock_time_seconds(seconds_of_day: u64) -> String {
    let seconds = seconds_of_day % (24 * 3600);
    let hour = seconds / 3600;
    let minute = (seconds % 3600) / 60;
    let second = seconds % 60;
    if second == 0 {
        format!("{hour:02}:{minute:02}")
    } else {
        format!("{hour:02}:{minute:02}:{second:02}")
    }
}

pub fn ordinal_word(number: usize) -> String {
    match number {
        1 => "first".to_string(),
        2 => "second".to_string(),
        3 => "third".to_string(),
        4 => "fourth".to_string(),
        5 => "fifth".to_string(),
        6 => "sixth".to_string(),
        7 => "seventh".to_string(),
        8 => "eighth".to_string(),
        9 => "ninth".to_string(),
        10 => "tenth".to_string(),
        other => ordinal_number(other),
    }
}

fn ordinal_number(number: usize) -> String {
    let suffix = if (11..=13).contains(&(number % 100)) {
        "th"
    } else {
        match number % 10 {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        }
    };
    format!("{number}{suffix}")
}

fn field_str<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

pub fn timer_alarm_time_seconds(timer: &Value) -> Option<u64> {
    timer.get("alarm_time_seconds").and_then(Value::as_u64)
}

/// Current live remaining time for countdown timers (seconds from the backend).
pub fn timer_duration_seconds(timer: &Value) -> u64 {
    timer
        .get("duration_seconds")
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

/// Configured duration chosen when the timer was created. Falls back to the
/// live remaining value for legacy/backend payloads that lack the field.
pub fn timer_initial_duration_seconds(timer: &Value) -> u64 {
    timer
        .get("initial_duration_seconds")
        .and_then(Value::as_u64)
        .filter(|seconds| *seconds > 0)
        .unwrap_or_else(|| timer_duration_seconds(timer))
}

pub fn timer_is_alarm(timer: &Value) -> bool {
    field_str(timer, "kind") == TIMER_KIND_ALARM || timer_alarm_time_seconds(timer).is_some()
}

fn is_generic_timer_title(title: &str) -> bool {
    matches!(
        title.trim().to_lowercase().as_str(),
        "" | "timer"
            | "countdown"
            | "alarm"
            | "wake up"
            | "wakeup"
            | "wake-up"
            | "wake up alarm"
            | "wake-up alarm"
    )
}

/// Whether a title is the default wake-up/alarm naming.
pub fn is_wakeup_title(title: &str) -> bool {
    matches!(
        title.trim().to_lowercase().as_str(),
        "wake up" | "wakeup" | "wake-up" | "wake up alarm" | "wake-up alarm"
    )
}

fn title_is_meaningful(title: &str) -> bool {
    !title.trim().is_empty() && !is_generic_timer_title(title)
}

/// Base label for one timer, without duplicate disambiguation:
/// - clock alarms: `wake-up alarm at 06:30` (or with a custom title)
/// - countdown wake-ups: `wake-up alarm for 40 minutes`
/// - unnamed timers: `timer for 5 minutes`
/// - named timers: `"tea" (5 minutes)`
///
/// Timer identity uses the configured initial duration so prompts and choices
/// remain stable while a countdown ticks down.
pub fn timer_label(timer: &Value) -> String {
    timer_label_with_duration(timer, timer_initial_duration_seconds(timer))
}

/// Same shape as [`timer_label`] but using the live remaining value. Useful
/// for showing current countdown progress in the timer list without changing
/// the stable identity label.
pub fn timer_remaining_label(timer: &Value) -> String {
    timer_label_with_duration(timer, timer_duration_seconds(timer))
}

fn timer_label_with_duration(timer: &Value, duration_seconds: u64) -> String {
    let title = field_str(timer, "title").trim();
    let duration = format_duration_human(duration_seconds);
    if timer_is_alarm(timer) {
        if let Some(seconds_of_day) = timer_alarm_time_seconds(timer) {
            let clock = format_clock_time_seconds(seconds_of_day);
            if title_is_meaningful(title) && !is_wakeup_title(title) {
                return format!("wake-up alarm \"{title}\" at {clock}");
            }
            return format!("wake-up alarm at {clock}");
        }
        if title_is_meaningful(title) && !is_wakeup_title(title) {
            return format!("wake-up alarm \"{title}\" for {duration}");
        }
        return format!("wake-up alarm for {duration}");
    }
    if is_wakeup_title(title) {
        return format!("wake-up alarm for {duration}");
    }
    if title_is_meaningful(title) && !is_generic_timer_title(title) {
        return format!("\"{title}\" ({duration})");
    }
    format!("timer for {duration}")
}

/// Labels for a timer list, appending creation-order disambiguation when two
/// or more timers have identical base labels (e.g. two unnamed 5-minute
/// timers).
pub fn timer_labels(timers: &[Value]) -> Vec<String> {
    let bases: Vec<String> = timers.iter().map(timer_label).collect();
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, base) in bases.iter().enumerate() {
        groups.entry(base.to_lowercase()).or_default().push(index);
    }
    let mut labels = bases.clone();
    for mut indices in groups.into_values() {
        if indices.len() < 2 {
            continue;
        }
        indices.sort_by(|&left, &right| compare_timers_created(&timers[left], &timers[right]));
        let total = indices.len();
        for (rank, &index) in indices.iter().enumerate() {
            let suffix = if total == 2 {
                if rank == 0 {
                    "created earlier".to_string()
                } else {
                    "created later".to_string()
                }
            } else {
                format!("created {} of {total}", ordinal_word(rank + 1))
            };
            labels[index] = format!("{} ({suffix})", bases[index]);
        }
    }
    labels
}

fn compare_timers_created(left: &Value, right: &Value) -> std::cmp::Ordering {
    let left_created = left.get("created_ms").and_then(Value::as_u64).unwrap_or(0);
    let right_created = right.get("created_ms").and_then(Value::as_u64).unwrap_or(0);
    left_created
        .cmp(&right_created)
        .then_with(|| compare_ids(field_str(left, "id"), field_str(right, "id")))
}

fn compare_ids(left: &str, right: &str) -> std::cmp::Ordering {
    let numeric = |text: &str| -> Option<u64> {
        let digits: String = text
            .chars()
            .rev()
            .take_while(|ch| ch.is_ascii_digit())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        digits.parse().ok()
    };
    match (numeric(left), numeric(right)) {
        (Some(a), Some(b)) => a.cmp(&b),
        _ => left.cmp(right),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn durations_use_human_words() {
        assert_eq!(format_duration_human(0), "0 seconds");
        assert_eq!(format_duration_human(1), "1 second");
        assert_eq!(format_duration_human(45), "45 seconds");
        assert_eq!(format_duration_human(60), "1 minute");
        assert_eq!(format_duration_human(80), "1 minute 20 seconds");
        assert_eq!(format_duration_human(300), "5 minutes");
        assert_eq!(format_duration_human(3600), "1 hour");
        assert_eq!(format_duration_human(5400), "1 hour 30 minutes");
    }

    #[test]
    fn timer_labels_prefer_names_durations_and_alarm_times() {
        let named = json!({
            "id": "timed:1",
            "title": "tea",
            "duration_seconds": 300,
            "kind": "countdown",
            "state": "active"
        });
        assert_eq!(timer_label(&named), "\"tea\" (5 minutes)");

        let unnamed = json!({
            "id": "timed:2",
            "title": "Timer",
            "duration_seconds": 420,
            "kind": "countdown",
            "state": "active"
        });
        assert_eq!(timer_label(&unnamed), "timer for 7 minutes");

        let alarm = json!({
            "id": "timed:3",
            "title": "Wake up",
            "duration_seconds": 3600,
            "kind": "alarm",
            "alarm_time_seconds": 23400,
            "state": "active"
        });
        assert_eq!(timer_label(&alarm), "wake-up alarm at 06:30");

        let custom_alarm = json!({
            "id": "timed:4",
            "title": "Take pills",
            "duration_seconds": 3600,
            "kind": "alarm",
            "alarm_time_seconds": 25200,
            "state": "active"
        });
        assert_eq!(
            timer_label(&custom_alarm),
            "wake-up alarm \"Take pills\" at 07:00"
        );

        let wake_timer = json!({
            "id": "t5",
            "title": "Wake up",
            "duration_seconds": 2400,
            "kind": "countdown",
            "state": "active"
        });
        assert_eq!(timer_label(&wake_timer), "wake-up alarm for 40 minutes");
    }

    #[test]
    fn duplicate_timer_labels_disambiguate_by_creation_order() {
        let timers = vec![
            json!({
                "id": "timed:2",
                "title": "Timer",
                "duration_seconds": 300,
                "kind": "countdown",
                "created_ms": 20,
                "state": "active"
            }),
            json!({
                "id": "timed:1",
                "title": "Timer",
                "duration_seconds": 300,
                "kind": "countdown",
                "created_ms": 10,
                "state": "active"
            }),
        ];
        let labels = timer_labels(&timers);
        assert_eq!(labels[0], "timer for 5 minutes (created later)");
        assert_eq!(labels[1], "timer for 5 minutes (created earlier)");
    }

    #[test]
    fn timer_identity_uses_initial_duration_while_remaining_uses_live_value() {
        let named = json!({
            "id": "timed:1",
            "title": "pull out the pizza",
            "duration_seconds": 82,
            "initial_duration_seconds": 120,
            "kind": "countdown",
            "state": "active"
        });
        assert_eq!(timer_label(&named), "\"pull out the pizza\" (2 minutes)");
        assert_eq!(
            timer_remaining_label(&named),
            "\"pull out the pizza\" (1 minute 22 seconds)"
        );

        let unnamed = json!({
            "id": "timed:2",
            "title": "Timer",
            "duration_seconds": 82,
            "initial_duration_seconds": 120,
            "kind": "countdown",
            "state": "active"
        });
        assert_eq!(timer_label(&unnamed), "timer for 2 minutes");
        assert_eq!(
            timer_remaining_label(&unnamed),
            "timer for 1 minute 22 seconds"
        );

        let legacy_wake = json!({
            "id": "timed:3",
            "title": "Wake up",
            "duration_seconds": 30,
            "initial_duration_seconds": 120,
            "kind": "countdown",
            "state": "active"
        });
        assert_eq!(timer_label(&legacy_wake), "wake-up alarm for 2 minutes");
        assert_eq!(
            timer_remaining_label(&legacy_wake),
            "wake-up alarm for 30 seconds"
        );

        let clock_alarm = json!({
            "id": "timed:4",
            "title": "Wake up",
            "duration_seconds": 60,
            "kind": "alarm",
            "alarm_time_seconds": 23400,
            "state": "active"
        });
        assert_eq!(timer_label(&clock_alarm), "wake-up alarm at 06:30");
        assert_eq!(
            timer_remaining_label(&clock_alarm),
            "wake-up alarm at 06:30"
        );
    }
}
