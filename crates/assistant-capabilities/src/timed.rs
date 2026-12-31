use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use assistant_contract::{ErrorCode, ToolError};
use assistant_extension_sdk::humanize::{TIMER_KIND_ALARM, TIMER_KIND_COUNTDOWN};

use crate::timers::{Timer, TimerBackend};

const TIMED_ID_PREFIX: &str = "timed:";
const INFO_FLAG: &str = "--info";
const EVENT_FLAG_PREFIX: &str = "-e";
const RECURRENCE_FLAG_PREFIX: &str = "-r";
const CANCEL_FLAG_PREFIX: &str = "-c";
const NEMO_ALARMS_APPLICATION: &str = "nemoalarms";
const APPLICATION_ATTR: &str = "APPLICATION";
const CREATOR_ATTR: &str = "creator";
const TITLE_ATTR: &str = "TITLE";
const TIME_OF_DAY_ATTR: &str = "timeOfDayWithSeconds";
const TRIGGER_TIME_ATTR: &str = "triggerTime";
const EVENT_TYPE_ATTR: &str = "type";
const CREATED_DATE_ATTR: &str = "createdDate";
const COOKIE_LINE_PREFIX: &str = "Cookie ";
const TICK_LINE_PREFIX: &str = "Tick:";
const TICK_REMAINING_PREFIX: &str = "(T-";
const DELETED_MARKER: &str = "deleted = true";
const CLOCK_APP_PROCESS: &str = "jolla-clock";

/// Abstraction over `timedclient-qt5` execution for testability.
pub trait CommandRunner: Send {
    fn run(&self, program: &str, args: &[String]) -> Result<String, String>;
}

#[derive(Debug, Default)]
pub struct SystemCommandRunner;

impl CommandRunner for SystemCommandRunner {
    fn run(&self, program: &str, args: &[String]) -> Result<String, String> {
        let output = Command::new(program)
            .args(args)
            .output()
            .map_err(|error| format!("spawn `{program}`: {error}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.success() {
            Ok(format!("{stdout}{stderr}"))
        } else {
            Err(format!(
                "`{program}` exited with {}: {}",
                output.status,
                format!("{stdout}{stderr}").trim()
            ))
        }
    }
}

struct EventMeta<'a> {
    title: &'a str,
    duration_seconds: u64,
    kind: &'a str,
    alarm_time_seconds: Option<u64>,
    created_ms: u64,
}

/// Sailfish `timed` backend using `timedclient-qt5`.
///
/// Events are created in Sailfish Clock's `nemoalarms` format (`type=countdown`
/// for timers, `type=clock` for one-shot alarms) and tagged with `creator=<app>`
/// so limited and controlled by this assistant while appearing in the Clock app.
/// Event ids are exposed as `timed:<cookie>`; listing/getting parses
/// `timedclient-qt5 --info` blocks for `APPLICATION=nemoalarms` + our creator tag.
pub struct TimedBackend {
    application: String,
    program: String,
    runner: Box<dyn CommandRunner>,
}

impl TimedBackend {
    pub fn new(application: impl Into<String>) -> Self {
        Self::with_runner(
            application,
            "timedclient-qt5",
            Box::new(SystemCommandRunner),
        )
    }

    pub fn with_runner(
        application: impl Into<String>,
        program: impl Into<String>,
        runner: Box<dyn CommandRunner>,
    ) -> Self {
        Self {
            application: application.into(),
            program: program.into(),
            runner,
        }
    }

    fn info_output(&self) -> Result<String, ToolError> {
        self.runner
            .run(&self.program, &[INFO_FLAG.to_string()])
            .map_err(|error| {
                ToolError::new(
                    ErrorCode::Unavailable,
                    format!("timed backend unavailable: {error}."),
                )
                .with_hint(
                    "tell the user the timer service is unavailable; do not retry in a loop.",
                )
            })
    }

    fn events(&self) -> Result<Vec<Timer>, ToolError> {
        let output = self.info_output()?;
        Ok(parse_timed_info(&output, &self.application))
    }

    /// Nemo.Alarms' `AlarmsModel` doesn't discover alarms/timers created by
    /// other processes while the Clock app is already prestarted/running.
    /// Stop the background Clock process after a timed mutation so its next
    /// launch repopulates the alarm/timer list from timed.
    fn refresh_clock_app(&self) {
        let _ = self
            .runner
            .run("pkill", &["-x".to_string(), CLOCK_APP_PROCESS.to_string()]);
    }

    fn add_event(
        &self,
        event: &str,
        prefix_args: &[String],
        meta: EventMeta<'_>,
    ) -> Result<Timer, ToolError> {
        let mut args = prefix_args.to_vec();
        args.push(format!("{EVENT_FLAG_PREFIX}{event}"));
        let output = self.runner.run(&self.program, &args).map_err(|error| {
            ToolError::new(
                ErrorCode::Unavailable,
                format!("timed create failed: {error}."),
            )
            .with_hint("tell the user the timer could not be created; do not retry in a loop.")
        })?;
        let cookie = parse_cookie(&output).ok_or_else(|| {
            ToolError::new(
                ErrorCode::Unavailable,
                format!("timed did not return a cookie: {}.", output.trim()),
            )
            .with_hint("tell the user the timer service returned an unexpected response; do not claim the timer was created.")
        })?;
        self.refresh_clock_app();
        Ok(Timer {
            id: format!("{TIMED_ID_PREFIX}{cookie}"),
            title: meta.title.to_string(),
            duration_seconds: meta.duration_seconds,
            state: "active".to_string(),
            kind: meta.kind.to_string(),
            initial_duration_seconds: if meta.kind == TIMER_KIND_COUNTDOWN {
                Some(meta.duration_seconds)
            } else {
                None
            },
            alarm_time_seconds: meta.alarm_time_seconds,
            created_ms: Some(meta.created_ms),
        })
    }
}

impl TimerBackend for TimedBackend {
    fn create(&mut self, title: &str, duration_seconds: u64) -> Result<Timer, ToolError> {
        validate_event_title(title)?;
        let now_secs = now_epoch_secs();
        let created_ms = now_epoch_millis();
        let trigger_time = now_secs.saturating_add(duration_seconds);
        let event = format!(
            "{APPLICATION_ATTR}={NEMO_ALARMS_APPLICATION};\
             {TITLE_ATTR}={title};\
             alarm;reminder;keepAlive;\
             type=countdown;\
             {TIME_OF_DAY_ATTR}={duration_seconds};\
             triggerTime={trigger_time};\
             createdDate={created_ms};\
             {CREATOR_ATTR}={};\
             ticker={duration_seconds}",
            self.application
        );
        self.add_event(
            &event,
            &[],
            EventMeta {
                title,
                duration_seconds,
                kind: TIMER_KIND_COUNTDOWN,
                alarm_time_seconds: None,
                created_ms,
            },
        )
    }

    fn create_alarm(
        &mut self,
        title: &str,
        hour: u32,
        minute: u32,
        second: u32,
        duration_seconds: u64,
    ) -> Result<Timer, ToolError> {
        validate_event_title(title)?;
        if hour > 23 || minute > 59 || second > 59 {
            return Err(
                ToolError::new(ErrorCode::InvalidArgument, "alarm time is out of range.")
                    .with_field("when"),
            );
        }
        let created_ms = now_epoch_millis();
        let time_of_day = u64::from(hour) * 3600 + u64::from(minute) * 60 + u64::from(second);
        // Match the event produced by Sailfish Clock's Nemo.Alarms AlarmObject:
        // one-shot clock alarm in the Alarms tab with daily recurrence fields.
        let event = format!(
            "{APPLICATION_ATTR}={NEMO_ALARMS_APPLICATION};\
             {TITLE_ATTR}={title};\
             alarm;reminder;boot;keepAlive;singleShot;\
             maximalTimeoutSnoozeCounter=2;\
             type=clock;\
             {TIME_OF_DAY_ATTR}={time_of_day};\
             createdDate={created_ms};\
             {CREATOR_ATTR}={}",
            self.application
        );
        let recurrence = format!(
            "{RECURRENCE_FLAG_PREFIX}hour={hour};minute={minute};everyDayOfWeek;everyDayOfMonth;everyMonth"
        );
        self.add_event(
            &event,
            &[recurrence],
            EventMeta {
                title,
                duration_seconds,
                kind: TIMER_KIND_ALARM,
                alarm_time_seconds: Some(time_of_day),
                created_ms,
            },
        )
    }

    fn list(&self) -> Result<Vec<Timer>, ToolError> {
        self.events()
    }

    fn get(&self, id: &str) -> Result<Timer, ToolError> {
        let cookie = parse_timed_id(id)?;
        self.events()?
            .into_iter()
            .find(|timer| timer.id == format!("{TIMED_ID_PREFIX}{cookie}"))
            .ok_or_else(|| {
                ToolError::new(ErrorCode::NotFound, format!("timer `{id}` was not found."))
                    .with_field("id")
                    .with_hint(
                        "call `timers_list` to get currently active timer ids; do not guess ids.",
                    )
            })
    }

    fn cancel(&mut self, id: &str) -> Result<(), ToolError> {
        let cookie = parse_timed_id(id)?;
        let output = self
            .runner
            .run(&self.program, &[format!("{CANCEL_FLAG_PREFIX}{cookie}")])
            .map_err(|error| {
                ToolError::new(
                    ErrorCode::Unavailable,
                    format!("timed cancel failed: {error}."),
                )
                .with_hint(
                    "tell the user the timer could not be cancelled; do not retry in a loop.",
                )
            })?;
        if output.contains(DELETED_MARKER) {
            self.refresh_clock_app();
            Ok(())
        } else {
            Err(
                ToolError::new(ErrorCode::NotFound, format!("timer `{id}` was not found."))
                    .with_field("id")
                    .with_hint(
                        "call `timers_list` to get currently active timer ids; do not guess ids.",
                    ),
            )
        }
    }
}

fn parse_timed_id(id: &str) -> Result<&str, ToolError> {
    let Some(cookie) = id.strip_prefix(TIMED_ID_PREFIX) else {
        return Err(
            ToolError::new(ErrorCode::NotFound, format!("timer `{id}` was not found."))
                .with_field("id")
                .with_hint("call `timers_list` to get currently active timer ids (ids look like `timed:<number>`); do not guess ids."),
        );
    };
    if cookie.is_empty() || !cookie.chars().all(|c| c.is_ascii_digit()) {
        return Err(
            ToolError::new(ErrorCode::NotFound, format!("timer `{id}` was not found."))
                .with_field("id")
                .with_hint("call `timers_list` to get currently active timer ids (ids look like `timed:<number>`); do not guess ids."),
        );
    }
    Ok(cookie)
}

fn parse_cookie(output: &str) -> Option<String> {
    let after = output.split("cookie is ").nth(1)?;
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        Some(digits)
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn now_epoch_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn validate_event_title(title: &str) -> Result<(), ToolError> {
    if title.trim().is_empty()
        || title.chars().count() > 120
        || title.contains(';')
        || title.chars().any(|c| c.is_control())
        || title.contains('\'')
    {
        return Err(ToolError::new(
            ErrorCode::InvalidArgument,
            "timer title must be 1..=120 characters and not contain `;`, `'` or control characters for timed events.",
        )
        .with_field("title")
        .with_hint("remove those characters from `title` and retry.")
        .retryable(true));
    }
    Ok(())
}

fn parse_timed_info(output: &str, creator: &str) -> Vec<Timer> {
    parse_timed_info_at(output, creator, now_epoch_secs())
}

fn parse_timed_info_at(output: &str, creator: &str, now_secs: u64) -> Vec<Timer> {
    #[derive(Default)]
    struct Block {
        cookie: Option<String>,
        application: Option<String>,
        creator: Option<String>,
        title: Option<String>,
        remaining: Option<u64>,
        time_of_day: Option<u64>,
        trigger_time: Option<u64>,
        event_type: Option<String>,
        created_ms: Option<u64>,
    }
    fn flush(block: Block, creator: &str, now_secs: u64, out: &mut Vec<Timer>) {
        let Some(cookie) = block.cookie else {
            return;
        };
        if block.application.as_deref() != Some(NEMO_ALARMS_APPLICATION)
            || block.creator.as_deref() != Some(creator)
        {
            return;
        }
        let Some(title) = block.title else {
            return;
        };
        let kind = if block.event_type.as_deref() == Some("clock") {
            TIMER_KIND_ALARM
        } else {
            TIMER_KIND_COUNTDOWN
        };
        let alarm_time_seconds = if kind == TIMER_KIND_ALARM {
            block.time_of_day
        } else {
            None
        };
        let duration_seconds = if kind == TIMER_KIND_ALARM {
            block.remaining.or(block.time_of_day).unwrap_or(0)
        } else {
            block
                .remaining
                .or_else(|| {
                    block
                        .trigger_time
                        .map(|trigger| trigger.saturating_sub(now_secs))
                })
                .or(block.time_of_day)
                .unwrap_or(0)
        };
        out.push(Timer {
            id: format!("{TIMED_ID_PREFIX}{cookie}"),
            title,
            duration_seconds,
            state: "active".to_string(),
            kind: kind.to_string(),
            initial_duration_seconds: if kind == TIMER_KIND_COUNTDOWN {
                block.time_of_day
            } else {
                None
            },
            alarm_time_seconds,
            created_ms: block.created_ms,
        });
    }

    let mut out = Vec::new();
    let mut block = Block::default();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(cookie) = trimmed.strip_prefix(COOKIE_LINE_PREFIX) {
            flush(block, creator, now_secs, &mut out);
            block = Block {
                cookie: Some(cookie.trim().to_string()),
                ..Block::default()
            };
        } else if block.cookie.is_some() {
            if let Some(value) = attribute_value(trimmed, APPLICATION_ATTR) {
                block.application = Some(value);
            } else if let Some(value) = attribute_value(trimmed, CREATOR_ATTR) {
                block.creator = Some(value);
            } else if let Some(value) = attribute_value(trimmed, TITLE_ATTR) {
                block.title = Some(value);
            } else if let Some(value) = attribute_value(trimmed, TIME_OF_DAY_ATTR) {
                block.time_of_day = value.parse::<u64>().ok();
            } else if let Some(value) = attribute_value(trimmed, TRIGGER_TIME_ATTR) {
                block.trigger_time = value.parse::<u64>().ok();
            } else if let Some(value) = attribute_value(trimmed, EVENT_TYPE_ATTR) {
                block.event_type = Some(value);
            } else if let Some(value) = attribute_value(trimmed, CREATED_DATE_ATTR) {
                block.created_ms = value.parse::<u64>().ok();
            } else if let Some(rest) = trimmed.strip_prefix(TICK_LINE_PREFIX) {
                if let Some((_, after)) = rest.split_once(TICK_REMAINING_PREFIX) {
                    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if let Ok(value) = digits.parse::<u64>() {
                        block.remaining = Some(value);
                    }
                }
            }
        }
    }
    flush(block, creator, now_secs, &mut out);
    out
}

fn attribute_value(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    let rest = rest.strip_prefix('\'')?;
    let value = rest.strip_suffix('\'')?;
    Some(value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_uses_running_remaining_time_from_trigger_time() {
        let output = "Cookie 249
  APPLICATION = 'nemoalarms'
  TITLE = 'Timer'
  createdDate = '1798574566209'
  creator = 'sailfish_assistant'
  timeOfDayWithSeconds = '420'
  triggerTime = '1000'
  type = 'countdown'
  Tick: 0 (inactive)

Cookie 251
  APPLICATION = 'nemoalarms'
  TITLE = 'Wake up'
  createdDate = '1798585294291'
  creator = 'sailfish_assistant'
  timeOfDayWithSeconds = '36000'
  type = 'clock'
  Tick: 0 (inactive)
";
        let timers = parse_timed_info_at(output, "sailfish_assistant", 910);
        assert_eq!(timers.len(), 2);
        assert_eq!(timers[0].duration_seconds, 90);
        assert_eq!(timers[0].kind, TIMER_KIND_COUNTDOWN);
        assert_eq!(timers[1].kind, TIMER_KIND_ALARM);
        assert_eq!(timers[1].alarm_time_seconds, Some(36000));
        assert_eq!(timers[1].duration_seconds, 36000);

        let expired = parse_timed_info_at(output, "sailfish_assistant", 1000);
        assert_eq!(expired[0].duration_seconds, 0);
    }
}
