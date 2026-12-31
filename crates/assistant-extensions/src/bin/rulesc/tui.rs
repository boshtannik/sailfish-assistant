//! Interactive TUI debugger for the Sailfish template compiler/parser.
//!
//! Uses the public `assistant_extensions::trace` API, which in turn consumes
//! the compiler's own `CompiledRule` / `TraceAst` structures. Nothing here
//! reimplements template parsing; compiler/AST changes automatically flow into
//! the displayed trace.

use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use assistant_extensions::trace::{
    display_width, render_candidate_chart, slice_display, trace_input, truncate_display,
    CandidateTrace, DebugReport,
};
use assistant_extensions::{compiled_extension_dir, CompiledRule, CompiledRules, MatchStatus};
use serde_json::Value;
use std::collections::BTreeMap;
use unicode_width::UnicodeWidthChar;

const DEFAULT_EXAMPLES: &[&str] = &[
    "what time is it",
    "set a timer for 5 minutes",
    "wake me up at 6 in the evening",
    "write a note to buy bread",
    "add milk to the last note",
    "delete that note",
    "extend an last node with butter",
    "what date in a week",
    "eliminate this timer",
    "set a timer for",
];

const SUGGESTION_THRESHOLD: f64 = 0.50;
const CHART_MARKER: char = '\u{1}';
const CHART_SEPARATOR: char = '\u{2}';
const CHART_TAG_WIDTH: usize = 8;

struct Options {
    examples: Option<PathBuf>,
    templates: Vec<String>,
    color: bool,
}

fn usage() -> &'static str {
    "rulesc tui — interactive template/AST/confidence debugger\n\n\
USAGE:\n  \
  rulesc tui [--examples FILE] [--template <template.json|extension-dir>]...\n\
  rulesc tui [--no-color] FILE.txt [template...]\n\n\
KEYS:\n  \
  ↑/↓ or k/j      select example sentence\n  \
  Tab/→ or ←      cycle parsed candidates (exact/fuzzy/incomplete)\n  \
  PgUp/PgDn/u/d   scroll trace vertically\n  \
  [ / ]           pan chart horizontally\n  \
  g/G             top/bottom of trace\n  \
  v               toggle template/pattern overview\n  \
  h or ?          unfold/fold the in-TUI legend\n  \
  r               reload templates and examples from disk (live edit)\n  \
  q / Ctrl-C      quit\n\n\
Templates may be standalone template JSON exports or extension package directories.\n\
Edit files in another terminal/editor and press r to rebuild and re-trace."
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut examples = None;
    let mut templates = Vec::new();
    let mut color = true;
    let mut positionals = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "tui" {
            index += 1;
            continue;
        }
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{}", usage());
                std::process::exit(0);
            }
            "--examples" | "-e" => {
                let Some(value) = args.get(index + 1) else {
                    return Err("`--examples` expects a file".to_string());
                };
                examples = Some(PathBuf::from(value));
                index += 2;
                continue;
            }
            "--template" | "-t" => {
                let Some(value) = args.get(index + 1) else {
                    return Err(
                        "`--template` expects a template JSON or extension directory".to_string(),
                    );
                };
                templates.push(value.clone());
                index += 2;
                continue;
            }
            "--no-color" => {
                color = false;
                index += 1;
                continue;
            }
            _ if arg.starts_with("--") => {
                return Err(format!("unknown option `{arg}`"));
            }
            _ => {
                positionals.push(arg.clone());
                index += 1;
            }
        }
    }
    for path in positionals {
        let p = Path::new(&path);
        let looks_like_template = p.is_dir()
            || p.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| matches!(ext, "json" | "wasm"));
        if looks_like_template {
            templates.push(path);
        } else if examples.is_none() {
            examples = Some(PathBuf::from(path));
        } else {
            templates.push(path);
        }
    }
    if templates.is_empty() {
        return Err("no templates given (use --template PATH; see --help)".to_string());
    }
    Ok(Options {
        examples,
        templates,
        color,
    })
}

struct TemplateInfo {
    label: String,
    commands: usize,
    patterns: usize,
}

struct Loaded {
    rules: Vec<CompiledRule>,
    templates: Vec<TemplateInfo>,
}

fn load_templates(specs: &[String]) -> Result<Loaded, String> {
    let mut rules = Vec::new();
    let mut templates = Vec::new();
    for spec in specs {
        let path = Path::new(spec);
        if path.is_dir() {
            let compiled = compiled_extension_dir(path)?;
            let items = compiled.rules().to_vec();
            let label = items
                .first()
                .map(|rule| rule.extension_id.clone())
                .unwrap_or_else(|| spec.clone());
            templates.push(TemplateInfo {
                label,
                commands: {
                    let mut names = std::collections::BTreeSet::new();
                    for rule in &items {
                        names.insert(rule.command.clone());
                    }
                    names.len()
                },
                patterns: items.iter().map(|rule| rule.patterns.len()).sum(),
            });
            rules.extend(items);
        } else {
            let source = fs::read_to_string(path)
                .map_err(|error| format!("read `{}`: {error}", path.display()))?;
            let label = path
                .file_stem()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("template")
                .to_string();
            let compiled = CompiledRules::from_source_with_label(&label, &source)?;
            let items = compiled.rules().to_vec();
            templates.push(TemplateInfo {
                label,
                commands: {
                    let mut names = std::collections::BTreeSet::new();
                    for rule in &items {
                        names.insert(rule.command.clone());
                    }
                    names.len()
                },
                patterns: items.iter().map(|rule| rule.patterns.len()).sum(),
            });
            rules.extend(items);
        }
    }
    Ok(Loaded { rules, templates })
}

fn load_examples(path: Option<&Path>) -> Result<Vec<String>, String> {
    let Some(path) = path else {
        return Ok(DEFAULT_EXAMPLES
            .iter()
            .map(|line| (*line).to_string())
            .collect());
    };
    let text = fs::read_to_string(path)
        .map_err(|error| format!("read examples `{}`: {error}", path.display()))?;
    let lines: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect();
    if lines.is_empty() {
        return Err(format!(
            "examples file `{}` contains no sentences",
            path.display()
        ));
    }
    Ok(lines)
}

struct TuiState {
    options: Options,
    rules: Vec<CompiledRule>,
    templates: Vec<TemplateInfo>,
    examples: Vec<String>,
    reports: Vec<DebugReport>,
    selected_example: usize,
    candidate_index: usize,
    trace_scroll: usize,
    chart_hscroll: usize,
    show_templates: bool,
    show_legend: bool,
    status: String,
}

impl TuiState {
    fn load(options: Options) -> Result<Self, String> {
        let loaded = load_templates(&options.templates)?;
        let examples = load_examples(options.examples.as_deref())?;
        let reports: Vec<DebugReport> = examples
            .iter()
            .map(|example| trace_input(&loaded.rules, example))
            .collect();
        let selected_example = 0;
        let candidate_index = reports.first().map(default_candidate_index).unwrap_or(0);
        let status = format!(
            "loaded {} template(s), {} example(s)",
            loaded.templates.len(),
            examples.len()
        );
        Ok(Self {
            options,
            rules: loaded.rules,
            templates: loaded.templates,
            examples,
            reports,
            selected_example,
            candidate_index,
            trace_scroll: 0,
            chart_hscroll: 0,
            show_templates: false,
            show_legend: false,
            status,
        })
    }

    fn reload(&mut self) {
        match (
            load_templates(&self.options.templates),
            load_examples(self.options.examples.as_deref()),
        ) {
            (Ok(loaded), Ok(examples)) => {
                let reports = examples
                    .iter()
                    .map(|example| trace_input(&loaded.rules, example))
                    .collect();
                self.rules = loaded.rules;
                self.templates = loaded.templates;
                self.examples = examples;
                self.reports = reports;
                self.selected_example = self
                    .selected_example
                    .min(self.reports.len().saturating_sub(1));
                self.candidate_index = self
                    .reports
                    .get(self.selected_example)
                    .map(default_candidate_index)
                    .unwrap_or(0);
                self.trace_scroll = 0;
                self.chart_hscroll = 0;
                self.status = format!(
                    "reloaded {} template(s), {} example(s)",
                    self.templates.len(),
                    self.examples.len()
                );
            }
            (Err(error), _) | (_, Err(error)) => {
                self.status = format!("reload failed: {error}");
            }
        }
    }

    fn current_report(&self) -> Option<&DebugReport> {
        self.reports.get(self.selected_example)
    }

    fn current_candidate_count(&self) -> usize {
        self.current_report().map(candidate_refs_len).unwrap_or(0)
    }

    fn select_example(&mut self, index: usize) {
        if self.reports.is_empty() {
            return;
        }
        self.selected_example = index.min(self.reports.len() - 1);
        self.candidate_index = self
            .current_report()
            .map(default_candidate_index)
            .unwrap_or(0);
        self.trace_scroll = 0;
        self.chart_hscroll = 0;
    }

    fn next_candidate(&mut self, delta: isize) {
        let count = self.current_candidate_count();
        if count == 0 {
            return;
        }
        let next = (self.candidate_index as isize + delta).rem_euclid(count as isize) as usize;
        self.candidate_index = next;
        self.trace_scroll = 0;
        self.chart_hscroll = 0;
    }

    fn current_chart_width(&self) -> usize {
        if self.show_templates {
            return 0;
        }
        let Some(report) = self.current_report() else {
            return 0;
        };
        let refs = candidate_refs(report);
        let Some(candidate) = refs.get(self.candidate_index.min(refs.len().saturating_sub(1)))
        else {
            return 0;
        };
        render_candidate_chart(report, candidate).width
    }
}

fn candidate_refs(report: &DebugReport) -> Vec<&CandidateTrace> {
    report
        .exact_candidates
        .iter()
        .chain(report.incomplete_candidates.iter())
        .chain(report.fuzzy_candidates.iter())
        .collect()
}

fn candidate_refs_len(report: &DebugReport) -> usize {
    report.exact_candidates.len()
        + report.fuzzy_candidates.len()
        + report.incomplete_candidates.len()
}

fn default_candidate_index(report: &DebugReport) -> usize {
    let refs = candidate_refs(report);
    if refs.is_empty() {
        return 0;
    }
    refs.iter()
        .position(|candidate| candidate.selected)
        .or_else(|| {
            refs.iter()
                .position(|candidate| candidate.qualifies && candidate.kind != "partial")
        })
        .or_else(|| {
            refs.iter()
                .position(|candidate| candidate.kind == "partial")
        })
        .unwrap_or(0)
}

struct TerminalGuard {
    saved: String,
}

impl TerminalGuard {
    fn enter() -> Result<Self, String> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(
                "tui requires an interactive terminal (for scripted output use `rulesc trace`)"
                    .to_string(),
            );
        }
        let saved = Command::new("stty")
            .arg("-g")
            .stdin(Stdio::inherit())
            .output()
            .map_err(|error| format!("run stty -g: {error}"))?;
        if !saved.status.success() {
            return Err("stty -g failed (not a terminal?)".to_string());
        }
        let saved = String::from_utf8_lossy(&saved.stdout).trim().to_string();
        Command::new("stty")
            .args(["-echo", "-icanon", "min", "1", "time", "0"])
            .status()
            .map_err(|error| format!("run stty raw: {error}"))?;
        print!("\x1b[?1049h\x1b[?25l");
        let _ = io::stdout().flush();
        Ok(Self { saved })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        print!("\x1b[?25h\x1b[?1049l");
        let _ = io::stdout().flush();
        let _ = Command::new("stty").arg(&self.saved).status();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Up,
    Down,
    Left,
    Right,
    Tab,
    BackTab,
    PageUp,
    PageDown,
    Home,
    End,
    PanLeft,
    PanRight,
    Reload,
    ToggleView,
    Legend,
    Quit,
    Other,
}

fn read_byte(stdin: &mut impl Read) -> io::Result<Option<u8>> {
    let mut byte = [0u8; 1];
    match stdin.read(&mut byte) {
        Ok(0) => Ok(None),
        Ok(_) => Ok(Some(byte[0])),
        Err(error) => Err(error),
    }
}

fn read_key(stdin: &mut impl Read) -> io::Result<Option<Key>> {
    let Some(byte) = read_byte(stdin)? else {
        return Ok(None);
    };
    let key = match byte {
        3 => Key::Quit,
        b'q' => Key::Quit,
        b'r' => Key::Reload,
        b'v' => Key::ToggleView,
        9 => Key::Tab,
        b'j' => Key::Down,
        b'k' => Key::Up,
        b'u' => Key::PageUp,
        b'd' => Key::PageDown,
        b'g' => Key::Home,
        b'G' => Key::End,
        b'[' => Key::PanLeft,
        b']' => Key::PanRight,
        b'h' | b'?' => Key::Legend,
        27 => {
            let Some(second) = read_byte(stdin)? else {
                return Ok(Some(Key::Other));
            };
            if second == b'[' {
                match read_byte(stdin)? {
                    Some(b'A') => Key::Up,
                    Some(b'B') => Key::Down,
                    Some(b'C') => Key::Right,
                    Some(b'D') => Key::Left,
                    Some(b'Z') => Key::BackTab,
                    Some(b'5') => {
                        let _ = read_byte(stdin)?;
                        Key::PageUp
                    }
                    Some(b'6') => {
                        let _ = read_byte(stdin)?;
                        Key::PageDown
                    }
                    Some(b'H') => Key::Home,
                    Some(b'F') => Key::End,
                    _ => Key::Other,
                }
            } else {
                Key::Other
            }
        }
        _ => Key::Other,
    };
    Ok(Some(key))
}

fn terminal_size() -> (usize, usize) {
    if let Ok(output) = Command::new("stty")
        .arg("size")
        .stdin(Stdio::inherit())
        .output()
    {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            let mut parts = text.split_whitespace();
            if let (Some(rows), Some(cols)) = (parts.next(), parts.next()) {
                if let (Ok(rows), Ok(cols)) = (rows.parse::<usize>(), cols.parse::<usize>()) {
                    if rows >= 10 && cols >= 40 {
                        return (rows, cols);
                    }
                }
            }
        }
    }
    let rows = std::env::var("LINES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(36);
    let cols = std::env::var("COLUMNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(110);
    (rows, cols)
}

fn layout_widths(cols: usize) -> (usize, usize) {
    let left_width = (cols / 3).clamp(26, 46).min(cols.saturating_sub(20));
    let right_width = cols.saturating_sub(left_width + 3);
    (left_width, right_width)
}

fn paint(text: &str, code: &str, color: bool) -> String {
    if color && !code.is_empty() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

fn truncate_chars(text: &str, width: usize) -> String {
    truncate_display(text, width)
}

fn pad_or_truncate(text: &str, width: usize) -> String {
    let truncated = truncate_display(text, width);
    let len = display_width(&truncated);
    let mut out = truncated;
    if len < width {
        out.push_str(&" ".repeat(width - len));
    }
    out
}

fn wrap_text(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_width = 0usize;
    for ch in text.chars() {
        if ch == '\n' {
            lines.push(std::mem::take(&mut current));
            current_width = 0;
            continue;
        }
        let ch_width = ch.width().unwrap_or(0);
        if current_width > 0 && current_width + ch_width > width {
            lines.push(std::mem::take(&mut current));
            current_width = 0;
        }
        current.push(ch);
        current_width += ch_width;
    }
    lines.push(current);
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn push_wrapped(lines: &mut Vec<String>, text: &str, width: usize, indent: &str) {
    let body_width = width.saturating_sub(display_width(indent)).max(8);
    for (index, chunk) in wrap_text(text, body_width).into_iter().enumerate() {
        if index == 0 {
            lines.push(format!("{indent}{chunk}"));
        } else {
            lines.push(format!("{indent}  {chunk}"));
        }
    }
}

fn example_status(report: &DebugReport) -> (char, String) {
    if let Some(selected) = &report.selected {
        let conf = (selected.confidence * 100.0).round() as u32;
        let glyph = if selected.kind == "exact" {
            '✓'
        } else {
            '≈'
        };
        return (glyph, format!("{} {}%", selected.command, conf));
    }
    match &report.outcome {
        MatchStatus::Ambiguous { .. } => ('?', "ambiguous".to_string()),
        MatchStatus::BelowThreshold { best_confidence }
            if *best_confidence >= SUGGESTION_THRESHOLD =>
        {
            ('?', "did you mean?".to_string())
        }
        _ => {
            if let Some(incomplete) = report.incomplete_candidates.first() {
                ('~', format!("incomplete: {}", incomplete.command))
            } else {
                ('✗', "no match".to_string())
            }
        }
    }
}

fn outcome_text(report: &DebugReport) -> String {
    match &report.outcome {
        MatchStatus::Exact => "EXACT match (confidence 1.000)".to_string(),
        MatchStatus::Approximate { confidence } => format!(
            "APPROXIMATE match (confidence {:.3}, threshold {:.2})",
            confidence, 0.76
        ),
        MatchStatus::Ambiguous {
            best_confidence,
            runner_up_confidence,
            margin,
        } => {
            let detail = report
                .ambiguity
                .as_ref()
                .map(|ambiguity| {
                    format!(
                        ": {}:{} ({:.3}) vs {}:{} ({:.3})",
                        ambiguity.best_command,
                        ambiguity.best_action,
                        ambiguity.best_confidence,
                        ambiguity.runner_up_command,
                        ambiguity.runner_up_action,
                        ambiguity.runner_up_confidence
                    )
                })
                .unwrap_or_default();
            format!(
                "AMBIGUOUS (best {:.3}, runner-up {:.3}, margin {:.3} < 0.04){detail}{}",
                best_confidence, runner_up_confidence, margin, ""
            )
        }
        MatchStatus::BelowThreshold { best_confidence } => format!(
            "BELOW THRESHOLD (best {:.3} < 0.76; may be offered as suggestion)",
            best_confidence
        ),
        MatchStatus::NoMatch => "NO MATCH".to_string(),
    }
}

fn render_frame(state: &TuiState, rows: usize, cols: usize) -> String {
    let (left_width, right_width) = layout_widths(cols);
    let body_rows = rows.saturating_sub(3);
    let mut active_chart_width = 0usize;

    let mut left_plain: Vec<String> = Vec::new();
    let report = state.current_report();
    // Scroll the example list so the selected row is visible.
    let left_scroll = if state.selected_example >= body_rows.saturating_sub(2) {
        state.selected_example + 1 - body_rows.saturating_sub(2)
    } else {
        0
    };
    left_plain.push(format!(
        "EXAMPLES ({})  templates: {}",
        state.examples.len(),
        state
            .templates
            .iter()
            .map(|template| format!(
                "{}:{}c/{}p",
                template.label, template.commands, template.patterns
            ))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    for (index, example) in state.examples.iter().enumerate().skip(left_scroll) {
        if index >= left_scroll + body_rows {
            break;
        }
        let report = state.reports.get(index);
        let (glyph, tag) = report
            .map(example_status)
            .unwrap_or(('?', "not traced".to_string()));
        let marker = if index == state.selected_example {
            '>'
        } else {
            ' '
        };
        let line = format!("{marker} {glyph} {}. [{}] {}", index + 1, tag, example);
        left_plain.push(line);
    }
    while left_plain.len() < body_rows {
        left_plain.push(String::new());
    }
    left_plain.truncate(body_rows);

    let mut right_all: Vec<String> = Vec::new();
    if state.show_legend {
        for line in legend_lines(right_width) {
            right_all.push(line);
        }
    } else if state.show_templates {
        right_all.push("TEMPLATES AND PATTERNS (v toggles trace)".to_string());
        right_all.push(String::new());
        for template in &state.templates {
            right_all.push(format!(
                "{} — {} commands, {} patterns",
                template.label, template.commands, template.patterns
            ));
        }
        right_all.push(String::new());
        let mut current_ext = String::new();
        for rule in &state.rules {
            if rule.extension_id != current_ext {
                current_ext = rule.extension_id.clone();
                right_all.push(format!("== {} ==", current_ext));
            }
            right_all.push(format!(
                "command {} -> action {} (score {} for first pattern)",
                rule.command,
                rule.action,
                rule.patterns
                    .first()
                    .map(|pattern| pattern.score)
                    .unwrap_or(0)
            ));
            for pattern in &rule.patterns {
                push_wrapped(
                    &mut right_all,
                    &format!("  [{}] {}", pattern.score, pattern.source),
                    right_width,
                    "",
                );
            }
        }
    } else if let Some(report) = report {
        push_wrapped(
            &mut right_all,
            &format!("OUTCOME: {}", outcome_text(report)),
            right_width,
            "",
        );
        if !report.notes.is_empty() {
            push_wrapped(
                &mut right_all,
                &format!("NOTES: {}", report.notes.join(" | ")),
                right_width,
                "",
            );
        }
        let refs = candidate_refs(report);
        right_all.push(String::new());
        push_wrapped(
            &mut right_all,
            &format!("CANDIDATES ({} total — Tab/←/→ inspects):", refs.len()),
            right_width,
            "",
        );
        let inspected = state.candidate_index.min(refs.len().saturating_sub(1));
        let mut shown: Vec<usize> = refs
            .iter()
            .enumerate()
            .filter(|(_, candidate)| {
                candidate.selected
                    || candidate.qualifies
                    || candidate.kind == "partial"
                    || candidate.confidence >= 0.35
            })
            .map(|(index, _)| index)
            .take(12)
            .collect();
        if !refs.is_empty() && !shown.contains(&inspected) {
            shown.push(inspected);
            shown.sort_unstable();
        }
        for index in &shown {
            let candidate = refs[*index];
            let marker = if *index == inspected { '>' } else { ' ' };
            let selected = if candidate.selected {
                " *selected*"
            } else {
                ""
            };
            let line = format!(
                "{marker} {}. [{} {} {:.1}%] {} -> {} {}{}",
                index + 1,
                candidate.kind,
                candidate.status,
                candidate.confidence * 100.0,
                candidate.extension_id,
                candidate.command,
                candidate.primary_action,
                selected
            );
            push_wrapped(&mut right_all, &line, right_width, "");
        }
        if refs.len() > shown.len() {
            right_all.push(format!(
                "  … {} more candidate(s)",
                refs.len() - shown.len()
            ));
        }
        right_all.push(String::new());
        if let Some(candidate) = refs.get(inspected) {
            let header = format!(
                "AST TRACE — [{}] {} / {} / {} / pattern `{}`",
                candidate.kind,
                candidate.extension_id,
                candidate.command,
                candidate.action,
                candidate.pattern
            );
            push_wrapped(&mut right_all, &header, right_width, "");
            let chart = render_candidate_chart(report, candidate);
            active_chart_width = chart.width;
            for line in chart.lines {
                right_all.push(format!(
                    "{CHART_MARKER}{}{CHART_SEPARATOR}{}",
                    line.tag, line.text
                ));
            }
            for note in chart.notes {
                push_wrapped(&mut right_all, &format!("note: {note}"), right_width, "");
            }
            right_all.push(String::new());
            push_wrapped(
                &mut right_all,
                &format!(
                    "formula: matched={:.3} / (required={:.3} + extra={:.3}) = confidence {:.4} (threshold 0.76); score={}",
                    candidate.formula.matched_literal_weight,
                    candidate.formula.required_literal_weight,
                    candidate.formula.extra_token_penalty,
                    candidate.formula.confidence,
                    candidate.pattern_score
                ),
                right_width,
                "",
            );
            push_wrapped(
                &mut right_all,
                &format!(
                    "result: branch={} action={} primary_action={} condition={:?} condition_error={:?}",
                    candidate.branch,
                    candidate.action,
                    candidate.primary_action,
                    candidate.condition,
                    candidate.condition_error
                ),
                right_width,
                "",
            );
            push_wrapped(
                &mut right_all,
                &format!("captures: {}", compact_captures(&candidate.captures)),
                right_width,
                "",
            );
            if let Some(progress) = &candidate.progress {
                push_wrapped(
                    &mut right_all,
                    &format!(
                        "INCOMPLETE: consumed {}/{} tokens; remaining={:?}; failed={:?}",
                        progress.consumed_tokens,
                        progress.total_tokens,
                        progress.remaining_tokens,
                        progress.failed_node
                    ),
                    right_width,
                    "",
                );
            }
            if candidate.parse_variants > 1 {
                push_wrapped(
                    &mut right_all,
                    &format!(
                        "parse variants: {} (AST ambiguity is marked on nodes below)",
                        candidate.parse_variants
                    ),
                    right_width,
                    "",
                );
            }
        } else {
            push_wrapped(
                &mut right_all,
                "No candidate parse trace (input did not align with any pattern).",
                right_width,
                "",
            );
        }
    } else {
        right_all.push("No examples loaded.".to_string());
    }

    if state.trace_scroll >= right_all.len() {
        // Leave scroll high; clamping happens when rendering lines below.
    }
    let max_scroll = right_all.len().saturating_sub(body_rows);
    let scroll = state.trace_scroll.min(max_scroll);

    let title = format!(
        " rulesc debugger · {} · {} ",
        state.options.templates.join(", "),
        if state.options.examples.is_some() {
            "examples from file (edit + r to reload)"
        } else {
            "built-in examples (edit files + r to reload)"
        }
    );
    let title = pad_or_truncate(&title, cols);
    let mut output = String::new();
    output.push_str("\x1b[H\x1b[2J");
    output.push_str(&paint(&title, "1;36", state.options.color));
    output.push('\n');
    for (row, left_line) in left_plain.iter().enumerate().take(body_rows) {
        let left = left_line.as_str();
        let left_text = pad_or_truncate(left, left_width);
        let left_colored = if row == 0 {
            paint(&left_text, "1", state.options.color)
        } else if let Some(line) = left.strip_prefix('>') {
            let _ = line;
            paint(&left_text, "1;33", state.options.color)
        } else {
            left_text
        };
        let right_index = scroll + row;
        let right = right_all.get(right_index).map(String::as_str).unwrap_or("");
        let right_colored = if let Some(chart_line) = right.strip_prefix(CHART_MARKER) {
            let (tag, body) = chart_line
                .split_once(CHART_SEPARATOR)
                .unwrap_or((chart_line, ""));
            let visible_width = right_width.saturating_sub(CHART_TAG_WIDTH + 1);
            let tag_text = paint(
                &pad_or_truncate(tag, CHART_TAG_WIDTH),
                "1;36",
                state.options.color,
            );
            let body_text = pad_or_truncate(
                &slice_display(body, state.chart_hscroll, visible_width),
                visible_width,
            );
            format!("{tag_text} {body_text}")
        } else {
            let right_text = pad_or_truncate(right, right_width);
            if right.starts_with('>') {
                paint(&right_text, "1;33", state.options.color)
            } else if right.starts_with("AST TRACE")
                || right.starts_with("CANDIDATES")
                || right.starts_with("OUTCOME")
                || right.starts_with("INPUT")
                || right.starts_with("TOKENS")
                || right.starts_with("LEGEND")
                || right.starts_with("INCOMPLETE")
            {
                paint(&right_text, "1", state.options.color)
            } else {
                right_text
            }
        };
        output.push_str(&left_colored);
        output.push_str(&paint(" │ ", "2", state.options.color));
        output.push_str(&right_colored);
        output.push('\n');
    }
    let mut scroll_note = if right_all.len() > body_rows {
        format!("  [trace {}/{}]", scroll + 1, max_scroll + body_rows)
    } else {
        String::new()
    };
    let chart_visible = right_width.saturating_sub(CHART_TAG_WIDTH + 1);
    if !state.show_templates && !state.show_legend && active_chart_width > chart_visible {
        let max_pan = active_chart_width.saturating_sub(chart_visible);
        scroll_note.push_str(&format!(
            " [chart pan {}/{}]",
            state.chart_hscroll.min(max_pan),
            max_pan
        ));
    }
    let footer = format!(
        " ↑/↓ sentence · Tab/←/→ candidate · PgUp/PgDn · [ ] pan · v templates · h/? legend · r reload · q quit{} · {} ",
        scroll_note, state.status
    );
    output.push_str(&paint(
        &pad_or_truncate(&footer, cols),
        "7",
        state.options.color,
    ));
    output
}

fn legend_lines(width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut push = |text: &str| push_wrapped(&mut lines, text, width, "");
    push("LEGEND — press h or ? to fold this legend");
    push("");
    push("CHART LAYERS (top to bottom):");
    push("  input     raw tokens exactly as received from speech/text input");
    push("  tokens    normalized lowercase tokens after punctuation splitting");
    push("  ast 0     bottom AST layer: literals \"word\" and typed slots {name:kind}");
    push("  ast 1..N  higher AST layers: lexicon groups @name, [opt] optionals, alt alternatives");
    push("  template  selected command → action, overall confidence, specificity score");
    push("");
    push("CELL SYMBOLS:");
    push("  100% / ≈75%  per-node confidence (approximate lists use ≈ similarity)");
    push("  ⚠2           local ambiguity at this AST node (2 parse variants)");
    push("  ⚠↓           ambiguity exists in a child layer below this node");
    push("  ✗ / …        missing/mismatch node / partial node (see notes/progress)");
    push("  note lines   skipped optionals, missing nodes, extra input tokens with penalties");
    push("");
    push("ALIGNMENT: entities are centered over the input words they cover; terminal display widths are Unicode-aware (wide chars count 2 cells).");
    push("");
    push("CONTROLS:");
    push("  ↑/↓ or j/k     select example sentence");
    push("  Tab or ←/→     cycle candidates (exact / incomplete / fuzzy)");
    push("  PgUp/PgDn/u/d  scroll vertically; g/G top/bottom");
    push("  [ / ]          pan the chart horizontally when wider than pane");
    push("  v              toggle template/pattern overview");
    push("  h or ?         unfold/fold this legend");
    push("  r              reload template and example files from disk");
    push("  q or Ctrl-C    quit TUI");
    push("");
    push("OPPOSITES: checker can hint missing converse groups such as @prep_to ↔ @prep_from, @prep_over ↔ @prep_under, @verb_good ↔ @verb_bad, @verb_create ↔ @verb_remove.");
    lines
}

fn compact_captures(captures: &BTreeMap<String, Value>) -> String {
    if captures.is_empty() {
        return "{}".to_string();
    }
    captures
        .iter()
        .map(|(key, value)| format!("{key}={}", compact_value(value)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn compact_value(value: &Value) -> String {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "?".to_string());
    truncate_chars(&text, 120)
}

pub fn run(args: &[String]) -> Result<(), String> {
    let options = parse_args(args)?;
    let color = options.color;
    let state = TuiState::load(options)?;
    let guard = TerminalGuard::enter()?;
    let result = run_loop(state, &guard);
    // Restore colors/terminal through guard drop even on error.
    let _ = color;
    result
}

fn run_loop(mut state: TuiState, guard: &TerminalGuard) -> Result<(), String> {
    let stdin = io::stdin();
    let mut stdin = stdin.lock();
    loop {
        let (rows, cols) = terminal_size();
        let frame = render_frame(&state, rows, cols);
        let mut stdout = io::stdout();
        stdout
            .write_all(frame.as_bytes())
            .map_err(|error| format!("write terminal: {error}"))?;
        stdout
            .flush()
            .map_err(|error| format!("flush terminal: {error}"))?;
        let Some(key) = read_key(&mut stdin).map_err(|error| format!("read key: {error}"))? else {
            break;
        };
        match key {
            Key::Quit => break,
            Key::Up => {
                if state.selected_example > 0 {
                    state.select_example(state.selected_example - 1);
                }
            }
            Key::Down => {
                if state.selected_example + 1 < state.examples.len() {
                    state.select_example(state.selected_example + 1);
                }
            }
            Key::Tab | Key::Right => state.next_candidate(1),
            Key::BackTab | Key::Left => state.next_candidate(-1),
            Key::PageUp => state.trace_scroll = state.trace_scroll.saturating_sub(10),
            Key::PageDown => state.trace_scroll = state.trace_scroll.saturating_add(10),
            Key::Home => state.trace_scroll = 0,
            Key::End => state.trace_scroll = usize::MAX / 2,
            Key::PanLeft => state.chart_hscroll = state.chart_hscroll.saturating_sub(8),
            Key::PanRight => {
                let (_, cols) = terminal_size();
                let (_, right_width) = layout_widths(cols);
                let visible = right_width.saturating_sub(CHART_TAG_WIDTH + 1);
                let max_pan = state.current_chart_width().saturating_sub(visible);
                state.chart_hscroll = (state.chart_hscroll + 8).min(max_pan);
            }
            Key::Reload => state.reload(),
            Key::ToggleView => {
                state.show_templates = !state.show_templates;
                state.show_legend = false;
                state.trace_scroll = 0;
                state.chart_hscroll = 0;
            }
            Key::Legend => {
                state.show_legend = !state.show_legend;
                state.trace_scroll = 0;
            }
            Key::Other => {}
        }
        let _ = guard;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn write_fixture(dir: &Path, template: &str, examples: &str) -> (PathBuf, PathBuf) {
        let template_path = dir.join("demo.json");
        let examples_path = dir.join("examples.txt");
        fs::write(&template_path, template).unwrap();
        fs::write(&examples_path, examples).unwrap();
        (template_path, examples_path)
    }

    #[test]
    fn render_frame_shows_group_trace_confidence_and_incomplete_node() {
        let dir = tempdir().unwrap();
        let (template_path, examples_path) = write_fixture(
            dir.path(),
            r#"{
                "language_version": 1,
                "lexicons": {"greeting": ["hello", "hi"]},
                "commands": [{
                    "name": "hello",
                    "action": "hello_greet",
                    "patterns": ["@greeting {name:rest}"]
                }]
            }"#,
            "hello Alice\nhello\n",
        );
        let args = vec![
            "tui".to_string(),
            "--no-color".to_string(),
            "--examples".to_string(),
            examples_path.display().to_string(),
            "--template".to_string(),
            template_path.display().to_string(),
        ];
        let options = parse_args(&args).unwrap();
        let mut state = TuiState::load(options).unwrap();
        let frame = render_frame(&state, 36, 120);
        assert!(frame.contains("hello Alice"), "{frame}");
        assert!(frame.contains("AST TRACE"), "{frame}");
        assert!(frame.contains("ast 0"), "{frame}");
        assert!(frame.contains("@greeting 100%"), "{frame}");
        assert!(frame.contains("\"hello\" 100%"), "{frame}");
        assert!(frame.contains("{name:rest} 100%"), "{frame}");
        assert!(frame.contains("hello → hello_greet"), "{frame}");
        assert!(frame.contains("formula: matched="), "{frame}");
        assert!(frame.contains("hello_greet"), "{frame}");

        state.select_example(1);
        let frame = render_frame(&state, 36, 120);
        assert!(frame.contains("INCOMPLETE:"), "{frame}");
        assert!(
            frame.contains("hello → hello_greet · incomplete"),
            "{frame}"
        );
        assert!(frame.contains("{name:rest}"), "{frame}");
        assert!(frame.contains("missing at token 1"), "{frame}");
    }

    #[test]
    fn legend_panel_unfolds_with_h_or_question_mark() {
        let dir = tempdir().unwrap();
        let (template_path, examples_path) = write_fixture(
            dir.path(),
            r#"{"language_version":1,"commands":[]}"#,
            "hello\n",
        );
        let args = vec![
            "tui".to_string(),
            "--no-color".to_string(),
            "--examples".to_string(),
            examples_path.display().to_string(),
            "--template".to_string(),
            template_path.display().to_string(),
        ];
        let options = parse_args(&args).unwrap();
        let mut state = TuiState::load(options).unwrap();
        state.show_legend = true;
        let frame = render_frame(&state, 36, 120);
        assert!(frame.contains("LEGEND"), "{frame}");
        assert!(frame.contains("CHART LAYERS"), "{frame}");
        assert!(frame.contains("input"), "{frame}");
        assert!(frame.contains("⚠2"), "{frame}");
        assert!(frame.contains("[ / ]"), "{frame}");
        assert!(frame.contains("h or ?"), "{frame}");
        state.show_legend = false;
        let frame = render_frame(&state, 36, 120);
        assert!(!frame.contains("CHART LAYERS"), "{frame}");
    }

    #[test]
    fn parse_args_accepts_positional_examples_and_templates() {
        let dir = tempdir().unwrap();
        let (template_path, examples_path) = write_fixture(
            dir.path(),
            r#"{"language_version":1,"commands":[]}"#,
            "hello\n",
        );
        let args = vec![
            "tui".to_string(),
            examples_path.display().to_string(),
            template_path.display().to_string(),
        ];
        let options = parse_args(&args).unwrap();
        assert_eq!(options.examples, Some(examples_path));
        assert_eq!(options.templates, vec![template_path.display().to_string()]);
    }
}
