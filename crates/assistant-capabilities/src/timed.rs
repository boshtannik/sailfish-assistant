use std::process::Command;

use assistant_contract::{ErrorCode, ToolError};

use crate::timers::{Timer, TimerBackend};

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

/// Sailfish `timed` backend using `timedclient-qt5`.
///
/// Events are created with `ticker=<seconds>` and button `TITLE=Dismiss`; event ids are
/// exposed as `timed:<cookie>`. Listing/getting events parses `timedclient-qt5 --info`
/// blocks for the configured application id.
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
            .run(&self.program, &["--info".to_string()])
            .map_err(|error| {
                ToolError::new(
                    ErrorCode::Unavailable,
                    format!("timed backend unavailable: {error}"),
                )
            })
    }

    fn events(&self) -> Result<Vec<Timer>, ToolError> {
        let output = self.info_output()?;
        Ok(parse_timed_info(&output, &self.application))
    }
}

impl TimerBackend for TimedBackend {
    fn create(&mut self, title: &str, duration_seconds: u64) -> Result<Timer, ToolError> {
        if title.contains(';') || title.chars().any(|c| c.is_control()) || title.contains('\'') {
            return Err(ToolError::new(
                ErrorCode::InvalidArgument,
                "title must not contain `;`, `'` or control characters for timed events",
            )
            .with_field("title")
            .retryable(true));
        }
        let dismiss = "TITLE=Dismiss".to_string();
        let event = format!(
            "APPLICATION={};TITLE={};ticker={}",
            self.application, title, duration_seconds
        );
        let args = vec![format!("-b{dismiss}"), format!("-e{event}")];
        let output = self.runner.run(&self.program, &args).map_err(|error| {
            ToolError::new(
                ErrorCode::Unavailable,
                format!("timed create failed: {error}"),
            )
        })?;
        let cookie = parse_cookie(&output).ok_or_else(|| {
            ToolError::new(
                ErrorCode::Unavailable,
                format!("timed did not return a cookie: {}", output.trim()),
            )
        })?;
        Ok(Timer {
            id: format!("timed:{cookie}"),
            title: title.to_string(),
            duration_seconds,
            state: "active".to_string(),
        })
    }

    fn list(&self) -> Result<Vec<Timer>, ToolError> {
        self.events()
    }

    fn get(&self, id: &str) -> Result<Timer, ToolError> {
        let cookie = parse_timed_id(id)?;
        self.events()?
            .into_iter()
            .find(|timer| timer.id == format!("timed:{cookie}"))
            .ok_or_else(|| {
                ToolError::new(ErrorCode::NotFound, format!("timer `{id}` was not found"))
                    .with_field("id")
            })
    }

    fn cancel(&mut self, id: &str) -> Result<(), ToolError> {
        let cookie = parse_timed_id(id)?;
        let output = self
            .runner
            .run(&self.program, &[format!("-c{cookie}")])
            .map_err(|error| {
                ToolError::new(
                    ErrorCode::Unavailable,
                    format!("timed cancel failed: {error}"),
                )
            })?;
        if output.contains("deleted = true") {
            Ok(())
        } else {
            Err(
                ToolError::new(ErrorCode::NotFound, format!("timer `{id}` was not found"))
                    .with_field("id"),
            )
        }
    }
}

fn parse_timed_id(id: &str) -> Result<&str, ToolError> {
    let Some(cookie) = id.strip_prefix("timed:") else {
        return Err(
            ToolError::new(ErrorCode::NotFound, format!("timer `{id}` was not found"))
                .with_field("id"),
        );
    };
    if cookie.is_empty() || !cookie.chars().all(|c| c.is_ascii_digit()) {
        return Err(
            ToolError::new(ErrorCode::NotFound, format!("timer `{id}` was not found"))
                .with_field("id"),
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

fn parse_timed_info(output: &str, application: &str) -> Vec<Timer> {
    #[derive(Default)]
    struct Block {
        cookie: Option<String>,
        application: Option<String>,
        title: Option<String>,
        remaining: Option<u64>,
    }
    fn flush(block: Block, application: &str, out: &mut Vec<Timer>) {
        let Some(cookie) = block.cookie else {
            return;
        };
        if block.application.as_deref() != Some(application) {
            return;
        }
        let Some(title) = block.title else {
            return;
        };
        out.push(Timer {
            id: format!("timed:{cookie}"),
            title,
            duration_seconds: block.remaining.unwrap_or(0),
            state: "active".to_string(),
        });
    }

    let mut out = Vec::new();
    let mut block = Block::default();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(cookie) = trimmed.strip_prefix("Cookie ") {
            flush(block, application, &mut out);
            block = Block {
                cookie: Some(cookie.trim().to_string()),
                ..Block::default()
            };
        } else if block.cookie.is_some() {
            if let Some(value) = attribute_value(trimmed, "APPLICATION") {
                block.application = Some(value);
            } else if let Some(value) = attribute_value(trimmed, "TITLE") {
                block.title = Some(value);
            } else if let Some(rest) = trimmed.strip_prefix("Tick:") {
                if let Some((_, after)) = rest.split_once("(T-") {
                    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if let Ok(value) = digits.parse::<u64>() {
                        block.remaining = Some(value);
                    }
                }
            }
        }
    }
    flush(block, application, &mut out);
    out
}

fn attribute_value(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim();
    let rest = rest.strip_prefix('\'')?;
    let value = rest.strip_suffix('\'')?;
    Some(value.to_string())
}
