//! Shared English command-rule parser and extension action runtime.
//!
//! The host compiles declarative templates embedded in WASM extension packages
//! (bundled and community alike), matches user text in one pass, validates the
//! bound arguments, and invokes the owning extension's WASM action through the
//! permission-gated host capability bridge. No LLM or MCP tool-calling prompt
//! is involved.

pub mod canonicalizer;
mod datetime;
pub mod generator;
pub mod grammar;
mod host_services;
mod lexicon;
mod predicate;
mod rules;
pub mod trace;
mod wasm;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use assistant_capabilities::{
    NotesGetArgs, NotesListArgs, NotesSearchArgs, NotesStore, TimerIdArgs, TimerStore,
};
use assistant_contract::{ErrorCode, Permission, ToolError, ToolResult};
use assistant_extension_sdk::{
    format_clock_time_seconds, timer_duration_seconds, timer_label, timer_labels,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::canonicalizer::{
    select_examples, CanonicalExample, CanonicalizeRequest, Canonicalizer, CANONICALIZER_TOP_K,
    MAX_CONTEXT_LINE_CHARS,
};
pub use crate::generator::{
    analyze_grammar, generate_constrained_sentences, generate_permissive_sentences,
    generate_sentences, GeneratedSentence, GrammarDiagnostic, GrammarIssueKind, GrammarMode,
    GrammarReport,
};
pub use crate::grammar::{
    check_article_agreement, check_article_agreement_with_features, check_determiner_phrase,
    check_determiner_phrase_with_features, check_frame_preposition, check_frame_verb,
    check_subject_auxiliary, indefinite_article_for, indefinite_article_for_word,
    merged_feature_table, noun_features_for_word, standard_word_features, word_features, Animacy,
    FeatureTable, NounFeatures, Number, WordFeatures,
};
use crate::host_services::HostServices;
pub use crate::lexicon::{groups_are_opposites, opposite_group, standard_lexicons, OPPOSITE_PAIRS};
pub use crate::predicate::{
    evaluate_condition, evaluate_value, parse_condition, BuiltinProvider, HostPredicateProvider,
    PredicateExpr, PredicateProvider, ValueExpr,
};
use crate::rules::{
    compile_pack, find_exact_text, find_exact_text_with_provider, find_match,
    find_match_with_provider, normalize_phrase, parse_duration_text, render_arguments,
    render_reply, Part, RulePack, SlotKind,
};
pub use crate::rules::{
    search_matches, search_matches_with_provider, AmbiguityInfo, CompiledPattern, CompiledRule,
    ElseBranchRule, MatchSearch, MatchStatus, RuleMatch, MIN_RULE_LANGUAGE_VERSION,
    RULE_LANGUAGE_VERSION,
};
use crate::wasm::WasmExtension;

/// Bundled extensions are ordinary WASM packages shipped with the app. Their
/// packages are materialized as files under the user extensions directory so
/// they load through exactly the same path as downloaded extensions.
struct BuiltinPackage {
    id: &'static str,
    manifest: &'static str,
    wasm: &'static [u8],
}

const BUILTIN_PACKAGES: &[BuiltinPackage] = &[
    BuiltinPackage {
        id: "notes",
        manifest: include_str!("../../../extensions/notes/package/extension.toml"),
        wasm: include_bytes!("../../../extensions/notes/package/extension.wasm"),
    },
    BuiltinPackage {
        id: "time",
        manifest: include_str!("../../../extensions/time/package/extension.toml"),
        wasm: include_bytes!("../../../extensions/time/package/extension.wasm"),
    },
    BuiltinPackage {
        id: "timers",
        manifest: include_str!("../../../extensions/timers/package/extension.toml"),
        wasm: include_bytes!("../../../extensions/timers/package/extension.wasm"),
    },
    BuiltinPackage {
        id: "alarms",
        manifest: include_str!("../../../extensions/alarms/package/extension.toml"),
        wasm: include_bytes!("../../../extensions/alarms/package/extension.wasm"),
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_runtime")]
    pub runtime: String,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

fn default_runtime() -> String {
    "rules".to_string()
}

#[derive(Debug, Clone, Serialize)]
pub struct CommandSummary {
    pub name: String,
    pub action: String,
    pub patterns: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExtensionSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub runtime: String,
    pub actions: Vec<String>,
    pub permissions: Vec<String>,
    pub commands: Vec<CommandSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TemplateHint {
    pub command: String,
    pub pattern: String,
    pub group: String,
    pub opposite: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RulesFileCheck {
    pub language_version: u32,
    pub locale: String,
    pub lexicons: usize,
    pub macros: usize,
    pub definitions: usize,
    pub commands: usize,
    pub patterns: usize,
    pub guards: usize,
    pub hints: Vec<TemplateHint>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExtensionCheck {
    pub id: String,
    pub name: String,
    pub version: String,
    pub runtime: String,
    pub entries: usize,
    pub actions: Vec<String>,
    pub commands: usize,
    pub patterns: usize,
    pub lexicons: usize,
    pub macros: usize,
    pub definitions: usize,
    pub guards: usize,
    pub has_wasm: bool,
    pub hints: Vec<TemplateHint>,
}

fn parse_rule_pack(source: &str) -> Result<RulePack, String> {
    serde_json::from_str(source).map_err(|error| format!("parse template JSON: {error}"))
}

/// Validate a standalone template JSON draft (as exported by the Rust
/// extension SDK) against the host rule compiler (syntax, language version,
/// macros/lexicons, slots, argument bindings).
pub fn check_rules_source(source: &str) -> Result<RulesFileCheck, String> {
    let pack = parse_rule_pack(source)?;
    let compiled = compile_pack("draft", &pack)?;
    Ok(RulesFileCheck {
        language_version: pack.language_version,
        locale: pack.locale,
        lexicons: pack.lexicons.len(),
        macros: pack.macros.len(),
        definitions: pack.definitions.len(),
        commands: pack.commands.len(),
        patterns: compiled.iter().map(|rule| rule.patterns.len()).sum(),
        guards: compiled
            .iter()
            .filter(|rule| rule.condition.is_some())
            .count(),
        hints: template_hints_from_rules(&compiled),
    })
}

/// Validate an extracted extension directory against the same compiler and
/// isolation policy used for install/load.
pub fn check_extension_dir(dir: &Path) -> Result<ExtensionCheck, String> {
    let package = read_extension_dir(dir, None)?;
    validate_extension_policy(
        &package.manifest,
        &package.compiled,
        package.wasm.is_some(),
        &BTreeMap::new(),
    )?;
    Ok(ExtensionCheck {
        id: package.manifest.id,
        name: package.manifest.name,
        version: package.manifest.version,
        runtime: package.manifest.runtime,
        entries: package.manifest.entry.iter().count(),
        actions: package.manifest.actions,
        commands: package.compiled.len(),
        patterns: package
            .compiled
            .iter()
            .map(|rule| rule.patterns.len())
            .sum(),
        lexicons: package.lexicons,
        macros: package.macros,
        definitions: package.definitions,
        guards: package
            .compiled
            .iter()
            .filter(|rule| rule.condition.is_some())
            .count(),
        has_wasm: package.wasm.is_some(),
        hints: template_hints_from_rules(&package.compiled),
    })
}

/// Compiled rules loaded from one template JSON source, for CLI/tooling.
pub struct CompiledRules {
    rules: Vec<rules::CompiledRule>,
    features: FeatureTable,
}

impl CompiledRules {
    pub fn from_source(source: &str) -> Result<Self, String> {
        Self::from_source_with_label("rules", source)
    }

    pub fn from_source_with_label(label: &str, source: &str) -> Result<Self, String> {
        let pack = parse_rule_pack(source)?;
        let features = grammar::merged_feature_table(&pack.features);
        let compiled = compile_pack(label, &pack)?;
        Ok(Self {
            rules: compiled,
            features,
        })
    }

    pub fn rules(&self) -> &[rules::CompiledRule] {
        &self.rules
    }

    pub fn features(&self) -> &FeatureTable {
        &self.features
    }

    pub fn find_match(&self, input: &str) -> Option<RuleMatch> {
        find_match(&self.rules, input)
    }

    pub fn find_match_with_provider(
        &self,
        input: &str,
        provider: &dyn PredicateProvider,
    ) -> Option<RuleMatch> {
        find_match_with_provider(&self.rules, input, provider)
    }

    pub fn find_exact(&self, input: &str) -> Option<RuleMatch> {
        find_exact_text(&self.rules, input)
    }

    pub fn find_exact_with_provider(
        &self,
        input: &str,
        provider: &dyn PredicateProvider,
    ) -> Option<RuleMatch> {
        find_exact_text_with_provider(&self.rules, input, provider)
    }
}

/// Compiled rules loaded from an extension package directory (template read
/// from its WASM module), for CLI/tooling.
pub fn compiled_extension_dir(dir: &Path) -> Result<CompiledRules, String> {
    let package = read_extension_dir(dir, None)?;
    validate_extension_policy(
        &package.manifest,
        &package.compiled,
        package.wasm.is_some(),
        &BTreeMap::new(),
    )?;
    Ok(CompiledRules {
        rules: package.compiled,
        features: package.features,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct RulePackAst {
    pub language_version: u32,
    pub locale: String,
    pub lexicons: BTreeMap<String, Vec<String>>,
    pub macros: BTreeMap<String, String>,
    pub definitions: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub features: FeatureTable,
    pub commands: Vec<CommandAst>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommandAst {
    pub name: String,
    pub action: String,
    pub arguments: BTreeMap<String, String>,
    pub reply: Option<String>,
    #[serde(rename = "if", skip_serializing_if = "Option::is_none")]
    pub condition: Option<PredicateExpr>,
    #[serde(rename = "else", skip_serializing_if = "Option::is_none")]
    pub else_branch: Option<ElseBranchRule>,
    pub patterns: Vec<PatternAst>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PatternAst {
    pub source: String,
    pub score: usize,
    pub ast: PatternAstNode,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PatternAstNode {
    Literal {
        text: String,
    },
    And {
        children: Vec<PatternAstNode>,
    },
    Or {
        choices: Vec<PatternAstNode>,
        #[serde(skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    Optional {
        children: Vec<PatternAstNode>,
    },
    Slot {
        name: String,
        parser: String,
    },
}

/// Read the template JSON embedded in an extension package's WASM module.
pub fn extension_template_json(dir: &Path) -> Result<String, String> {
    let package = read_extension_dir(dir, None)?;
    validate_extension_policy(
        &package.manifest,
        &package.compiled,
        package.wasm.is_some(),
        &BTreeMap::new(),
    )?;
    Ok(package.template_json)
}

/// Parse and validate a template JSON draft and return its expanded AST
/// (lexicons/macros resolved) with original source patterns preserved.
pub fn rules_ast(source: &str) -> Result<RulePackAst, String> {
    let pack = parse_rule_pack(source)?;
    let compiled = compile_pack("draft", &pack)?;
    let commands = pack
        .commands
        .iter()
        .zip(compiled.iter())
        .map(|(command, compiled_rule)| CommandAst {
            name: command.name.clone(),
            action: command.action.clone(),
            arguments: command.arguments.clone(),
            reply: command.reply.clone(),
            condition: compiled_rule.condition.clone(),
            else_branch: command.else_branch.clone(),
            patterns: compiled_rule
                .patterns
                .iter()
                .map(|pattern| PatternAst {
                    source: pattern.source.clone(),
                    score: pattern.score,
                    ast: PatternAstNode::And {
                        children: parts_ast(&pattern.parts),
                    },
                })
                .collect(),
        })
        .collect();
    let features = grammar::merged_feature_table(&pack.features);
    Ok(RulePackAst {
        language_version: pack.language_version,
        locale: pack.locale,
        lexicons: pack.lexicons,
        macros: pack.macros,
        definitions: pack.definitions,
        features,
        commands,
    })
}

fn collect_group_names(parts: &[Part], out: &mut BTreeSet<String>) {
    for part in parts {
        match part {
            Part::Literal(_) => {}
            Part::Slot { .. } => {}
            Part::Optional(inner) => collect_group_names(inner, out),
            Part::Alt { branches, group } => {
                if let Some(group) = group {
                    out.insert(group.clone());
                }
                for branch in branches {
                    collect_group_names(branch, out);
                }
            }
        }
    }
}

/// Suggest converse/opposite semantic groups that are not covered by a
/// template pack. Hints never reject a template; they are developer guidance.
pub fn template_hints_from_rules(compiled: &[rules::CompiledRule]) -> Vec<TemplateHint> {
    let mut used = BTreeSet::new();
    for rule in compiled {
        for pattern in &rule.patterns {
            collect_group_names(&pattern.parts, &mut used);
        }
    }
    let mut seen = BTreeSet::new();
    let mut hints = Vec::new();
    for rule in compiled {
        for pattern in &rule.patterns {
            let mut groups = BTreeSet::new();
            collect_group_names(&pattern.parts, &mut groups);
            for group in groups {
                let Some(opposite) = opposite_group(&group) else {
                    continue;
                };
                let covered = used.iter().any(|other| groups_are_opposites(&group, other));
                if covered {
                    continue;
                }
                let key = (rule.command.clone(), group.clone(), opposite.to_string());
                if !seen.insert(key) {
                    continue;
                }
                hints.push(TemplateHint {
                    command: rule.command.clone(),
                    pattern: pattern.source.clone(),
                    group: format!("@{group}"),
                    opposite: format!("@{opposite}"),
                    message: format!(
                        "uses @{group} but no converse group (@{opposite}) appears in this template; consider whether the opposite action/pattern also needs to be handled"
                    ),
                });
            }
        }
    }
    hints
}

/// Analyze a template JSON draft for opposite/converse group coverage hints.
pub fn template_hints_from_source(source: &str) -> Result<Vec<TemplateHint>, String> {
    let pack = parse_rule_pack(source)?;
    let compiled = compile_pack("draft", &pack)?;
    Ok(template_hints_from_rules(&compiled))
}

/// Analyze an extension package directory for opposite/converse hints.
pub fn template_hints_from_extension_dir(dir: &Path) -> Result<Vec<TemplateHint>, String> {
    let package = read_extension_dir(dir, None)?;
    validate_extension_policy(
        &package.manifest,
        &package.compiled,
        package.wasm.is_some(),
        &BTreeMap::new(),
    )?;
    Ok(template_hints_from_rules(&package.compiled))
}

fn parts_ast(parts: &[Part]) -> Vec<PatternAstNode> {
    parts
        .iter()
        .map(|part| match part {
            Part::Literal(text) => PatternAstNode::Literal { text: text.clone() },
            Part::Alt { branches, group } => PatternAstNode::Or {
                choices: branches
                    .iter()
                    .map(|branch| PatternAstNode::And {
                        children: parts_ast(branch),
                    })
                    .collect(),
                group: group.clone(),
            },
            Part::Optional(inner) => PatternAstNode::Optional {
                children: parts_ast(inner),
            },
            Part::Slot { name, kind } => PatternAstNode::Slot {
                name: name.clone(),
                parser: slot_type_name(*kind).to_string(),
            },
        })
        .collect()
}

fn slot_type_name(kind: SlotKind) -> &'static str {
    match kind {
        SlotKind::Word => "word",
        SlotKind::Rest => "rest",
        SlotKind::Duration => "duration",
        SlotKind::Number => "number",
        SlotKind::Date => "date",
        SlotKind::Clock => "clock",
        SlotKind::TimeOffset => "time_offset",
        SlotKind::Digits => "digits",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ChatItem {
    User(String),
    Assistant(String),
    ToolCall { name: String, arguments: Value },
    ToolResult { name: String, result: ToolResult },
}

#[derive(Debug, Clone)]
pub struct ActionTrace {
    pub name: String,
    pub arguments: Value,
    pub result: ToolResult,
}

#[derive(Debug, Clone)]
pub struct TurnResult {
    pub reply: String,
    pub trace: Option<ActionTrace>,
}

struct LoadedExtension {
    manifest: ExtensionManifest,
    rules: Vec<rules::CompiledRule>,
    wasm: Option<WasmExtension>,
    dir: Option<PathBuf>,
    error: Option<String>,
    template_json: String,
}

const APPROX_AUTO_EXECUTE_CONFIDENCE: f64 = 0.90;
const SUGGESTION_MIN_CONFIDENCE: f64 = 0.50;

#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingMissing {
    NoteId,
    TimerId,
    AlarmId,
    Body,
    Query,
    Duration,
    Field(String),
    Confirmation,
    IntentConfirmation,
    IntentChoice,
}

#[derive(Debug, Clone)]
struct PendingIntent {
    label: String,
    action: String,
    arguments: BTreeMap<String, Value>,
    reply: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingClarification {
    action: String,
    arguments: BTreeMap<String, Value>,
    reply: Option<String>,
    missing: PendingMissing,
    prompt: String,
    intents: Vec<PendingIntent>,
}

#[derive(Debug)]
enum PendingResolution {
    Resolved(BTreeMap<String, Value>),
    Confirmed(BTreeMap<String, Value>),
    ChosenIntent(PendingIntent),
    NewNote(String),
    DeleteMultiple(Vec<String>),
    Ask(PendingClarification, String),
    Reply(String),
    Cancelled,
    NotAnAnswer,
}

enum Clarification {
    Ask(PendingClarification, String),
    Reply(String),
}

/// Read-only host predicate provider used during runtime command matching.
/// Adds `note_exists(id)`, `timer_active(id)`/`timer_exists(id)` and
/// `alarm_active(id)`/`alarm_exists(id)` to the built-in and filesystem
/// predicates from `HostPredicateProvider`.
struct RuntimePredicateProvider<'a> {
    notes: &'a Mutex<NotesStore>,
    timers: &'a Mutex<TimerStore>,
}

impl PredicateProvider for RuntimePredicateProvider<'_> {
    fn call(&self, name: &str, arguments: &[Value]) -> Result<Value, String> {
        match name {
            "note_exists" => {
                let id = single_id_argument(name, arguments)?;
                let notes = lock(self.notes);
                Ok(Value::Bool(notes.get(NotesGetArgs { id }).is_ok()))
            }
            "timer_active" | "timer_exists" => {
                let id = single_id_argument(name, arguments)?;
                let timers = lock(self.timers);
                Ok(Value::Bool(timers.get_timer(TimerIdArgs { id }).is_ok()))
            }
            "alarm_active" | "alarm_exists" => {
                let id = single_id_argument(name, arguments)?;
                let timers = lock(self.timers);
                Ok(Value::Bool(timers.get_alarm(TimerIdArgs { id }).is_ok()))
            }
            other => HostPredicateProvider::default().call(other, arguments),
        }
    }
}

fn single_id_argument(name: &str, arguments: &[Value]) -> Result<String, String> {
    if arguments.len() != 1 {
        return Err(format!(
            "predicate `{name}` expects 1 argument(s), got {}",
            arguments.len()
        ));
    }
    match &arguments[0] {
        Value::String(text) if !text.trim().is_empty() => Ok(text.trim().to_string()),
        Value::Number(number) => Ok(number.to_string()),
        _ => Err(format!(
            "predicate `{name}` argument 1 must be a non-empty id string or number"
        )),
    }
}

pub struct ExtensionRuntime {
    timers: Arc<Mutex<TimerStore>>,
    notes: Arc<Mutex<NotesStore>>,
    extensions_dir: PathBuf,
    rules: Vec<rules::CompiledRule>,
    extensions: Vec<LoadedExtension>,
    action_owners: BTreeMap<String, String>,
    pending: Option<PendingClarification>,
    recent_note_id: Option<String>,
    last_edited_note_id: Option<String>,
    canonicalizer: Option<Box<dyn Canonicalizer>>,
    canonical_examples: Option<Vec<CanonicalExample>>,
    recent_context: VecDeque<String>,
}

const MAX_RECENT_CONTEXT_LINES: usize = 4;

impl ExtensionRuntime {
    pub fn load(
        timers: Arc<Mutex<TimerStore>>,
        notes: Arc<Mutex<NotesStore>>,
        extensions_dir: &Path,
    ) -> Self {
        let _ = fs::create_dir_all(extensions_dir);
        seed_builtin_extensions(extensions_dir);
        let mut runtime = Self {
            timers,
            notes,
            extensions_dir: extensions_dir.to_path_buf(),
            rules: Vec::new(),
            extensions: Vec::new(),
            action_owners: BTreeMap::new(),
            pending: None,
            recent_note_id: None,
            last_edited_note_id: None,
            canonicalizer: None,
            canonical_examples: None,
            recent_context: VecDeque::new(),
        };
        runtime.reload();
        runtime
    }

    /// Attach an optional semantic canonicalizer fallback. Without one the
    /// runtime behaves exactly as before (pure template matching).
    pub fn set_canonicalizer(&mut self, canonicalizer: Box<dyn Canonicalizer>) {
        self.canonicalizer = Some(canonicalizer);
    }

    pub fn clear_canonicalizer(&mut self) {
        self.canonicalizer = None;
    }

    pub fn has_canonicalizer(&self) -> bool {
        self.canonicalizer.is_some()
    }

    /// Reset conversation-scoped state when the user clears chat history.
    /// Timers, alarms, notes and installed extensions are untouched.
    pub fn clear_conversation_context(&mut self) {
        self.pending = None;
        self.recent_note_id = None;
        self.last_edited_note_id = None;
        self.recent_context.clear();
    }

    pub fn reload(&mut self) {
        self.rules.clear();
        self.extensions.clear();
        self.action_owners.clear();
        self.pending = None;
        self.canonical_examples = None;
        self.recent_context.clear();
        self.load_extensions();
    }

    fn load_extensions(&mut self) {
        let Ok(entries) = fs::read_dir(&self.extensions_dir) else {
            return;
        };
        let deleted = read_deleted_builtins(&self.extensions_dir);
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|item| item.path()))
            .filter(|path| path.is_dir())
            .collect();
        paths.sort();
        for dir in paths {
            let id = dir
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if id.starts_with('.') || deleted.contains(id) {
                continue;
            }
            if let Err(error) = self.add_extension_dir(&dir) {
                self.push_error_extension(&dir, error);
            }
        }
    }

    fn add_extension_dir(&mut self, dir: &Path) -> Result<(), String> {
        let services = HostServices::new(self.timers.clone(), self.notes.clone());
        let package = read_extension_dir(dir, Some(services))?;
        if self
            .extensions
            .iter()
            .any(|ext| ext.manifest.id == package.manifest.id)
        {
            return Err(format!("duplicate extension id `{}`", package.manifest.id));
        }
        validate_extension_policy(
            &package.manifest,
            &package.compiled,
            package.wasm.is_some(),
            &self.action_owners,
        )?;
        for action in &package.manifest.actions {
            self.action_owners
                .insert(action.clone(), package.manifest.id.clone());
        }
        self.rules.extend(package.compiled.clone());
        self.extensions.push(LoadedExtension {
            manifest: package.manifest,
            rules: package.compiled,
            wasm: package.wasm,
            dir: Some(dir.to_path_buf()),
            error: None,
            template_json: package.template_json,
        });
        Ok(())
    }

    fn push_error_extension(&mut self, dir: &Path, error: String) {
        eprintln!("extension load error in {}: {error}", dir.display());
        let id = dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("unknown")
            .to_string();
        self.extensions.push(LoadedExtension {
            manifest: ExtensionManifest {
                id,
                name: "Invalid extension".to_string(),
                version: String::new(),
                description: String::new(),
                runtime: "invalid".to_string(),
                entry: None,
                actions: Vec::new(),
                permissions: Vec::new(),
            },
            rules: Vec::new(),
            wasm: None,
            dir: Some(dir.to_path_buf()),
            error: Some(error),
            template_json: String::new(),
        });
    }

    pub fn install_source(&mut self, source: &str, temp_root: &Path) -> Result<String, String> {
        let source = source.trim();
        if source.is_empty() {
            return Err("empty extension path or URL".to_string());
        }
        if source.starts_with("http://") || source.starts_with("https://") {
            let _ = fs::create_dir_all(temp_root);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0);
            let file = temp_root.join(format!("download-{}-{stamp}.bin", std::process::id()));
            let output = Command::new("curl")
                .args([
                    "-fsSL",
                    "--max-time",
                    "120",
                    "--connect-timeout",
                    "20",
                    "-o",
                ])
                .arg(&file)
                .arg(source)
                .output()
                .map_err(|error| format!("could not run curl: {error}"))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let _ = fs::remove_file(&file);
                return Err(format!("download failed: {}", stderr.trim()));
            }
            let result = self.install_archive_file(&file, temp_root);
            let _ = fs::remove_file(&file);
            return result;
        }
        let path = Path::new(source.strip_prefix("file://").unwrap_or(source));
        if path.is_dir() {
            self.install_dir(path)
        } else if path.is_file() {
            self.install_archive_file(path, temp_root)
        } else {
            Err(format!("extension source not found: {}", path.display()))
        }
    }

    fn install_archive_file(&mut self, archive: &Path, temp_root: &Path) -> Result<String, String> {
        let bytes = fs::read(archive).map_err(|error| format!("read archive: {error}"))?;
        let _ = fs::create_dir_all(temp_root);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0);
        let staging = temp_root.join(format!("extract-{}-{stamp}", std::process::id()));
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging).map_err(|error| format!("create temp dir: {error}"))?;
        let result = if bytes.starts_with(b"PK") {
            let output = Command::new("unzip")
                .args(["-q", "-o"])
                .arg(archive)
                .arg("-d")
                .arg(&staging)
                .output()
                .map_err(|error| format!("could not run unzip: {error}"))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "unzip failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ))
            }
        } else if bytes.starts_with(&[0x1f, 0x8b]) {
            let output = Command::new("tar")
                .args(["-xzf"])
                .arg(archive)
                .arg("-C")
                .arg(&staging)
                .output()
                .map_err(|error| format!("could not run tar: {error}"))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "tar failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ))
            }
        } else {
            Err("unsupported archive format (expected .zip or .tar.gz)".to_string())
        };
        let final_result = result.and_then(|_| {
            let root = find_package_root(&staging)?;
            self.install_dir(&root)
        });
        let _ = fs::remove_dir_all(&staging);
        final_result
    }

    fn install_dir(&mut self, source: &Path) -> Result<String, String> {
        let services = HostServices::new(self.timers.clone(), self.notes.clone());
        let package = read_extension_dir(source, Some(services))?;
        let manifest = package.manifest;
        if is_reserved_builtin_id(&manifest.id) {
            return Err(format!(
                "extension id `{}` is reserved for the bundled built-in extension",
                manifest.id
            ));
        }
        validate_extension_policy(
            &manifest,
            &package.compiled,
            package.wasm.is_some(),
            &self.action_owners,
        )?;
        let target = self.extensions_dir.join(&manifest.id);
        if target.exists() {
            return Err(format!(
                "extension `{}` is already installed; delete it first",
                manifest.id
            ));
        }
        let staging = self.extensions_dir.join(format!(
            ".installing-{}-{}",
            manifest.id,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&staging);
        copy_dir_all(source, &staging).map_err(|error| format!("copy extension files: {error}"))?;
        if let Err(error) = fs::rename(&staging, &target) {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("install extension: {error}"));
        }
        self.reload();
        Ok(manifest.id)
    }

    pub fn remove_extension(&mut self, id: &str) -> Result<String, String> {
        if is_reserved_builtin_id(id) {
            if !self.extensions.iter().any(|ext| ext.manifest.id == id) {
                return Err(format!("extension `{id}` is not loaded"));
            }
            mark_builtin_deleted(&self.extensions_dir, id)?;
            let dir = self.extensions_dir.join(id);
            if dir.exists() {
                fs::remove_dir_all(&dir).map_err(|error| format!("remove extension: {error}"))?;
            }
            self.reload();
            return Ok(id.to_string());
        }
        let dir = self
            .extensions
            .iter()
            .find(|ext| ext.manifest.id == id)
            .and_then(|ext| ext.dir.clone())
            .ok_or_else(|| format!("extension `{id}` is not loaded"))?;
        let root = fs::canonicalize(&self.extensions_dir)
            .map_err(|error| format!("extensions directory: {error}"))?;
        let canonical =
            fs::canonicalize(&dir).map_err(|error| format!("extension path: {error}"))?;
        if !canonical.starts_with(&root) {
            return Err("refusing to remove extension outside extensions directory".to_string());
        }
        fs::remove_dir_all(&canonical).map_err(|error| format!("remove extension: {error}"))?;
        self.reload();
        Ok(id.to_string())
    }

    pub fn summaries(&self) -> Vec<ExtensionSummary> {
        self.extensions
            .iter()
            .map(|ext| ExtensionSummary {
                id: ext.manifest.id.clone(),
                name: ext.manifest.name.clone(),
                version: ext.manifest.version.clone(),
                description: ext.manifest.description.clone(),
                runtime: ext.manifest.runtime.clone(),
                actions: {
                    let mut actions: BTreeSet<String> =
                        ext.manifest.actions.iter().cloned().collect();
                    for rule in &ext.rules {
                        actions.insert(rule.action.clone());
                        if let Some(action) = rule
                            .else_branch
                            .as_ref()
                            .and_then(|branch| branch.action.clone())
                        {
                            actions.insert(action);
                        }
                    }
                    actions.into_iter().collect()
                },
                permissions: ext.manifest.permissions.clone(),
                commands: ext
                    .rules
                    .iter()
                    .map(|rule| CommandSummary {
                        name: rule.command.clone(),
                        action: rule.action.clone(),
                        patterns: rule.patterns.iter().map(|p| p.source.clone()).collect(),
                    })
                    .collect(),
                error: ext.error.clone(),
            })
            .collect()
    }

    fn find_runtime_match(&self, input: &str) -> Option<RuleMatch> {
        let provider = RuntimePredicateProvider {
            notes: self.notes.as_ref(),
            timers: self.timers.as_ref(),
        };
        find_match_with_provider(&self.rules, input, &provider)
    }

    pub fn handle_text(&mut self, text: &str) -> Result<TurnResult, String> {
        let input = text.trim();
        if let Some(pending) = self.pending.take() {
            match self.resolve_pending(&pending, input) {
                PendingResolution::Confirmed(arguments) => {
                    let arguments_value = Value::Object(
                        arguments
                            .into_iter()
                            .collect::<serde_json::Map<String, Value>>(),
                    );
                    if pending.action == "notes_delete_many" {
                        return self.execute_delete_many(&arguments_value);
                    }
                    return self.execute_action(
                        &pending.action,
                        arguments_value,
                        pending.reply.as_deref(),
                    );
                }
                PendingResolution::ChosenIntent(intent) => {
                    if intent.action.is_empty() {
                        return Ok(TurnResult {
                            reply: intent.reply.clone().unwrap_or_default(),
                            trace: None,
                        });
                    }
                    let arguments_value = Value::Object(
                        intent
                            .arguments
                            .into_iter()
                            .collect::<serde_json::Map<String, Value>>(),
                    );
                    return self.run_action(
                        &intent.action,
                        arguments_value,
                        intent.reply.as_deref(),
                    );
                }
                PendingResolution::NewNote(body) => {
                    return self.execute_action("notes_create", json!({ "body": body }), None);
                }
                PendingResolution::DeleteMultiple(ids) => {
                    return self.ask_delete_multiple(&ids, pending.reply.as_deref());
                }
                PendingResolution::Resolved(arguments) => {
                    let arguments_value = Value::Object(
                        arguments
                            .into_iter()
                            .collect::<serde_json::Map<String, Value>>(),
                    );
                    return self.run_action(
                        &pending.action,
                        arguments_value,
                        pending.reply.as_deref(),
                    );
                }
                PendingResolution::Ask(updated, prompt) => {
                    let prompt = self.set_pending_ask(updated, prompt);
                    return Ok(TurnResult {
                        reply: prompt,
                        trace: None,
                    });
                }
                PendingResolution::Reply(reply) => {
                    return Ok(TurnResult { reply, trace: None });
                }
                PendingResolution::Cancelled => {
                    return Ok(TurnResult {
                        reply: "Okay, cancelled.".to_string(),
                        trace: None,
                    });
                }
                PendingResolution::NotAnAnswer => {
                    // User issued a new command instead of answering; fall through.
                }
            }
        }

        let search = self.search_runtime_matches(input);
        let mut matched = self.auto_selected_match(input, &search);
        if matched.is_none() {
            if let Some(canonical) = self.try_canonicalize(input) {
                let canonical_search = self.search_runtime_matches(&canonical);
                if let Some(candidate) = self.auto_selected_match(&canonical, &canonical_search) {
                    eprintln!(
                        "canonicalizer matched: `{}` -> `{}` -> {}.{}",
                        truncate_context_line(input),
                        truncate_context_line(&canonical),
                        candidate.extension_id,
                        candidate.action
                    );
                    matched = Some(candidate);
                }
            }
        }
        let Some(matched) = matched else {
            return self.fallback_for_search(input, &search);
        };
        if let Some(error) = &matched.condition_error {
            eprintln!(
                "guard evaluation error for command `{}`: {error}",
                matched.command
            );
        }
        if matched.action.is_empty() {
            let reply = matched.reply.clone().unwrap_or_default();
            self.remember_context(format!("Last reply: {reply}"));
            return Ok(TurnResult { reply, trace: None });
        }
        let arguments = match render_arguments(&matched.arguments, &matched.captures) {
            Ok(arguments) => arguments,
            Err(_) => {
                return Ok(TurnResult {
                    reply: "I need a bit more information to do that. Could you add the missing detail?".to_string(),
                    trace: None,
                });
            }
        };
        let arguments_value = Value::Object(
            arguments
                .into_iter()
                .collect::<serde_json::Map<String, Value>>(),
        );
        self.run_action(&matched.action, arguments_value, matched.reply.as_deref())
    }

    fn search_runtime_matches(&self, input: &str) -> MatchSearch {
        let provider = RuntimePredicateProvider {
            notes: self.notes.as_ref(),
            timers: self.timers.as_ref(),
        };
        search_matches_with_provider(&self.rules, input, &provider)
    }

    fn auto_selected_match(&self, input: &str, search: &MatchSearch) -> Option<RuleMatch> {
        match &search.status {
            MatchStatus::Exact => search.selected.clone(),
            MatchStatus::Approximate { confidence }
                if *confidence >= APPROX_AUTO_EXECUTE_CONFIDENCE =>
            {
                if let Some(candidate) = search.selected.as_ref() {
                    log_approximate_candidate(input, candidate);
                }
                search.selected.clone()
            }
            _ => None,
        }
    }

    fn fallback_for_search(
        &mut self,
        input: &str,
        search: &MatchSearch,
    ) -> Result<TurnResult, String> {
        match &search.status {
            MatchStatus::Approximate { .. } => {
                if let Some(candidate) = search.selected.as_ref() {
                    log_approximate_candidate(input, candidate);
                    if let Some(intent) = candidate_intent(candidate) {
                        let prompt = format!(
                            "Did I understand you right? You wanted to {} ({}% confident). Reply yes or no.",
                            intent.label,
                            (candidate.confidence * 100.0).round()
                        );
                        let pending = PendingClarification {
                            action: String::new(),
                            arguments: BTreeMap::new(),
                            reply: None,
                            missing: PendingMissing::IntentConfirmation,
                            prompt: prompt.clone(),
                            intents: vec![intent],
                        };
                        let prompt = self.set_pending_ask(pending, prompt);
                        return Ok(TurnResult {
                            reply: prompt,
                            trace: None,
                        });
                    }
                }
                Ok(unknown_command_result())
            }
            MatchStatus::Ambiguous { .. } => self.ask_for_intent_choice(input, &search.candidates),
            MatchStatus::BelowThreshold { best_confidence } => {
                if *best_confidence >= SUGGESTION_MIN_CONFIDENCE {
                    self.ask_for_intent_choice(input, &search.candidates)
                } else {
                    Ok(unknown_command_result())
                }
            }
            MatchStatus::NoMatch => Ok(unknown_command_result()),
            MatchStatus::Exact => Ok(unknown_command_result()),
        }
    }

    fn canonical_examples_now(&mut self) -> Vec<CanonicalExample> {
        if self.canonical_examples.is_none() {
            let mut examples = Vec::new();
            for extension in &self.extensions {
                if extension.template_json.is_empty() {
                    continue;
                }
                examples.extend(canonicalizer::examples_from_template(
                    &extension.manifest.id,
                    &extension.template_json,
                    canonicalizer::MAX_CANONICAL_EXAMPLES_PER_COMMAND,
                ));
            }
            self.canonical_examples = Some(examples);
        }
        self.canonical_examples.clone().unwrap_or_default()
    }

    fn build_canonicalize_request(&mut self, input: &str) -> CanonicalizeRequest {
        let examples = self.canonical_examples_now();
        let selected = select_examples(&examples, input, CANONICALIZER_TOP_K);
        CanonicalizeRequest {
            input: input.to_string(),
            context: self.canonical_context_lines(),
            examples: selected,
        }
    }

    fn canonical_context_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .recent_context
            .iter()
            .map(|line| truncate_context_line(line))
            .collect();
        if let Some(id) = self.recent_note_id.as_deref() {
            if let Some(note) = self.note_by_id(id) {
                lines.push(format!("Recent note: {}", note_label_of(&note)));
            }
        }
        if let Some(id) = self.last_edited_note_id.as_deref() {
            if Some(id) != self.recent_note_id.as_deref() {
                if let Some(note) = self.note_by_id(id) {
                    lines.push(format!("Last edited note: {}", note_label_of(&note)));
                }
            }
        }
        let timers = self.timer_entries();
        if !timers.is_empty() {
            lines.push(format!("Active timers: {}", format_timer_choices(&timers)));
        }
        let alarms = self.alarm_entries();
        if !alarms.is_empty() {
            lines.push(format!("Active alarms: {}", format_timer_choices(&alarms)));
        }
        lines
            .into_iter()
            .map(|line| truncate_context_line(&line))
            .collect()
    }

    fn try_canonicalize(&mut self, input: &str) -> Option<String> {
        self.canonicalizer.as_ref()?;
        let request = self.build_canonicalize_request(input);
        let canonicalizer = self.canonicalizer.as_mut()?;
        match canonicalizer.canonicalize(&request) {
            Ok(Some(text)) => {
                let text = text.trim().to_string();
                if text.is_empty() {
                    None
                } else {
                    Some(text)
                }
            }
            Ok(None) => None,
            Err(error) => {
                eprintln!("canonicalizer failed: {error}");
                None
            }
        }
    }

    fn remember_context(&mut self, line: String) {
        let line = truncate_context_line(&line);
        if line.is_empty() {
            return;
        }
        if self.recent_context.len() >= MAX_RECENT_CONTEXT_LINES {
            self.recent_context.pop_front();
        }
        self.recent_context.push_back(line);
    }

    fn ask_for_intent_choice(
        &mut self,
        input: &str,
        candidates: &[RuleMatch],
    ) -> Result<TurnResult, String> {
        let mut intents: Vec<PendingIntent> = Vec::new();
        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
        for candidate in candidates {
            let Some(intent) = candidate_intent(candidate) else {
                continue;
            };
            let key = (intent.action.clone(), format!("{:?}", intent.arguments));
            if seen.insert(key) {
                intents.push(intent);
            }
            if intents.len() >= 3 {
                break;
            }
        }
        if intents.is_empty() {
            return Ok(TurnResult {
                reply: "I don't know that command yet. Open Extensions to see available commands."
                    .to_string(),
                trace: None,
            });
        }
        let prompt = if intents.len() == 1 {
            format!(
                "Did I understand you right? Did you mean: {}? Reply yes or no.",
                intents[0].label
            )
        } else {
            let mut text = format!("Did you mean one of these for \"{}\"?\n", input.trim());
            for (index, intent) in intents.iter().enumerate() {
                text.push_str(&format!("{}) {}\n", index + 1, intent.label));
            }
            text.push_str("Reply with a number or cancel.");
            text
        };
        let missing = if intents.len() == 1 {
            PendingMissing::IntentConfirmation
        } else {
            PendingMissing::IntentChoice
        };
        let pending = PendingClarification {
            action: String::new(),
            arguments: BTreeMap::new(),
            reply: None,
            missing,
            prompt: prompt.clone(),
            intents,
        };
        let prompt = self.set_pending_ask(pending, prompt);
        Ok(TurnResult {
            reply: prompt,
            trace: None,
        })
    }

    fn run_action(
        &mut self,
        action: &str,
        mut arguments: Value,
        reply_template: Option<&str>,
    ) -> Result<TurnResult, String> {
        if matches!(action, "notes_append" | "notes_get" | "notes_remove_text") {
            if let Some(resolved) = self.resolve_context_note_arguments(&arguments) {
                arguments = resolved;
            }
            arguments = self.resolve_note_phrase_arguments(arguments);
        }
        if matches!(
            action,
            "timers_cancel" | "timers_get" | "alarms_cancel" | "alarms_get"
        ) {
            arguments = self.resolve_reference_arguments(arguments, action.starts_with("alarms_"));
        }
        if action == "notes_delete" {
            return self.start_note_delete(&arguments, reply_template);
        }
        if action == "notes_remove_text" {
            return self.start_note_remove_text(&arguments, reply_template);
        }
        self.execute_action(action, arguments, reply_template)
    }

    fn resolve_reference_arguments(&self, arguments: Value, is_alarm: bool) -> Value {
        let Some(mut object) = arguments.as_object().cloned() else {
            return arguments;
        };
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let cleaned_id = strip_answer_fillers(&id);
        let contextual = if is_alarm {
            cleaned_id.is_empty()
                || matches!(
                    cleaned_id.as_str(),
                    "it" | "this"
                        | "that"
                        | "alarm"
                        | "my alarm"
                        | "wake up alarm"
                        | "wake-up alarm"
                        | "wakeup alarm"
                )
        } else {
            cleaned_id.is_empty()
                || matches!(
                    cleaned_id.as_str(),
                    "it" | "this" | "that" | "timer" | "my timer"
                )
        };
        let entries = if is_alarm {
            self.alarm_entries()
        } else {
            self.timer_entries()
        };
        if contextual {
            if entries.len() == 1 {
                if let Some(entry_id) = entries[0].get("id").and_then(Value::as_str) {
                    object.insert("id".to_string(), Value::String(entry_id.to_string()));
                }
            } else if !id.is_empty() {
                object.remove("id");
            }
        } else {
            let raw_id = object
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let exact = entries
                .iter()
                .any(|entry| entry.get("id").and_then(Value::as_str) == Some(raw_id.as_str()));
            if !exact && !raw_id.is_empty() {
                let answer = strip_answer_fillers(&raw_id.to_lowercase());
                let matches: Vec<Value> = entries
                    .iter()
                    .filter(|entry| timer_matches(entry, &answer))
                    .cloned()
                    .collect();
                if matches.len() == 1 {
                    if let Some(entry_id) = matches[0].get("id").and_then(Value::as_str) {
                        object.insert("id".to_string(), Value::String(entry_id.to_string()));
                    }
                }
            }
        }
        Value::Object(object)
    }

    fn resolve_context_note_arguments(&self, arguments: &Value) -> Option<Value> {
        let mut object = arguments.as_object()?.clone();
        let id = object.get("id")?.as_str()?.trim().to_lowercase();
        let resolved = match id.as_str() {
            "this" | "that" | "current" | "recent" => self.recent_note_id.clone(),
            "last-edited" | "last edited" => self.last_edited_note_id.clone(),
            "last" | "latest" | "newest" => self
                .note_entries(1)
                .first()
                .and_then(|note| note.get("id"))
                .and_then(Value::as_str)
                .map(str::to_string),
            _ => None,
        }?;
        object.insert("id".to_string(), Value::String(resolved));
        Some(Value::Object(object))
    }

    fn resolve_note_phrase_arguments(&self, arguments: Value) -> Value {
        let Some(mut object) = arguments.as_object().cloned() else {
            return arguments;
        };
        let Some(raw_id) = object.get("id").and_then(Value::as_str) else {
            return arguments;
        };
        let id = raw_id.trim();
        let lower = id.to_lowercase();
        if id.is_empty()
            || id.chars().all(|ch| ch.is_ascii_digit())
            || matches!(
                lower.as_str(),
                "this"
                    | "that"
                    | "current"
                    | "recent"
                    | "last"
                    | "latest"
                    | "newest"
                    | "last-edited"
                    | "last edited"
            )
        {
            return arguments;
        }
        if matches!(
            lower.as_str(),
            "note" | "the note" | "a note" | "my note" | "this note" | "that note"
        ) {
            object.remove("id");
            return Value::Object(object);
        }
        if matches!(
            lower.as_str(),
            "last note"
                | "the last note"
                | "latest note"
                | "the latest note"
                | "newest note"
                | "the newest note"
        ) {
            if let Some(note_id) = self
                .note_entries(1)
                .first()
                .and_then(|note| note.get("id"))
                .and_then(Value::as_str)
            {
                object.insert("id".to_string(), Value::String(note_id.to_string()));
            }
            return Value::Object(object);
        }
        let matches = self.search_note_entries(id);
        if matches.len() == 1 {
            if let Some(note_id) = matches[0].get("id").and_then(Value::as_str) {
                object.insert("id".to_string(), Value::String(note_id.to_string()));
            }
        }
        Value::Object(object)
    }

    fn start_note_remove_text(
        &mut self,
        arguments: &Value,
        reply_template: Option<&str>,
    ) -> Result<TurnResult, String> {
        let args = value_to_map(arguments);
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if text.is_empty() {
            let mut pending_args = BTreeMap::new();
            pending_args.insert("id".to_string(), Value::String(id));
            let prompt = "What should I remove from the note?".to_string();
            let pending = PendingClarification {
                action: "notes_remove_text".to_string(),
                arguments: pending_args,
                reply: reply_template.map(str::to_string),
                missing: PendingMissing::Field("text".to_string()),
                prompt: prompt.clone(),
                intents: Vec::new(),
            };
            let prompt = self.set_pending_ask(pending, prompt);
            return Ok(TurnResult {
                reply: prompt,
                trace: None,
            });
        }
        let Some(note) = self.note_by_id(&id) else {
            let mut base = BTreeMap::new();
            base.insert("text".to_string(), Value::String(text));
            let attempted = if id.is_empty() {
                None
            } else {
                Some(id.as_str())
            };
            return self.ask_note_clarification(
                "notes_remove_text",
                base,
                attempted,
                reply_template,
                "Which note should I remove text from?",
            );
        };
        let note_label = note_label_of(&note);
        let has_text = match lock(&self.notes).contains_text(&id, &text) {
            Ok(value) => value,
            Err(error) => {
                return Ok(TurnResult {
                    reply: format!("Could not read note {note_label}: {}", error.message),
                    trace: None,
                });
            }
        };
        if !has_text {
            return Ok(TurnResult {
                reply: format!("I couldn't find \"{text}\" in note {note_label}."),
                trace: None,
            });
        }
        let prompt = format!(
            "Remove \"{text}\" from note {note_label}? Say yes to confirm or no to cancel."
        );
        let mut resolved_args = BTreeMap::new();
        resolved_args.insert("id".to_string(), Value::String(id));
        resolved_args.insert("text".to_string(), Value::String(text));
        let pending = PendingClarification {
            action: "notes_remove_text".to_string(),
            arguments: resolved_args,
            reply: reply_template.map(str::to_string),
            missing: PendingMissing::Confirmation,
            prompt: prompt.clone(),
            intents: Vec::new(),
        };
        let prompt = self.set_pending_ask(pending, prompt);
        Ok(TurnResult {
            reply: prompt,
            trace: None,
        })
    }

    fn start_note_delete(
        &mut self,
        arguments: &Value,
        reply_template: Option<&str>,
    ) -> Result<TurnResult, String> {
        let args = value_to_map(arguments);
        let target = args
            .get("id")
            .or_else(|| args.get("target"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let lower = target.to_lowercase();
        if let Some(ids) = parse_note_id_list(&lower) {
            if ids.len() > 1 {
                let missing: Vec<String> = ids
                    .iter()
                    .filter(|id| self.note_by_id(id).is_none())
                    .cloned()
                    .collect();
                if !missing.is_empty() {
                    return self.ask_delete_note(
                        None,
                        reply_template,
                        "I couldn't find one or more of those notes.",
                    );
                }
                return self.ask_delete_multiple(&ids, reply_template);
            }
        }
        let note_id = match lower.as_str() {
            "this" | "current" | "recent" | "that" => self.recent_note_id.clone(),
            "last-edited" | "last edited" => self.last_edited_note_id.clone(),
            "last" | "latest" | "newest" => self
                .note_entries(1)
                .first()
                .and_then(|note| note.get("id"))
                .and_then(Value::as_str)
                .map(str::to_string),
            "" => None,
            other if other.chars().all(|ch| ch.is_ascii_digit()) => Some(other.to_string()),
            other => {
                let query =
                    delete_query_from_target(other).unwrap_or_else(|| other.trim().to_string());
                if query.is_empty()
                    || is_ignorable_id_word(&query)
                    || matches!(query.as_str(), "note" | "notes" | "it")
                {
                    return self.ask_delete_note(
                        None,
                        reply_template,
                        "Which note should I delete?",
                    );
                }
                let matches = self.search_note_entries(&query);
                match matches.len() {
                    0 => {
                        return Ok(TurnResult {
                            reply: format!("I couldn't find a note containing \"{query}\"."),
                            trace: None,
                        });
                    }
                    1 => matches[0]
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    _ => {
                        let prompt = format!(
                            "I found several notes containing \"{query}\": {}. Which one should I delete? Say a phrase from the note or \"all of them\".",
                            format_note_search_choices(&matches)
                        );
                        let candidate_ids: Vec<Value> = matches
                            .iter()
                            .filter_map(|note| {
                                note.get("id")
                                    .and_then(Value::as_str)
                                    .map(|id| Value::String(id.to_string()))
                            })
                            .collect();
                        let mut arguments = BTreeMap::new();
                        arguments.insert("candidates".to_string(), Value::Array(candidate_ids));
                        let pending = PendingClarification {
                            action: "notes_delete".to_string(),
                            arguments,
                            reply: reply_template.map(str::to_string),
                            missing: PendingMissing::NoteId,
                            prompt: prompt.clone(),
                            intents: Vec::new(),
                        };
                        let prompt = self.set_pending_ask(pending, prompt);
                        return Ok(TurnResult {
                            reply: prompt,
                            trace: None,
                        });
                    }
                }
            }
        };

        let Some(note_id) = note_id else {
            let prompt = if matches!(lower.as_str(), "this" | "current" | "recent" | "that") {
                "Which note do you mean? There is no current note in this conversation yet."
            } else if matches!(lower.as_str(), "last-edited" | "last edited") {
                "Which note do you mean? I haven't edited a note in this conversation yet."
            } else {
                "Which note should I delete?"
            };
            return self.ask_delete_note(None, reply_template, prompt);
        };

        let Some(note) = self.note_by_id(&note_id) else {
            return self.ask_delete_note(
                Some(&note_id),
                reply_template,
                "Which note should I delete?",
            );
        };
        let note_label = note_label_of(&note);
        let prompt = format!("Delete note {note_label}? Say yes to confirm or no to cancel.");
        let mut resolved_args = BTreeMap::new();
        resolved_args.insert("id".to_string(), Value::String(note_id));
        let pending = PendingClarification {
            action: "notes_delete".to_string(),
            arguments: resolved_args,
            reply: reply_template.map(str::to_string),
            missing: PendingMissing::Confirmation,
            prompt: prompt.clone(),
            intents: Vec::new(),
        };
        let prompt = self.set_pending_ask(pending, prompt);
        Ok(TurnResult {
            reply: prompt,
            trace: None,
        })
    }

    fn ask_delete_multiple(
        &mut self,
        ids: &[String],
        reply_template: Option<&str>,
    ) -> Result<TurnResult, String> {
        let mut labels = Vec::new();
        for id in ids {
            if let Some(note) = self.note_by_id(id) {
                labels.push(note_label_of(&note));
            } else {
                labels.push("\"unknown note\"".to_string());
            }
        }
        let prompt = format!(
            "Delete notes {}? Say yes to confirm or no to cancel.",
            labels.join("; ")
        );
        let mut arguments = BTreeMap::new();
        arguments.insert(
            "ids".to_string(),
            Value::Array(ids.iter().cloned().map(Value::String).collect()),
        );
        let pending = PendingClarification {
            action: "notes_delete_many".to_string(),
            arguments,
            reply: reply_template.map(str::to_string),
            missing: PendingMissing::Confirmation,
            prompt: prompt.clone(),
            intents: Vec::new(),
        };
        let prompt = self.set_pending_ask(pending, prompt);
        Ok(TurnResult {
            reply: prompt,
            trace: None,
        })
    }

    fn execute_delete_many(&mut self, arguments: &Value) -> Result<TurnResult, String> {
        let Some(ids) = arguments.get("ids").and_then(Value::as_array) else {
            return Ok(TurnResult {
                reply: "No notes selected.".to_string(),
                trace: None,
            });
        };
        let mut deleted = Vec::new();
        for value in ids {
            let Some(id) = value.as_str() else {
                continue;
            };
            let fallback_label = self
                .note_by_id(id)
                .map(|note| note_label_of(&note))
                .unwrap_or_else(|| "\"unknown note\"".to_string());
            let result = { lock(&self.notes).delete(id) };
            match result {
                Ok(data) => {
                    self.update_note_context("notes_delete", &data);
                    let label = data
                        .get("note")
                        .map(note_label_of)
                        .unwrap_or(fallback_label);
                    deleted.push(label);
                }
                Err(error) => {
                    return Ok(TurnResult {
                        reply: format!("Could not delete note {fallback_label}: {}", error.message),
                        trace: None,
                    });
                }
            }
        }
        let reply = format!("Deleted notes: {}.", deleted.join(", "));
        self.remember_context(format!("Last action: notes_delete_many -> {reply}"));
        Ok(TurnResult { reply, trace: None })
    }

    fn ask_delete_note(
        &mut self,
        attempted_id: Option<&str>,
        reply_template: Option<&str>,
        prefix: &str,
    ) -> Result<TurnResult, String> {
        self.ask_note_clarification(
            "notes_delete",
            BTreeMap::new(),
            attempted_id,
            reply_template,
            prefix,
        )
    }

    fn ask_note_clarification(
        &mut self,
        action: &str,
        arguments: BTreeMap<String, Value>,
        attempted_id: Option<&str>,
        reply_template: Option<&str>,
        prefix: &str,
    ) -> Result<TurnResult, String> {
        let notes = self.note_entries(5);
        if notes.is_empty() {
            return Ok(TurnResult {
                reply: "There are no notes in Jolla Notes yet.".to_string(),
                trace: None,
            });
        }
        let answer_hint = "Reply with a few words from the note or \"last note\".";
        let choices = format_note_choices(&notes);
        let prompt = if attempted_id.is_some() {
            format!("I couldn't find that note. {prefix} Your notes: {choices}. {answer_hint}")
        } else if action == "notes_delete"
            && (prefix.starts_with("Which note should") || prefix == "Which note should I delete?")
        {
            format!("Which note should I delete? Your notes: {choices}. {answer_hint}")
        } else {
            format!("{prefix} Your notes: {choices}. {answer_hint}")
        };
        let pending = PendingClarification {
            action: action.to_string(),
            arguments,
            reply: reply_template.map(str::to_string),
            missing: PendingMissing::NoteId,
            prompt: prompt.clone(),
            intents: Vec::new(),
        };
        let prompt = self.set_pending_ask(pending, prompt);
        Ok(TurnResult {
            reply: prompt,
            trace: None,
        })
    }

    fn execute_action(
        &mut self,
        action: &str,
        arguments: Value,
        reply_template: Option<&str>,
    ) -> Result<TurnResult, String> {
        let Some(owner) = self.action_owners.get(action).cloned() else {
            return Ok(TurnResult {
                reply: format!("Unknown action `{action}`."),
                trace: None,
            });
        };
        let Some(extension) = self
            .extensions
            .iter_mut()
            .find(|ext| ext.manifest.id == owner)
        else {
            return Ok(TurnResult {
                reply: format!("Extension `{owner}` is not loaded."),
                trace: None,
            });
        };
        let Some(wasm) = extension.wasm.as_mut() else {
            return Ok(TurnResult {
                reply: format!("Extension `{owner}` has no WASM action module."),
                trace: None,
            });
        };
        let result = wasm.invoke(action, arguments.clone());

        if result.ok {
            let data = result.data.clone().unwrap_or(Value::Null);
            self.update_note_context(action, &data);
            let reply = match reply_template {
                Some(template) => render_reply(template, &data),
                None => data
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| "Done.".to_string()),
            };
            self.remember_context(format!("Last action: {action} -> {reply}"));
            let trace = if action.starts_with("system_") {
                None
            } else {
                Some(ActionTrace {
                    name: action.to_string(),
                    arguments,
                    result,
                })
            };
            return Ok(TurnResult { reply, trace });
        }

        if let Some(clarification) =
            self.clarify_for_failure(action, &arguments, reply_template, result.error.as_ref())
        {
            match clarification {
                Clarification::Ask(pending, prompt) => {
                    let prompt = self.set_pending_ask(pending, prompt);
                    return Ok(TurnResult {
                        reply: prompt,
                        trace: None,
                    });
                }
                Clarification::Reply(reply) => {
                    return Ok(TurnResult { reply, trace: None });
                }
            }
        }

        let reply = match &result.error {
            Some(error) => format!("{action} failed: {}", error.message),
            None => format!("{action} failed."),
        };
        self.remember_context(format!("Last action: {action} failed -> {reply}"));
        let trace = if action.starts_with("system_") {
            None
        } else {
            Some(ActionTrace {
                name: action.to_string(),
                arguments,
                result,
            })
        };
        Ok(TurnResult { reply, trace })
    }

    fn set_pending_ask(&mut self, mut pending: PendingClarification, prompt: String) -> String {
        let prompt = with_cancel_hint(prompt);
        pending.prompt = prompt.clone();
        self.pending = Some(pending);
        prompt
    }

    fn update_note_context(&mut self, action: &str, data: &Value) {
        let note_id = data
            .get("note")
            .and_then(|note| note.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string);
        match action {
            "notes_create" | "notes_append" | "notes_append_latest" | "notes_remove_text" => {
                if let Some(id) = note_id {
                    self.recent_note_id = Some(id.clone());
                    self.last_edited_note_id = Some(id);
                }
            }
            "notes_get" | "notes_read_latest" => {
                if let Some(id) = note_id {
                    self.recent_note_id = Some(id);
                }
            }
            "notes_delete" => {
                if let Some(id) = note_id {
                    if self.recent_note_id.as_deref() == Some(id.as_str()) {
                        self.recent_note_id = None;
                    }
                    if self.last_edited_note_id.as_deref() == Some(id.as_str()) {
                        self.last_edited_note_id = None;
                    }
                }
            }
            _ => {}
        }
    }

    fn clarify_for_failure(
        &self,
        action: &str,
        arguments: &Value,
        reply_template: Option<&str>,
        error: Option<&ToolError>,
    ) -> Option<Clarification> {
        let error = error?;
        if !matches!(
            error.code,
            ErrorCode::InvalidArgument | ErrorCode::MissingField | ErrorCode::NotFound
        ) {
            return None;
        }
        let field = error.field.as_deref();
        let args = value_to_map(arguments);
        let make_pending =
            |arguments: BTreeMap<String, Value>, missing: PendingMissing, prompt: &str| {
                PendingClarification {
                    action: action.to_string(),
                    arguments,
                    reply: reply_template.map(str::to_string),
                    missing,
                    prompt: prompt.to_string(),
                    intents: Vec::new(),
                }
            };

        match action {
            "notes_get" | "notes_append" | "notes_delete" | "notes_remove_text"
                if field == Some("id") =>
            {
                let notes = self.note_entries(5);
                if notes.is_empty() {
                    return Some(Clarification::Reply(
                        "There are no notes in Jolla Notes yet. Create a note first.".to_string(),
                    ));
                }
                let mut args = args;
                let invalid_id = args.remove("id").map(|value| match value {
                    Value::String(text) => text,
                    other => other.to_string(),
                });
                if action == "notes_append" {
                    if let Some(invalid_id) = invalid_id {
                        let token = invalid_id.trim().to_lowercase();
                        if !token.is_empty() && !is_ignorable_id_word(&token) {
                            let body = args
                                .get("body")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let combined = if body.is_empty() {
                                invalid_id
                            } else {
                                format!("{invalid_id} {body}")
                            };
                            args.insert("body".to_string(), Value::String(combined));
                        }
                    }
                }
                let prompt = format!(
                    "Which note do you mean? Your notes: {}. Reply with a few words from the note or \"last note\".",
                    format_note_choices(&notes)
                );
                let pending = make_pending(args, PendingMissing::NoteId, &prompt);
                Some(Clarification::Ask(pending, prompt))
            }
            "notes_remove_text" if field == Some("text") => {
                if error.code == ErrorCode::NotFound {
                    let text = args.get("text").and_then(Value::as_str).unwrap_or("");
                    let id = args.get("id").and_then(Value::as_str).unwrap_or("");
                    let label = self
                        .note_by_id(id)
                        .map(|note| note_label_of(&note))
                        .unwrap_or_else(|| "\"that note\"".to_string());
                    Some(Clarification::Reply(format!(
                        "I couldn't find \"{text}\" in note {label}."
                    )))
                } else {
                    let mut args = args;
                    args.remove("text");
                    let prompt = "What should I remove from the note?".to_string();
                    let pending =
                        make_pending(args, PendingMissing::Field("text".to_string()), &prompt);
                    Some(Clarification::Ask(pending, prompt))
                }
            }
            "notes_create" | "notes_append" | "notes_append_latest" if field == Some("body") => {
                let prompt = match action {
                    "notes_create" => "What should I write in the note?".to_string(),
                    "notes_append" => {
                        let id = args
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if id.is_empty() {
                            "What should I add to the note?".to_string()
                        } else {
                            let label = self
                                .note_by_id(&id)
                                .map(|note| note_label_of(&note))
                                .unwrap_or_else(|| "\"that note\"".to_string());
                            format!("What should I add to note {label}?")
                        }
                    }
                    _ => "What should I add to the last note?".to_string(),
                };
                let pending = make_pending(args, PendingMissing::Body, &prompt);
                Some(Clarification::Ask(pending, prompt))
            }
            "notes_search" if field == Some("query") => {
                let prompt = "What should I search for in your notes?".to_string();
                let pending = make_pending(args, PendingMissing::Query, &prompt);
                Some(Clarification::Ask(pending, prompt))
            }
            "notes_read_latest" => Some(Clarification::Reply(
                "There are no notes in Jolla Notes yet. Create a note first.".to_string(),
            )),
            "notes_append_latest" if field.is_none() => Some(Clarification::Reply(
                "There are no notes in Jolla Notes yet. Create a note first.".to_string(),
            )),
            "timers_get" | "timers_cancel" if field == Some("id") => {
                let timers = self.timer_entries();
                if timers.is_empty() {
                    return Some(Clarification::Reply(
                        "There are no active timers.".to_string(),
                    ));
                }
                let mut args = args;
                args.remove("id");
                args.insert(
                    "candidates".to_string(),
                    Value::Array(timers.clone()),
                );
                let prompt = format!(
                    "Which timer do you mean? Active timers: {}. Reply with its name or duration.",
                    format_timer_choices(&timers)
                );
                let pending = make_pending(args, PendingMissing::TimerId, &prompt);
                Some(Clarification::Ask(pending, prompt))
            }
            "alarms_get" | "alarms_cancel" if field == Some("id") => {
                let alarms = self.alarm_entries();
                if alarms.is_empty() {
                    return Some(Clarification::Reply(
                        "There are no active alarms.".to_string(),
                    ));
                }
                let mut args = args;
                args.remove("id");
                args.insert(
                    "candidates".to_string(),
                    Value::Array(alarms.clone()),
                );
                let prompt = format!(
                    "Which alarm do you mean? Active alarms: {}. Reply with its set time or title.",
                    format_timer_choices(&alarms)
                );
                let pending = make_pending(args, PendingMissing::AlarmId, &prompt);
                Some(Clarification::Ask(pending, prompt))
            }
            "timers_create" if field == Some("duration_seconds") => {
                let mut args = args;
                args.remove("duration_seconds");
                let prompt = "How long should the timer be? For example: 5 minutes.".to_string();
                let pending = make_pending(args, PendingMissing::Duration, &prompt);
                Some(Clarification::Ask(pending, prompt))
            }
            "timers_create" if field == Some("title") => {
                let mut args = args;
                args.remove("title");
                let prompt = "What should I call the timer?".to_string();
                let pending = make_pending(args, PendingMissing::Field("title".into()), &prompt);
                Some(Clarification::Ask(pending, prompt))
            }
            "system_date" if field == Some("when") => Some(Clarification::Reply(
                "I couldn't understand that date. Try: today, tomorrow, yesterday, in a week, in a month, or in a few months."
                    .to_string(),
            )),
            "system_time" if field == Some("when") => Some(Clarification::Reply(
                "I couldn't understand that time. Try: in 2 hours, in 30 minutes, or 2 hours ago."
                    .to_string(),
            )),
            "alarms_wake" | "timers_wake" if field == Some("when") => Some(Clarification::Reply(
                "I couldn't understand that wake-up time. Try: in 40 minutes, in an hour, at 6 am, or at 6 in the evening."
                    .to_string(),
            )),
            _ => {
                if let Some(field) = field {
                    if matches!(
                        error.code,
                        ErrorCode::InvalidArgument | ErrorCode::MissingField
                    ) {
                        let mut args = args;
                        args.remove(field);
                        let human = field.replace('_', " ");
                        let prompt = format!("Could you clarify the {human} for that command?");
                        let pending =
                            make_pending(args, PendingMissing::Field(field.to_string()), &prompt);
                        return Some(Clarification::Ask(pending, prompt));
                    }
                    None
                } else if error.code == ErrorCode::NotFound {
                    Some(Clarification::Reply(
                        "I couldn't find that. Could you give me more detail?".to_string(),
                    ))
                } else {
                    None
                }
            }
        }
    }

    fn resolve_pending(&self, pending: &PendingClarification, input: &str) -> PendingResolution {
        let raw = input.trim();
        let normalized = normalize_phrase(raw);
        if is_cancel_answer(&normalized) {
            return PendingResolution::Cancelled;
        }
        if pending.missing == PendingMissing::Confirmation {
            let answer = strip_answer_fillers(normalized.to_lowercase().as_str());
            if matches!(
                answer.as_str(),
                "yes"
                    | "yeah"
                    | "yep"
                    | "confirm"
                    | "confirmed"
                    | "do it"
                    | "delete"
                    | "delete it"
                    | "sure"
                    | "ok"
                    | "okay"
                    | "yes delete"
            ) {
                return PendingResolution::Confirmed(pending.arguments.clone());
            }
            if matches!(
                answer.as_str(),
                "no" | "nope" | "cancel" | "never mind" | "nevermind" | "do not" | "dont" | "don't"
            ) {
                return PendingResolution::Cancelled;
            }
            if self.find_runtime_match(raw).is_some() {
                return PendingResolution::NotAnAnswer;
            }
            return PendingResolution::Ask(pending.clone(), pending.prompt.clone());
        }
        if pending.missing == PendingMissing::IntentConfirmation {
            let answer = strip_answer_fillers(normalized.to_lowercase().as_str());
            if matches!(
                answer.as_str(),
                "yes"
                    | "yeah"
                    | "yep"
                    | "confirm"
                    | "confirmed"
                    | "do it"
                    | "sure"
                    | "ok"
                    | "okay"
                    | "yes please"
                    | "correct"
                    | "right"
            ) {
                if let Some(intent) = pending.intents.first() {
                    return PendingResolution::ChosenIntent(intent.clone());
                }
            }
            if matches!(
                answer.as_str(),
                "no" | "nope"
                    | "cancel"
                    | "never mind"
                    | "nevermind"
                    | "do not"
                    | "dont"
                    | "don't"
                    | "wrong"
                    | "not that"
            ) {
                return PendingResolution::Cancelled;
            }
            if self.find_runtime_match(raw).is_some() {
                return PendingResolution::NotAnAnswer;
            }
            return PendingResolution::Ask(pending.clone(), pending.prompt.clone());
        }
        if pending.missing == PendingMissing::IntentChoice {
            let answer = normalized.to_lowercase();
            if let Some(index) = parse_intent_choice(&answer, pending.intents.len()) {
                if let Some(intent) = pending.intents.get(index) {
                    return PendingResolution::ChosenIntent(intent.clone());
                }
            }
            if !answer.is_empty()
                && answer
                    .chars()
                    .all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | ')' | ' '))
            {
                return PendingResolution::Ask(pending.clone(), pending.prompt.clone());
            }
            return PendingResolution::NotAnAnswer;
        }
        match &pending.missing {
            PendingMissing::Body => {
                if normalized.is_empty() {
                    return PendingResolution::Ask(pending.clone(), pending.prompt.clone());
                }
                let mut args = pending.arguments.clone();
                args.insert("body".to_string(), Value::String(normalized));
                PendingResolution::Resolved(args)
            }
            PendingMissing::Query => {
                if normalized.is_empty() {
                    return PendingResolution::Ask(pending.clone(), pending.prompt.clone());
                }
                let mut args = pending.arguments.clone();
                args.insert("query".to_string(), Value::String(normalized));
                PendingResolution::Resolved(args)
            }
            PendingMissing::Field(field) => {
                if normalized.is_empty() {
                    return PendingResolution::Ask(pending.clone(), pending.prompt.clone());
                }
                let mut args = pending.arguments.clone();
                args.insert(field.clone(), Value::String(normalized));
                PendingResolution::Resolved(args)
            }
            PendingMissing::Duration => {
                if let Some(seconds) = parse_duration_text(raw).filter(|value| *value > 0) {
                    let mut args = pending.arguments.clone();
                    args.insert("duration_seconds".to_string(), json!(seconds));
                    return PendingResolution::Resolved(args);
                }
                if self.find_runtime_match(raw).is_some() {
                    return PendingResolution::NotAnAnswer;
                }
                let prompt =
                    "I didn't catch the duration. How long should the timer be? For example: 5 minutes."
                        .to_string();
                let mut updated = pending.clone();
                updated.prompt = prompt.clone();
                PendingResolution::Ask(updated, prompt)
            }
            PendingMissing::NoteId => self.resolve_note_id(pending, raw, &normalized),
            PendingMissing::TimerId => {
                self.resolve_domain_id(pending, raw, &normalized, self.timer_entries(), "timer")
            }
            PendingMissing::AlarmId => {
                self.resolve_domain_id(pending, raw, &normalized, self.alarm_entries(), "alarm")
            }
            PendingMissing::Confirmation => {
                PendingResolution::Ask(pending.clone(), pending.prompt.clone())
            }
            PendingMissing::IntentConfirmation | PendingMissing::IntentChoice => {
                PendingResolution::Ask(pending.clone(), pending.prompt.clone())
            }
        }
    }

    fn resolve_note_id(
        &self,
        pending: &PendingClarification,
        raw: &str,
        normalized: &str,
    ) -> PendingResolution {
        let answer = strip_answer_fillers(normalized.to_lowercase().as_str());
        if pending.action == "notes_delete"
            && (answer == "all"
                || answer == "both"
                || answer == "all of them"
                || answer == "both of them"
                || answer.starts_with("all of them")
                || answer.starts_with("both of them")
                || answer.starts_with("all ")
                || answer.starts_with("both "))
        {
            if let Some(candidates) = pending
                .arguments
                .get("candidates")
                .and_then(Value::as_array)
            {
                let mut ids: Vec<String> = candidates
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                ids.sort();
                ids.dedup();
                if !ids.is_empty() {
                    return PendingResolution::DeleteMultiple(ids);
                }
            }
        }
        if matches!(
            answer.as_str(),
            "new one"
                | "new note"
                | "a new note"
                | "new"
                | "create new note"
                | "create a new note"
                | "none of them"
                | "none of those"
                | "none"
                | "no one"
                | "neither"
        ) {
            if pending.action == "notes_append" {
                if let Some(body) = pending
                    .arguments
                    .get("body")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|body| !body.is_empty())
                {
                    return PendingResolution::NewNote(body.to_string());
                }
            }
            return PendingResolution::Cancelled;
        }
        if matches!(
            answer.as_str(),
            "last note"
                | "the last note"
                | "latest note"
                | "the latest note"
                | "newest note"
                | "the newest note"
                | "last"
                | "latest"
                | "newest"
                | "last one"
                | "the last one"
                | "it"
        ) {
            let notes = self.note_entries(1);
            let Some(id) = notes
                .first()
                .and_then(|note| note.get("id"))
                .and_then(Value::as_str)
                .map(str::to_string)
            else {
                return PendingResolution::Reply(
                    "There are no notes in Jolla Notes yet. Create a note first.".to_string(),
                );
            };
            let mut args = pending.arguments.clone();
            args.remove("candidates");
            args.insert("id".to_string(), Value::String(id));
            return PendingResolution::Resolved(args);
        }

        let candidate_notes: Vec<Value> = pending
            .arguments
            .get("candidates")
            .and_then(Value::as_array)
            .map(|candidates| {
                candidates
                    .iter()
                    .filter_map(Value::as_str)
                    .filter_map(|id| self.note_by_id(id))
                    .collect()
            })
            .unwrap_or_default();
        if !candidate_notes.is_empty() {
            let filtered: Vec<Value> = candidate_notes
                .iter()
                .filter(|note| note_matches_answer(note, &answer))
                .cloned()
                .collect();
            if filtered.len() == 1 {
                if let Some(id) = filtered[0].get("id").and_then(Value::as_str) {
                    let mut args = pending.arguments.clone();
                    args.remove("candidates");
                    args.insert("id".to_string(), Value::String(id.to_string()));
                    return PendingResolution::Resolved(args);
                }
            }
        }

        if pending.action == "notes_delete" {
            if let Some(ids) = parse_note_id_list(&answer) {
                if ids.len() > 1 {
                    let missing: Vec<String> = ids
                        .iter()
                        .filter(|id| self.note_by_id(id).is_none())
                        .cloned()
                        .collect();
                    if !missing.is_empty() {
                        let notes = self.note_entries(5);
                        let _ = &missing;
                        let prompt = format!(
                            "I couldn't find one or more of those notes. Which notes should I delete? Your notes: {}. Reply with a few words from the note.",
                            format_note_choices(&notes)
                        );
                        let mut updated = pending.clone();
                        updated.prompt = prompt.clone();
                        return PendingResolution::Ask(updated, prompt);
                    }
                    return PendingResolution::DeleteMultiple(ids);
                }
            }
        }
        if let Some(id) = parse_note_id_answer(&answer) {
            let mut args = pending.arguments.clone();
            args.remove("candidates");
            args.insert("id".to_string(), Value::String(id));
            return PendingResolution::Resolved(args);
        }

        let matches = self.search_note_entries(normalized);
        let matches = if matches.len() > 1 {
            let filtered: Vec<Value> = matches
                .iter()
                .filter(|note| note_matches_answer(note, &answer))
                .cloned()
                .collect();
            if filtered.is_empty() {
                matches
            } else {
                filtered
            }
        } else {
            matches
        };
        match matches.len() {
            1 => {
                let Some(id) = matches[0]
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                else {
                    return PendingResolution::Reply("I couldn't read that note.".to_string());
                };
                let mut args = pending.arguments.clone();
                args.remove("candidates");
                args.insert("id".to_string(), Value::String(id));
                PendingResolution::Resolved(args)
            }
            0 => {
                if self.find_runtime_match(raw).is_some() {
                    return PendingResolution::NotAnAnswer;
                }
                let notes = self.note_entries(3);
                let mut prompt = format!("I couldn't find a note matching \"{normalized}\".");
                if !notes.is_empty() {
                    prompt.push_str(&format!(" Your notes: {}.", format_note_choices(&notes)));
                }
                prompt.push_str(
                    " Which note do you mean? Say a few words from the note or \"last note\".",
                );
                let mut updated = pending.clone();
                updated.prompt = prompt.clone();
                PendingResolution::Ask(updated, prompt)
            }
            _ => {
                let prompt = format!(
                    "I found several matching notes: {}. Which one do you mean? Say more words from the note.",
                    format_note_search_choices(&matches)
                );
                let mut updated = pending.clone();
                let candidate_ids: Vec<Value> = matches
                    .iter()
                    .filter_map(|note| {
                        note.get("id")
                            .and_then(Value::as_str)
                            .map(|id| Value::String(id.to_string()))
                    })
                    .collect();
                updated
                    .arguments
                    .insert("candidates".to_string(), Value::Array(candidate_ids));
                updated.prompt = prompt.clone();
                PendingResolution::Ask(updated, prompt)
            }
        }
    }

    fn resolve_domain_id(
        &self,
        pending: &PendingClarification,
        raw: &str,
        normalized: &str,
        entries: Vec<Value>,
        noun: &str,
    ) -> PendingResolution {
        let snapshot: Vec<Value> = pending
            .arguments
            .get("candidates")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if entries.is_empty() && snapshot.is_empty() {
            return PendingResolution::Reply(format!("There are no active {noun}s."));
        }
        // Match against the exact labels the user was shown in the prompt, so
        // a live countdown that ticked down while the user answered still
        // matches what they read/heard.
        let candidates = if snapshot.is_empty() {
            entries.clone()
        } else {
            snapshot
        };
        let answer = strip_answer_fillers(normalized.to_lowercase().as_str());
        let last_forms = [format!("last {noun}"), format!("the last {noun}")];
        let first_forms = [format!("first {noun}"), format!("the first {noun}")];
        let chosen = if matches!(answer.as_str(), "last" | "latest")
            || last_forms.iter().any(|form| form == &answer)
        {
            candidates.last().cloned()
        } else if matches!(answer.as_str(), "first")
            || first_forms.iter().any(|form| form == &answer)
        {
            candidates.first().cloned()
        } else {
            let matches: Vec<Value> = candidates
                .iter()
                .filter(|entry| timer_matches(entry, &answer))
                .cloned()
                .collect();
            let matches = filter_timers_by_order(matches, &answer);
            if matches.len() == 1 {
                Some(matches[0].clone())
            } else if matches.len() > 1 {
                let prompt = format!(
                    "I found several {noun}s: {}. Which one do you mean? Reply with its name or duration.",
                    format_timer_choices(&matches)
                );
                let mut updated = pending.clone();
                updated
                    .arguments
                    .insert("candidates".to_string(), Value::Array(matches));
                updated.prompt = prompt.clone();
                return PendingResolution::Ask(updated, prompt);
            } else {
                None
            }
        };
        if let Some(entry) = chosen {
            let Some(id) = entry.get("id").and_then(Value::as_str).map(str::to_string) else {
                return PendingResolution::Reply(format!("I couldn't read that {noun}."));
            };
            let mut args = pending.arguments.clone();
            args.remove("candidates");
            args.insert("id".to_string(), Value::String(id));
            return PendingResolution::Resolved(args);
        }
        if self.find_runtime_match(raw).is_some() {
            return PendingResolution::NotAnAnswer;
        }
        let listed = if entries.is_empty() {
            candidates
        } else {
            entries
        };
        let prompt = format!(
            "I couldn't find a {noun} matching \"{normalized}\". Active {noun}s: {}. Which {noun} do you mean? Reply with its name, duration, or alarm time.",
            format_timer_choices(&listed)
        );
        let mut updated = pending.clone();
        updated
            .arguments
            .insert("candidates".to_string(), Value::Array(listed));
        updated.prompt = prompt.clone();
        PendingResolution::Ask(updated, prompt)
    }

    fn note_by_id(&self, id: &str) -> Option<Value> {
        let data = lock(&self.notes)
            .get(NotesGetArgs { id: id.to_string() })
            .ok()?;
        data.get("note").cloned()
    }

    fn note_entries(&self, limit: u32) -> Vec<Value> {
        let Ok(data) = lock(&self.notes).list(NotesListArgs { limit: Some(limit) }) else {
            return Vec::new();
        };
        data.get("notes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    fn search_note_entries(&self, query: &str) -> Vec<Value> {
        let Ok(data) = lock(&self.notes).search(NotesSearchArgs {
            query: query.to_string(),
            limit: Some(5),
        }) else {
            return Vec::new();
        };
        data.get("matches")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    fn timer_entries(&self) -> Vec<Value> {
        let Ok(data) = lock(&self.timers).list_timers() else {
            return Vec::new();
        };
        data.get("timers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    fn alarm_entries(&self) -> Vec<Value> {
        let Ok(data) = lock(&self.timers).list_alarms() else {
            return Vec::new();
        };
        data.get("alarms")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }
}

const BUILTIN_SEED_GENERATION: &str = "builtin-wasm-9";
const DELETED_BUILTINS_FILE: &str = ".deleted-builtins";

fn read_deleted_builtins(extensions_dir: &Path) -> BTreeSet<String> {
    fs::read_to_string(extensions_dir.join(DELETED_BUILTINS_FILE))
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn write_deleted_builtins(extensions_dir: &Path, deleted: &BTreeSet<String>) -> Result<(), String> {
    let mut text = String::new();
    for id in deleted {
        text.push_str(id);
        text.push('\n');
    }
    fs::write(extensions_dir.join(DELETED_BUILTINS_FILE), text)
        .map_err(|error| format!("write deleted-builtin state: {error}"))
}

fn mark_builtin_deleted(extensions_dir: &Path, id: &str) -> Result<(), String> {
    let mut deleted = read_deleted_builtins(extensions_dir);
    deleted.insert(id.to_string());
    write_deleted_builtins(extensions_dir, &deleted)
}

/// Materialize bundled WASM packages into the extensions directory so they
/// load and run through exactly the same runtime path as downloaded extensions.
/// Deleted built-ins stay deleted via `.deleted-builtins`; legacy seeded dirs
/// from versions before the WASM package architecture are migrated/refreshed.
fn seed_builtin_extensions(extensions_dir: &Path) {
    let legacy_marker = extensions_dir.join(".core-en.seeded");
    let legacy_dir = extensions_dir.join("core-en");
    if legacy_marker.exists() && legacy_dir.exists() {
        let _ = fs::remove_dir_all(&legacy_dir);
    }
    let _ = fs::remove_file(&legacy_marker);

    let marker_path = extensions_dir.join(".builtin-extensions.seeded");
    let previous_marker = fs::read_to_string(&marker_path)
        .unwrap_or_default()
        .trim()
        .to_string();
    let deleted_path = extensions_dir.join(DELETED_BUILTINS_FILE);
    if !deleted_path.exists() {
        let mut deleted = BTreeSet::new();
        // Older releases seeded package dirs; a missing dir meant the user
        // deleted that built-in extension. Release 96's in-memory marker did
        // not have dirs, so it must not mark everything deleted.
        if !previous_marker.is_empty() && previous_marker != "builtin-in-memory-1" {
            for package in BUILTIN_PACKAGES {
                if !extensions_dir.join(package.id).exists() {
                    deleted.insert(package.id.to_string());
                }
            }
        }
        let _ = write_deleted_builtins(extensions_dir, &deleted);
    }
    let deleted = read_deleted_builtins(extensions_dir);
    let refresh = previous_marker != BUILTIN_SEED_GENERATION;
    for package in BUILTIN_PACKAGES {
        let dir = extensions_dir.join(package.id);
        if deleted.contains(package.id) {
            if dir.exists() {
                let _ = fs::remove_dir_all(&dir);
            }
            continue;
        }
        if !refresh && dir.join("extension.toml").is_file() && dir.join("extension.wasm").is_file()
        {
            continue;
        }
        if dir.exists() {
            let _ = fs::remove_dir_all(&dir);
        }
        if let Err(error) = fs::create_dir_all(&dir) {
            eprintln!(
                "seed built-in extension `{}` directory: {error}",
                package.id
            );
            continue;
        }
        if let Err(error) = fs::write(dir.join("extension.toml"), package.manifest) {
            eprintln!("seed built-in extension `{}` manifest: {error}", package.id);
            continue;
        }
        if let Err(error) = fs::write(dir.join("extension.wasm"), package.wasm) {
            eprintln!("seed built-in extension `{}` wasm: {error}", package.id);
            continue;
        }
    }
    let _ = fs::write(marker_path, BUILTIN_SEED_GENERATION);
}

struct ReadExtensionPackage {
    manifest: ExtensionManifest,
    compiled: Vec<rules::CompiledRule>,
    wasm: Option<WasmExtension>,
    template_json: String,
    features: FeatureTable,
    lexicons: usize,
    macros: usize,
    definitions: usize,
}

fn read_extension_dir(
    dir: &Path,
    services: Option<HostServices>,
) -> Result<ReadExtensionPackage, String> {
    let manifest_path = dir.join("extension.toml");
    let manifest_text = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("could not read {}: {error}", manifest_path.display()))?;
    let manifest: ExtensionManifest = toml::from_str(&manifest_text)
        .map_err(|error| format!("invalid extension.toml: {error}"))?;
    if !is_safe_id(&manifest.id) {
        return Err(format!("invalid extension id `{}`", manifest.id));
    }
    let mut wasm = None;
    let mut pack = RulePack::default();
    let mut template_json = String::new();
    if let Some(entry) = &manifest.entry {
        let relative = Path::new(entry);
        if relative.is_absolute()
            || relative
                .components()
                .any(|component| !matches!(component, std::path::Component::Normal(_)))
        {
            return Err(format!("invalid wasm entry `{entry}`"));
        }
        let mut module = WasmExtension::load(
            &dir.join(relative),
            services,
            &manifest.id,
            &manifest.permissions,
        )
        .map_err(|error| format!("could not load `{entry}`: {error}"))?;
        let rules_json = module
            .rules_json()
            .map_err(|error| format!("could not read template from `{entry}`: {error}"))?;
        pack = parse_rule_pack(&rules_json)
            .map_err(|error| format!("invalid template in `{entry}`: {error}"))?;
        template_json = rules_json;
        wasm = Some(module);
    }
    let compiled = compile_pack(&manifest.id, &pack)?;
    let features = grammar::merged_feature_table(&pack.features);
    let lexicons = pack.lexicons.len();
    let macros = pack.macros.len();
    let definitions = pack.definitions.len();
    Ok(ReadExtensionPackage {
        manifest,
        compiled,
        wasm,
        template_json,
        features,
        lexicons,
        macros,
        definitions,
    })
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn find_package_root(staging: &Path) -> Result<PathBuf, String> {
    if staging.join("extension.toml").is_file() {
        return Ok(staging.to_path_buf());
    }
    let mut candidates = Vec::new();
    if let Ok(entries) = fs::read_dir(staging) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("extension.toml").is_file() {
                candidates.push(path);
            }
        }
    }
    if candidates.len() == 1 {
        Ok(candidates.remove(0))
    } else {
        Err(
            "archive must contain extension.toml at root or inside one top-level directory"
                .to_string(),
        )
    }
}

fn copy_dir_all(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), target)?;
        } else {
            return Err(io::Error::other(format!(
                "unsupported entry in extension package: {}",
                entry.path().display()
            )));
        }
    }
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn is_reserved_builtin_id(id: &str) -> bool {
    matches!(id, "timers" | "alarms" | "notes" | "time")
}

fn validate_extension_policy(
    manifest: &ExtensionManifest,
    compiled: &[rules::CompiledRule],
    has_wasm: bool,
    action_owners: &BTreeMap<String, String>,
) -> Result<(), String> {
    if manifest.runtime != "wasm" {
        return Err(format!(
            "extension `{}` must declare `runtime = \"wasm\"`",
            manifest.id
        ));
    }
    if !has_wasm || manifest.entry.is_none() {
        return Err(format!(
            "extension `{}` must provide its own WASM action binary (`entry = \"extension.wasm\"`)",
            manifest.id
        ));
    }
    if manifest.actions.is_empty() {
        return Err(format!(
            "extension `{}` must declare the actions provided by its own WASM module in `extension.toml`",
            manifest.id
        ));
    }
    let mut seen_permissions = BTreeSet::new();
    for permission in &manifest.permissions {
        if Permission::parse(permission).is_none() {
            return Err(format!(
                "extension `{}` declares unknown permission `{permission}`",
                manifest.id
            ));
        }
        if !seen_permissions.insert(permission.as_str()) {
            return Err(format!(
                "extension `{}` declares duplicate permission `{permission}`",
                manifest.id
            ));
        }
    }
    let mut seen = BTreeSet::new();
    for action in &manifest.actions {
        if !seen.insert(action) {
            return Err(format!(
                "extension `{}` declares duplicate action `{action}`",
                manifest.id
            ));
        }
        if let Some(owner) = action_owners.get(action) {
            return Err(format!(
                "action `{action}` is already provided by another extension (`{owner}`)"
            ));
        }
    }
    for command in compiled {
        if !manifest.actions.iter().any(|item| item == &command.action) {
            return Err(format!(
                "extension `{}` command `{}` references action `{}` which is not declared in its own `actions` list",
                manifest.id, command.command, command.action
            ));
        }
        if let Some(action) = command
            .else_branch
            .as_ref()
            .and_then(|branch| branch.action.as_deref())
        {
            if !manifest.actions.iter().any(|item| item == action) {
                return Err(format!(
                    "extension `{}` command `{}` else branch references action `{}` which is not declared in its own `actions` list",
                    manifest.id, command.command, action
                ));
            }
        }
    }
    Ok(())
}

fn local_date(format: &str) -> Option<String> {
    let output = Command::new("date").arg(format).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?.trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn value_to_map(value: &Value) -> BTreeMap<String, Value> {
    value
        .as_object()
        .map(|object| {
            object
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default()
}

fn is_ignorable_id_word(word: &str) -> bool {
    matches!(
        word,
        "to" | "into"
            | "with"
            | "by"
            | "for"
            | "of"
            | "about"
            | "the"
            | "a"
            | "an"
            | "my"
            | "note"
            | "last"
            | "latest"
            | "newest"
            | "this"
            | "that"
            | "it"
            | "please"
    )
}

fn with_cancel_hint(prompt: String) -> String {
    if prompt.to_lowercase().contains("cancel") {
        prompt
    } else {
        format!("{prompt} Say \"cancel\" to stop.")
    }
}

fn is_cancel_answer(normalized: &str) -> bool {
    let answer = strip_answer_fillers(normalized.to_lowercase().as_str());
    matches!(
        answer.as_str(),
        "cancel"
            | "cancel that"
            | "cancel it"
            | "cancel this"
            | "abort"
            | "abort that"
            | "stop"
            | "stop it"
            | "quit"
            | "exit"
            | "skip"
            | "skip it"
            | "forget it"
            | "forget that"
            | "never mind"
            | "nevermind"
            | "never mind it"
            | "nevermind it"
            | "never mind that"
            | "no"
            | "nope"
            | "no thanks"
            | "leave it"
            | "don't"
            | "dont"
            | "do not"
            | "dismiss"
            | "dismiss that"
    )
}

fn unknown_command_result() -> TurnResult {
    TurnResult {
        reply: "I don't know that command yet. Open Extensions to see available commands."
            .to_string(),
        trace: None,
    }
}

fn truncate_context_line(line: &str) -> String {
    let clean = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= MAX_CONTEXT_LINE_CHARS {
        return clean;
    }
    let mut shortened: String = clean
        .chars()
        .take(MAX_CONTEXT_LINE_CHARS.saturating_sub(1))
        .collect();
    shortened.push('…');
    shortened
}

fn log_approximate_candidate(input: &str, candidate: &RuleMatch) {
    let preview: String = input.chars().take(120).collect();
    eprintln!(
        "approximate command match ({:.0}%): `{}` -> {}.{}",
        candidate.confidence * 100.0,
        preview,
        candidate.extension_id,
        candidate.action
    );
}

fn candidate_intent(candidate: &RuleMatch) -> Option<PendingIntent> {
    if candidate.action.is_empty() && candidate.reply.is_none() {
        return None;
    }
    let arguments = render_arguments(&candidate.arguments, &candidate.captures).ok()?;
    let arg_text = arguments
        .iter()
        .filter(|(_, value)| !matches!(value, Value::Null))
        .map(|(key, value)| format!("{key}={}", compact_arg_value(value)))
        .collect::<Vec<_>>()
        .join(", ");
    let command = candidate.command.replace('_', " ");
    let label = if arg_text.is_empty() {
        command
    } else {
        format!("{command} ({arg_text})")
    };
    Some(PendingIntent {
        label,
        action: candidate.action.clone(),
        arguments,
        reply: candidate.reply.clone(),
    })
}

fn compact_arg_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.chars().take(80).collect(),
        other => other.to_string().chars().take(80).collect(),
    }
}

fn parse_intent_choice(answer: &str, count: usize) -> Option<usize> {
    let lower = strip_answer_fillers(&answer.to_lowercase());
    let choice = match lower.as_str() {
        "one" | "first" | "the first" | "the first one" => Some(1),
        "two" | "second" | "the second" | "the second one" => Some(2),
        "three" | "third" | "the third" | "the third one" => Some(3),
        other => other.trim_end_matches(['.', ')']).parse::<usize>().ok(),
    }?;
    (choice >= 1 && choice <= count).then_some(choice - 1)
}

fn strip_answer_fillers(answer: &str) -> String {
    let words: Vec<&str> = answer
        .split_whitespace()
        .filter(|word| !matches!(*word, "please" | "pls" | "now" | "the"))
        .collect();
    words.join(" ")
}

fn parse_note_id_answer(answer: &str) -> Option<String> {
    let words: Vec<&str> = answer
        .split_whitespace()
        .filter(|word| !matches!(*word, "note" | "number" | "id" | "a" | "my"))
        .collect();
    if words.len() == 1 && !words[0].is_empty() && words[0].chars().all(|ch| ch.is_ascii_digit()) {
        Some(words[0].to_string())
    } else {
        None
    }
}

/// Parse one or more numeric note ids from an answer or delete target, e.g.
/// `45`, `45 and 44`, `45, 44`, `notes 45 and 44`.
fn parse_note_id_list(input: &str) -> Option<Vec<String>> {
    let mut ids = Vec::new();
    for token in input
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
    {
        let lower = token.to_lowercase();
        match lower.as_str() {
            "and" | "or" | "note" | "notes" | "number" | "id" | "ids" | "a" | "my" | "the"
            | "both" | "delete" | "remove" | "erase" | "clear" | "delay" | "please" => {}
            _ if lower.chars().all(|ch| ch.is_ascii_digit()) => {
                if !ids.contains(&lower) {
                    ids.push(lower);
                }
            }
            _ => return None,
        }
    }
    if ids.is_empty() {
        None
    } else {
        Some(ids)
    }
}

fn delete_query_from_target(target: &str) -> Option<String> {
    let lower = target.to_lowercase();
    const PREFIXES: &[&str] = &[
        "where specific phrase ",
        "where the phrase ",
        "where it says ",
        "that says ",
        "which says ",
        "containing ",
        "contains ",
        "about ",
        "with ",
        "saying ",
        "named ",
        "titled ",
        "called ",
    ];
    for prefix in PREFIXES {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return Some(rest.trim().to_string());
        }
    }
    None
}

fn note_label_of(note: &Value) -> String {
    if let Some(label) = note.get("label").and_then(Value::as_str) {
        return label.to_string();
    }
    let title = note
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("(untitled)");
    format!("\"{title}\"")
}

fn plain_words(input: &str) -> Vec<String> {
    input
        .split(|ch: char| !ch.is_alphanumeric() && ch != '\'')
        .map(|word| word.trim_matches('\'').to_lowercase())
        .filter(|word| !word.is_empty())
        .collect()
}

fn is_answer_stopword(word: &str) -> bool {
    matches!(
        word,
        "the"
            | "a"
            | "an"
            | "one"
            | "please"
            | "my"
            | "note"
            | "notes"
            | "that"
            | "this"
            | "it"
            | "of"
            | "to"
            | "for"
            | "from"
            | "on"
            | "in"
            | "with"
            | "me"
            | "do"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DuplicateChoice {
    First,
    Second,
    Third,
    Last,
}

fn duplicate_choice(words: &[String]) -> Option<DuplicateChoice> {
    if words.iter().any(|word| {
        matches!(
            word.as_str(),
            "earlier" | "older" | "oldest" | "first" | "1st"
        )
    }) {
        return Some(DuplicateChoice::First);
    }
    if words.iter().any(|word| {
        matches!(
            word.as_str(),
            "later" | "newer" | "latest" | "newest" | "last"
        )
    }) {
        return Some(DuplicateChoice::Last);
    }
    if words
        .iter()
        .any(|word| matches!(word.as_str(), "second" | "2nd"))
    {
        return Some(DuplicateChoice::Second);
    }
    if words
        .iter()
        .any(|word| matches!(word.as_str(), "third" | "3rd"))
    {
        return Some(DuplicateChoice::Third);
    }
    None
}

fn is_duplicate_word(word: &str) -> bool {
    matches!(
        word,
        "earlier"
            | "later"
            | "older"
            | "newer"
            | "oldest"
            | "newest"
            | "latest"
            | "first"
            | "second"
            | "third"
            | "last"
            | "1st"
            | "2nd"
            | "3rd"
            | "created"
    )
}

fn duplicate_choice_matches(choice: DuplicateChoice, index: usize, total: usize) -> bool {
    match choice {
        DuplicateChoice::First => index == 0,
        DuplicateChoice::Second => index == 1,
        DuplicateChoice::Third => index == 2,
        DuplicateChoice::Last => index + 1 == total,
    }
}

fn token_matches(haystack: &str, needle: &str) -> bool {
    haystack == needle
        || (haystack.len() >= 3
            && needle.len() >= 3
            && (haystack.starts_with(needle) || needle.starts_with(haystack)))
        || crate::rules::literal_similarity(haystack, needle).is_some()
}

fn note_haystack_words(note: &Value) -> Vec<String> {
    let mut text = String::new();
    for key in ["label", "title", "body", "snippet", "disambiguator"] {
        if let Some(value) = note.get(key).and_then(Value::as_str) {
            text.push(' ');
            text.push_str(value);
        }
    }
    plain_words(&text)
}

fn note_matches_answer(note: &Value, answer: &str) -> bool {
    let words = plain_words(answer);
    if words.is_empty() {
        return false;
    }
    let meaningful: Vec<String> = words
        .iter()
        .filter(|word| !is_answer_stopword(word))
        .cloned()
        .collect();
    if meaningful.is_empty() {
        return false;
    }
    let haystack = note_haystack_words(note);
    if let Some(choice) = duplicate_choice(&words) {
        if let (Some(index), Some(total)) = (
            note.get("duplicate_index").and_then(Value::as_u64),
            note.get("duplicate_total").and_then(Value::as_u64),
        ) {
            if !duplicate_choice_matches(choice, index as usize, total as usize) {
                return false;
            }
            let rest: Vec<&String> = meaningful
                .iter()
                .filter(|word| !is_duplicate_word(word))
                .collect();
            if rest.is_empty() {
                return true;
            }
            return rest
                .iter()
                .all(|needle| haystack.iter().any(|word| token_matches(word, needle)));
        }
        return false;
    }
    meaningful
        .iter()
        .all(|needle| haystack.iter().any(|word| token_matches(word, needle)))
}

fn format_note_choices(notes: &[Value]) -> String {
    notes
        .iter()
        .take(5)
        .map(note_label_of)
        .collect::<Vec<_>>()
        .join("; ")
}

fn format_note_search_choices(notes: &[Value]) -> String {
    notes
        .iter()
        .take(5)
        .map(|note| {
            let label = note_label_of(note);
            let title = note.get("title").and_then(Value::as_str).unwrap_or("");
            let snippet = note.get("snippet").and_then(Value::as_str).unwrap_or("");
            if snippet.is_empty() || snippet == title {
                label
            } else {
                format!("{label} ({snippet})")
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn timer_matches(timer: &Value, answer: &str) -> bool {
    let mut answer = answer.trim().to_lowercase();
    for prefix in ["for ", "in ", "about "] {
        if let Some(rest) = answer.strip_prefix(prefix) {
            answer = rest.trim().to_string();
            break;
        }
    }
    if answer.is_empty() {
        return false;
    }
    let id = timer
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    if id == answer || (!id.is_empty() && answer == format!("timer {id}")) {
        return true;
    }
    if !id.is_empty()
        && answer.chars().all(|ch| ch.is_ascii_digit())
        && id
            .chars()
            .filter(|ch| ch.is_ascii_digit())
            .collect::<String>()
            == answer
    {
        return true;
    }
    let title = timer
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let label = timer
        .get("label")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| timer_label(timer))
        .to_lowercase();
    if label == answer || label.contains(&answer) {
        return true;
    }
    if !title.is_empty() && (title == answer || title.contains(&answer)) {
        return true;
    }
    let answer_words = plain_words(&answer);
    let meaningful: Vec<&String> = answer_words
        .iter()
        .filter(|word| !is_answer_stopword(word) && !is_duplicate_word(word))
        .collect();
    if !meaningful.is_empty() {
        let label_words = plain_words(&label);
        if meaningful
            .iter()
            .all(|needle| label_words.iter().any(|word| token_matches(word, needle)))
        {
            return true;
        }
    }
    let answer_clean = strip_answer_fillers(&answer);
    if let Some(seconds) = parse_duration_text(&answer_clean) {
        if seconds == timer_duration_seconds(timer)
            || timer
                .get("initial_duration_seconds")
                .and_then(Value::as_u64)
                == Some(seconds)
        {
            return true;
        }
    }
    if let Some(alarm_seconds) = timer.get("alarm_time_seconds").and_then(Value::as_u64) {
        if alarm_time_matches(alarm_seconds, &answer) {
            return true;
        }
    }
    false
}

fn alarm_time_matches(alarm_seconds: u64, answer: &str) -> bool {
    let clock = format_clock_time_seconds(alarm_seconds).to_lowercase();
    if answer.contains(&clock) {
        return true;
    }
    let mut tokens: Vec<String> = plain_words(answer)
        .into_iter()
        .filter(|word| {
            !matches!(
                word.as_str(),
                "at" | "the"
                    | "a"
                    | "an"
                    | "o"
                    | "clock"
                    | "oclock"
                    | "wake"
                    | "up"
                    | "alarm"
                    | "timer"
                    | "created"
                    | "earlier"
                    | "later"
                    | "it"
                    | "is"
                    | "for"
                    | "on"
                    | "my"
                    | "please"
            )
        })
        .collect();
    if tokens.len() > 1 && tokens.last().map(String::as_str) == Some("one") {
        tokens.pop();
    }
    if tokens.is_empty() {
        return false;
    }
    let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let Some((hour, minute, period)) = datetime::parse_clock_tokens(&refs) else {
        return false;
    };
    let target = u64::from(hour) * 3600 + u64::from(minute) * 60;
    let candidates: Vec<u32> = match period {
        Some("am") => {
            if hour == 12 {
                vec![0]
            } else {
                vec![hour]
            }
        }
        Some("pm") => {
            if hour == 12 {
                vec![12]
            } else if hour < 12 {
                vec![hour + 12]
            } else {
                vec![hour]
            }
        }
        Some("night") => {
            if hour == 12 {
                vec![0]
            } else if hour < 12 {
                vec![hour + 12]
            } else {
                vec![hour]
            }
        }
        _ => {
            if hour == 0 {
                vec![0]
            } else if hour == 12 {
                vec![12, 0]
            } else if hour > 12 {
                vec![hour]
            } else {
                vec![hour, hour + 12]
            }
        }
    };
    candidates.into_iter().any(|candidate_hour| {
        u64::from(candidate_hour) * 3600 + u64::from(minute) * 60 == target
            && target == alarm_seconds
    })
}

fn filter_timers_by_order(matches: Vec<Value>, answer: &str) -> Vec<Value> {
    if matches.len() <= 1 {
        return matches;
    }
    let words = plain_words(answer);
    let Some(choice) = duplicate_choice(&words) else {
        return matches;
    };
    let index = match choice {
        DuplicateChoice::First => 0,
        DuplicateChoice::Second => 1,
        DuplicateChoice::Third => 2,
        DuplicateChoice::Last => matches.len() - 1,
    };
    if index < matches.len() {
        vec![matches[index].clone()]
    } else {
        matches
    }
}

fn format_timer_choices(timers: &[Value]) -> String {
    let fallback_labels = timer_labels(timers);
    timers
        .iter()
        .enumerate()
        .map(|(index, timer)| {
            timer
                .get("label")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    fallback_labels
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| timer_label(timer))
                })
        })
        .collect::<Vec<_>>()
        .join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn test_runtime(dir: &Path) -> ExtensionRuntime {
        let timers = Arc::new(Mutex::new(TimerStore::new()));
        let notes = Arc::new(Mutex::new(
            NotesStore::open(dir.join("notes.sqlite")).unwrap(),
        ));
        ExtensionRuntime::load(timers, notes, &dir.join("extensions"))
    }

    type FakeHandler = Box<dyn FnMut(&str) -> Result<Option<String>, String> + Send>;

    struct FakeCanonicalizer {
        calls: Arc<Mutex<Vec<CanonicalizeRequest>>>,
        handler: FakeHandler,
    }

    impl Canonicalizer for FakeCanonicalizer {
        fn canonicalize(
            &mut self,
            request: &CanonicalizeRequest,
        ) -> Result<Option<String>, String> {
            self.calls.lock().unwrap().push(request.clone());
            (self.handler)(&request.input)
        }
    }

    fn install_fake_canonicalizer(
        runtime: &mut ExtensionRuntime,
        handler: impl FnMut(&str) -> Result<Option<String>, String> + Send + 'static,
    ) -> Arc<Mutex<Vec<CanonicalizeRequest>>> {
        let calls = Arc::new(Mutex::new(Vec::new()));
        runtime.set_canonicalizer(Box::new(FakeCanonicalizer {
            calls: calls.clone(),
            handler: Box::new(handler),
        }));
        calls
    }

    #[test]
    fn clear_conversation_context_resets_pending_and_recent_state() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime.handle_text("write a note to buy milk").unwrap();
        assert!(runtime.recent_note_id.is_some());
        assert!(runtime.last_edited_note_id.is_some());
        assert!(!runtime.recent_context.is_empty());
        runtime.pending = Some(PendingClarification {
            action: "timers_create".into(),
            arguments: BTreeMap::new(),
            reply: None,
            missing: PendingMissing::Duration,
            prompt: "How long?".into(),
            intents: Vec::new(),
        });
        runtime.clear_conversation_context();
        assert!(runtime.pending.is_none());
        assert!(runtime.recent_note_id.is_none());
        assert!(runtime.last_edited_note_id.is_none());
        assert!(runtime.recent_context.is_empty());
    }

    #[test]
    fn builtin_rules_create_and_read_notes() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let created = runtime
            .handle_text("write a note to buy the bread in the shop.")
            .unwrap();
        assert_eq!(
            created.reply,
            "Note created: \"buy the bread in the shop\"."
        );
        let result = runtime.handle_text("read last note").unwrap();
        assert_eq!(result.reply, "buy the bread in the shop");
        let second = runtime
            .handle_text("write a note to buy the bread and chips")
            .unwrap();
        assert_eq!(second.reply, "Note created: \"buy the bread and chips\".");
        let latest = runtime.handle_text("read last note").unwrap();
        assert_eq!(latest.reply, "buy the bread and chips");
    }

    #[test]
    fn builtin_rules_timers_and_time() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let timer = runtime.handle_text("set a timer for 5 seconds.").unwrap();
        assert_eq!(timer.reply, "Timer set for 5 seconds.");
        let named = runtime
            .handle_text("start a timer for 10 minutes to boil water")
            .unwrap();
        assert_eq!(named.reply, "Timer set: \"boil water\" (10 minutes).");
        let time = runtime.handle_text("what time is it?").unwrap();
        assert!(time.reply.starts_with("It is "));
        let delete = runtime.handle_text("delete the last note").unwrap();
        assert!(delete.reply.contains("no notes"), "{}", delete.reply);
    }

    #[test]
    fn builtin_rules_delete_notes_with_context_and_confirmation() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime
            .handle_text("write a note to buy the bread")
            .unwrap();
        runtime.handle_text("write a note to buy the milk").unwrap();
        // Recent note after creation is id 2; cancel keeps it.
        let ask = runtime.handle_text("delete this note").unwrap();
        assert!(
            ask.reply.contains("Delete note \"buy the milk\""),
            "{ask:?}"
        );
        assert!(ask.reply.contains("yes to confirm"), "{ask:?}");
        assert!(ask.trace.is_none());
        assert_eq!(runtime.handle_text("no").unwrap().reply, "Okay, cancelled.");
        assert!(runtime
            .handle_text("read note 2")
            .unwrap()
            .reply
            .contains("milk"));

        // "Delay this note." (ASR for delete) uses the current note context.
        let read_old = runtime.handle_text("read note 1").unwrap();
        assert!(read_old.reply.contains("bread"));
        let ask = runtime.handle_text("Delay this note.").unwrap();
        assert!(
            ask.reply.contains("Delete note \"buy the bread\""),
            "{ask:?}"
        );
        let deleted = runtime.handle_text("yes").unwrap();
        assert_eq!(deleted.reply, "Note \"buy the bread\" deleted.");
        let list = runtime.handle_text("notes").unwrap();
        assert!(list.reply.contains("\"buy the milk\""), "{list:?}");
        assert!(!list.reply.contains("\"buy the bread\""), "{list:?}");

        // Last edited note tracks the most recent create/append even after reading another.
        runtime
            .handle_text("write a note to buy the bread again")
            .unwrap();
        // Id 3 is newest/last edited; read id 2 to change recent (not last-edited).
        runtime.handle_text("read note 2").unwrap();
        let ask = runtime.handle_text("delete last edited note").unwrap();
        assert!(
            ask.reply.contains("Delete note \"buy the bread again\""),
            "{ask:?}"
        );
        let deleted = runtime.handle_text("confirm").unwrap();
        assert_eq!(deleted.reply, "Note \"buy the bread again\" deleted.");
        let list = runtime.handle_text("notes").unwrap();
        assert!(list.reply.contains("\"buy the milk\""), "{list:?}");
        assert!(!list.reply.contains("\"buy the bread again\""), "{list:?}");

        // Phrase-based deletion confirms and deletes the matching note only.
        let ask = runtime.handle_text("delete note containing milk").unwrap();
        assert!(
            ask.reply.contains("Delete note \"buy the milk\""),
            "{ask:?}"
        );
        let deleted = runtime.handle_text("yes").unwrap();
        assert_eq!(deleted.reply, "Note \"buy the milk\" deleted.");
        assert!(runtime
            .handle_text("notes")
            .unwrap()
            .reply
            .contains("No notes"));
    }

    #[test]
    fn builtin_rules_delete_ambiguous_phrase_and_missing_context() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime.handle_text("write a note to buy bread").unwrap();
        runtime.handle_text("write a note to buy butter").unwrap();
        let ask = runtime.handle_text("delete note containing buy").unwrap();
        assert!(ask.reply.contains("found several notes"), "{ask:?}");
        let ask = runtime.handle_text("bread").unwrap();
        assert!(ask.reply.contains("Delete note \"buy bread\""), "{ask:?}");
        let deleted = runtime.handle_text("yes").unwrap();
        assert_eq!(deleted.reply, "Note \"buy bread\" deleted.");
        let list = runtime.handle_text("notes").unwrap();
        assert!(list.reply.contains("butter"), "{list:?}");
        assert!(!list.reply.contains("buy bread"), "{list:?}");

        // Fresh runtime has no context yet: asks which note, then confirms.
        let dir2 = tempdir().unwrap();
        let mut fresh = test_runtime(dir2.path());
        fresh.handle_text("write a note to call mom").unwrap();
        let mut other = test_runtime(dir2.path());
        let ask = other.handle_text("delete this note").unwrap();
        assert!(ask.reply.contains("no current note"), "{ask:?}");
        let ask = other.handle_text("delete note containing xyz").unwrap();
        assert!(ask.reply.contains("couldn't find a note"), "{ask:?}");
    }

    #[test]
    fn builtin_wasm_packages_are_seeded_and_can_be_deleted() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        for id in ["timers", "alarms", "notes", "time"] {
            let summary = runtime
                .summaries()
                .into_iter()
                .find(|item| item.id == id)
                .unwrap_or_else(|| panic!("{id} loaded as built-in extension"));
            assert_eq!(summary.runtime, "wasm");
            assert!(summary.error.is_none(), "{:?}", summary.error);
            assert!(!summary.commands.is_empty());
            assert!(!summary.actions.is_empty());
            let package = dir.path().join("extensions").join(id);
            assert!(package.join("extension.toml").is_file());
            assert!(package.join("extension.wasm").is_file());
            assert!(!package.join("commands.en.toml").exists());
        }
        runtime.remove_extension("time").unwrap();
        assert!(!dir.path().join("extensions/time").exists());
        let missing = runtime.handle_text("what time is it?").unwrap();
        assert!(
            !missing.reply.starts_with("It is ") && !missing.reply.contains("failed"),
            "{missing:?}"
        );
        let notes = runtime.handle_text("notes").unwrap();
        assert!(!notes.reply.contains("don't know"));
        let reloaded = test_runtime(dir.path());
        assert!(!reloaded.summaries().iter().any(|item| item.id == "time"));
        assert!(reloaded.summaries().iter().any(|item| item.id == "notes"));
        assert!(reloaded.summaries().iter().any(|item| item.id == "timers"));
        assert!(reloaded.summaries().iter().any(|item| item.id == "alarms"));
        assert!(!dir.path().join("extensions/time").exists());
    }

    #[test]
    fn release96_in_memory_marker_restores_builtin_packages_without_deleting() {
        let dir = tempdir().unwrap();
        let extensions = dir.path().join("extensions");
        fs::create_dir_all(&extensions).unwrap();
        fs::write(
            extensions.join(".builtin-extensions.seeded"),
            "builtin-in-memory-1",
        )
        .unwrap();
        fs::write(extensions.join(".deleted-builtins"), "").unwrap();
        seed_builtin_extensions(&extensions);
        for id in ["notes", "time", "timers", "alarms"] {
            assert!(extensions.join(id).join("extension.toml").is_file());
            assert!(extensions.join(id).join("extension.wasm").is_file());
        }
        assert_eq!(
            fs::read_to_string(extensions.join(".deleted-builtins")).unwrap(),
            ""
        );
        assert_eq!(
            fs::read_to_string(extensions.join(".builtin-extensions.seeded")).unwrap(),
            "builtin-wasm-9"
        );
    }

    #[test]
    fn installs_and_removes_extension_from_directory() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/wasm-extension-example/package");
        let id = runtime
            .install_source(source.to_str().unwrap(), &dir.path().join("tmp"))
            .unwrap();
        assert_eq!(id, "hello-example");
        assert!(runtime
            .summaries()
            .iter()
            .any(|item| item.id == "hello-example"));
        assert_eq!(
            runtime.handle_text("greet Bob").unwrap().reply,
            "Hello, Bob!"
        );
        runtime.remove_extension("hello-example").unwrap();
        assert!(!runtime
            .summaries()
            .iter()
            .any(|item| item.id == "hello-example"));
        assert!(runtime
            .handle_text("greet Bob")
            .unwrap()
            .reply
            .contains("don't know"));
    }

    #[test]
    fn installs_extension_from_zip_archive() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let archive = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/wasm-extension-example/hello-example.zip");
        let id = runtime
            .install_source(archive.to_str().unwrap(), &dir.path().join("tmp"))
            .unwrap();
        assert_eq!(id, "hello-example");
        assert_eq!(
            runtime.handle_text("say hello to Ana").unwrap().reply,
            "Hello, Ana!"
        );
    }

    #[test]
    fn loads_external_wsm_extension_and_rules() {
        let dir = tempdir().unwrap();
        let ext_root = dir.path().join("extensions");
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/wasm-extension-example/package");
        let target = ext_root.join("hello-example");
        fs::create_dir_all(&target).unwrap();
        for name in ["extension.toml", "extension.wasm"] {
            fs::copy(source.join(name), target.join(name)).unwrap();
        }
        let mut runtime = test_runtime(dir.path());
        let summary = runtime
            .summaries()
            .into_iter()
            .find(|item| item.id == "hello-example")
            .expect("example extension loaded");
        assert!(summary.error.is_none(), "{:?}", summary.error);
        let result = runtime.handle_text("say hello to Alice").unwrap();
        assert_eq!(result.reply, "Hello, Alice!");
        let result = runtime.handle_text("hello").unwrap();
        assert_eq!(result.reply, "Hello, world!");
    }

    #[test]
    fn builtin_rules_append_and_extend_notes_with_typos() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let created = runtime.handle_text("write a note to buy bread").unwrap();
        assert_eq!(created.reply, "Note created: \"buy bread\".");

        let appended = runtime.handle_text("add milk to the last note").unwrap();
        assert!(
            appended.reply.contains("Note \"buy bread\" updated."),
            "{appended:?}"
        );
        let read = runtime.handle_text("read my last note").unwrap();
        assert_eq!(read.reply, "buy bread\nmilk");

        let extended = runtime
            .handle_text("extend an last node with butter")
            .unwrap();
        assert!(
            extended.reply.contains("Note \"buy bread\" updated."),
            "{extended:?}"
        );
        let body = runtime.handle_text("read last node").unwrap().reply;
        assert!(body.contains("butter"), "{body}");

        let by_id = runtime.handle_text("add eggs to note 1").unwrap();
        assert!(
            by_id.reply.contains("Note \"buy bread\" updated."),
            "{by_id:?}"
        );
        let extended_by_id = runtime.handle_text("extend note 1 with cheese").unwrap();
        assert!(
            extended_by_id.reply.contains("Note \"buy bread\" updated."),
            "{extended_by_id:?}"
        );
        let final_body = runtime.handle_text("read note 1").unwrap().reply;
        assert!(final_body.contains("cheese"), "{final_body}");

        let searched = runtime.handle_text("search notes for bread").unwrap();
        assert!(searched.reply.contains("buy bread"), "{searched:?}");
        let found = runtime.handle_text("find note cheese").unwrap();
        assert!(found.reply.contains("buy bread"), "{found:?}");

        let line = runtime
            .handle_text("add a line to the last note: mustard")
            .unwrap();
        assert!(
            line.reply.contains("Note \"buy bread\" updated."),
            "{line:?}"
        );
        let body = runtime.handle_text("read last note").unwrap().reply;
        assert!(body.contains("mustard"), "{body}");
    }

    #[test]
    fn legacy_seeded_builtin_dirs_migrate_to_wasm_packages_and_removed_stay_deleted() {
        let dir = tempdir().unwrap();
        let extensions = dir.path().join("extensions");
        fs::create_dir_all(extensions.join("notes")).unwrap();
        fs::write(extensions.join("notes/extension.toml"), "old").unwrap();
        fs::write(extensions.join("notes/commands.en.toml"), "old").unwrap();
        fs::write(
            extensions.join(".builtin-extensions.seeded"),
            "builtin-rules-17",
        )
        .unwrap();
        seed_builtin_extensions(&extensions);
        assert!(extensions.join("notes/extension.wasm").is_file());
        assert!(!extensions.join("notes/commands.en.toml").exists());
        assert!(!extensions.join("time").exists());
        assert!(!extensions.join("timers").exists());
        assert!(!extensions.join("alarms").exists());
        assert_eq!(
            fs::read_to_string(extensions.join(".deleted-builtins")).unwrap(),
            "alarms\ntime\ntimers\n"
        );
        let runtime = test_runtime(dir.path());
        let ids: Vec<String> = runtime
            .summaries()
            .into_iter()
            .map(|item| item.id)
            .collect();
        assert_eq!(ids, vec!["notes".to_string()]);
    }

    #[test]
    fn clarification_when_note_id_is_missing_or_invalid() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime
            .handle_text("write a note to buy the bread")
            .unwrap();
        runtime.handle_text("write a note to buy the milk").unwrap();

        // Previously matched id="to" and leaked a technical tool error.
        let asked = runtime
            .handle_text("Append the note to create application.")
            .unwrap();
        assert!(asked.reply.contains("Which note do you mean?"), "{asked:?}");
        assert!(!asked.reply.contains("failed"), "{asked:?}");
        assert!(!asked.reply.contains("Hint:"), "{asked:?}");
        assert!(asked.reply.contains("\"buy the bread\""), "{asked:?}");
        assert!(asked.reply.contains("\"buy the milk\""), "{asked:?}");
        assert!(asked.trace.is_none());

        // Answer by a unique phrase from the note body.
        let resolved = runtime.handle_text("bread").unwrap();
        assert!(
            resolved.reply.contains("Note \"buy the bread\" updated."),
            "{resolved:?}"
        );
        let body = runtime.handle_text("read note 1").unwrap().reply;
        assert!(body.starts_with("buy the bread"), "{body}");
        assert!(body.contains("create application"), "{body}");

        // Answer "last note" resolves to the latest note (id 2).
        let asked = runtime
            .handle_text("append the note to take the keys.")
            .unwrap();
        assert!(asked.reply.contains("Which note do you mean?"));
        let resolved = runtime.handle_text("last note").unwrap();
        assert!(
            resolved.reply.contains("Note \"buy the milk\" updated."),
            "{resolved:?}"
        );

        // "with the ..." strips the leading article from the pending append body.
        let asked = runtime
            .handle_text("append the note with the pick up the keys.")
            .unwrap();
        assert!(asked.reply.contains("Which note do you mean?"), "{asked:?}");
        let resolved = runtime.handle_text("2").unwrap();
        assert!(
            resolved.reply.contains("Note \"buy the milk\" updated."),
            "{resolved:?}"
        );
        let body = runtime.handle_text("read note 2").unwrap().reply;
        assert!(body.ends_with("pick up the keys"), "{body}");

        // Ambiguous phrase asks again; numeric id finishes it.
        let asked = runtime.handle_text("append the note to call mom").unwrap();
        assert!(asked.reply.contains("Which note do you mean?"));
        let several = runtime.handle_text("buy").unwrap();
        assert!(
            several.reply.contains("found several matching notes"),
            "{several:?}"
        );
        let resolved = runtime.handle_text("2").unwrap();
        assert!(
            resolved.reply.contains("Note \"buy the milk\" updated."),
            "{resolved:?}"
        );

        // Cancellation and switching to a new command clear pending context.
        let asked = runtime
            .handle_text("append the note to water plants")
            .unwrap();
        assert!(asked.reply.contains("Which note do you mean?"));
        assert_eq!(
            runtime.handle_text("cancel").unwrap().reply,
            "Okay, cancelled."
        );
        let asked = runtime
            .handle_text("append the note to water plants")
            .unwrap();
        assert!(asked.reply.contains("Which note do you mean?"));
        let time = runtime.handle_text("what time is it?").unwrap();
        assert!(time.reply.starts_with("It is "), "{time:?}");
        assert!(runtime
            .handle_text("what time is it?")
            .unwrap()
            .reply
            .starts_with("It is "));
    }

    #[test]
    fn append_delete_note_by_title_and_pending_suggestion_recovery() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime.handle_text("create a to do list").unwrap();
        let timer = runtime
            .handle_text("set timer to drink the tea for 4 minutes.")
            .unwrap();
        assert_eq!(timer.reply, "Timer set: \"drink the tea\" (4 minutes).");

        let suggestions = runtime
            .handle_text("Great timer to drink the tea for 4 minutes.")
            .unwrap();
        assert!(
            suggestions.reply.contains("Did you mean one of these"),
            "{suggestions:?}"
        );
        // A new command must abandon a stale numbered-suggestion prompt.
        let appended = runtime
            .handle_text("Add into to-do list to buy the bread.")
            .unwrap();
        assert_eq!(appended.reply, "Note \"To-do list\" updated.");
        assert_eq!(
            runtime.handle_text("read last note").unwrap().reply,
            "To-do list\nbuy the bread"
        );

        let appended = runtime
            .handle_text("Append to do list to buy milk.")
            .unwrap();
        assert_eq!(appended.reply, "Note \"To-do list\" updated.");
        assert_eq!(
            runtime.handle_text("read last note").unwrap().reply,
            "To-do list\nbuy the bread\nbuy milk"
        );

        let confirm = runtime.handle_text("delete to do list.").unwrap();
        assert_eq!(
            confirm.reply,
            "Delete note \"To-do list\"? Say yes to confirm or no to cancel."
        );
        let deleted = runtime.handle_text("yes").unwrap();
        assert_eq!(deleted.reply, "Note \"To-do list\" deleted.");
    }

    #[test]
    fn clarification_for_timer_and_leading_to_stripped_from_append_body() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime
            .handle_text("write a note to buy the bread")
            .unwrap();
        let appended = runtime
            .handle_text("append last note to buy the milk")
            .unwrap();
        assert!(
            appended.reply.contains("Note \"buy the bread\" updated."),
            "{appended:?}"
        );
        let body = runtime.handle_text("read note 1").unwrap().reply;
        assert!(body.contains("buy the milk"), "{body}");
        assert!(!body.contains("to buy the milk"), "{body}");

        runtime
            .handle_text("start a timer for 5 minutes to tea")
            .unwrap();
        let asked = runtime.handle_text("cancel timer to").unwrap();
        assert!(
            asked.reply.contains("Which timer do you mean?"),
            "{asked:?}"
        );
        assert!(asked.reply.contains("\"tea\" (5 minutes)"), "{asked:?}");
        assert!(!asked.reply.contains("t1"), "{asked:?}");
        assert!(!asked.reply.contains("300 s"), "{asked:?}");
        let cancelled = runtime.handle_text("tea").unwrap();
        assert!(
            cancelled
                .reply
                .contains("Timer cancelled: \"tea\" (5 minutes)."),
            "{cancelled:?}"
        );
        let asked = runtime.handle_text("show timer to").unwrap();
        assert!(
            asked.reply.contains("There are no active timers."),
            "{asked:?}"
        );
    }

    #[test]
    fn builtin_rules_relative_dates_times_and_wakeup() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        for (query, expected_prefix) in [
            ("what date will be tomorrow?", "Tomorrow is 20"),
            ("what date was yesterday?", "Yesterday was 20"),
            ("what date is in a week?", "It is 20"),
            ("what date is after a week?", "It is 20"),
            ("what date is in a month?", "It is 20"),
            ("what date is in a few months?", "It is 20"),
            ("what date is in 2 years?", "It is 20"),
            ("what date is a week ago?", "It is 20"),
            ("what time will it be in 2 hours?", "It is "),
            ("what time was it 30 minutes ago?", "It is "),
        ] {
            let answer = runtime.handle_text(query).unwrap();
            assert!(
                answer.reply.starts_with(expected_prefix),
                "{query} -> {answer:?}"
            );
        }
        let bad = runtime.handle_text("what date is banana banana").unwrap();
        assert!(
            bad.reply.contains("couldn't understand that date"),
            "{bad:?}"
        );

        for query in [
            "wake me up in 40 minutes",
            "wake me up after an hour",
            "wake me up after hour minutes",
            "wake me up in an hour and 40 minutes",
            "wake me up in 6 am",
            "wake me up in 6 pm",
            "wake me up 6 in morning",
            "wake me up 6 in evening",
            "wake me up at 6 in the evening",
            "set alarm for 6 am",
        ] {
            let answer = runtime.handle_text(query).unwrap();
            assert!(
                answer.reply.starts_with("Wake-up alarm set "),
                "{query} -> {answer:?}"
            );
        }
        let first = runtime.handle_text("wake me up in 40 minutes").unwrap();
        assert!(first.reply.contains("40 minutes"), "{first:?}");
        let clock_alarm = runtime.handle_text("wake me up at 6 am").unwrap();
        assert!(clock_alarm.reply.contains("for 06:00"), "{clock_alarm:?}");
        let bad_wake = runtime.handle_text("wake me up at banana").unwrap();
        assert!(
            bad_wake
                .reply
                .contains("couldn't understand that wake-up time"),
            "{bad_wake:?}"
        );
    }

    #[test]
    fn invalid_rules_template_is_rejected_by_checker_and_loader() {
        let source = json!({
            "locale": "en",
            "commands": [{
                "name": "bad",
                "action": "notes_list",
                "patterns": ["@missing word"]
            }]
        })
        .to_string();
        let error = check_rules_source(&source).unwrap_err();
        assert!(
            error.contains("unknown macro or lexicon `@missing`"),
            "{error}"
        );

        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let bad_wasm = dir.path().join("bad-wasm");
        fs::create_dir_all(&bad_wasm).unwrap();
        fs::write(
            bad_wasm.join("extension.toml"),
            "id = \"bad-wasm\"\nname = \"Bad WAsm\"\nversion = \"0.1.0\"\nruntime = \"wasm\"\nentry = \"extension.wasm\"\nactions = [\"hello_greet\"]\n",
        )
        .unwrap();
        fs::write(bad_wasm.join("extension.wasm"), b"not wasm").unwrap();
        let error = runtime
            .install_source(bad_wasm.to_str().unwrap(), &dir.path().join("tmp"))
            .unwrap_err();
        assert!(error.contains("could not load `extension.wasm`"), "{error}");
        assert!(runtime
            .summaries()
            .iter()
            .all(|summary| summary.id != "bad-wasm"));
    }

    #[test]
    fn external_extensions_must_own_wasm_and_actions() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let example = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/wasm-extension-example/package");
        let temp = dir.path().join("tmp");

        let rules_only = dir.path().join("rules-only");
        fs::create_dir_all(&rules_only).unwrap();
        fs::write(
            rules_only.join("extension.toml"),
            "id = \"rules-only\"\nname = \"Rules Only\"\nversion = \"0.1.0\"\nruntime = \"rules\"\n",
        )
        .unwrap();
        let error = runtime
            .install_source(rules_only.to_str().unwrap(), &temp)
            .unwrap_err();
        assert!(
            error.contains("must declare `runtime = \"wasm\"`"),
            "{error}"
        );

        let reserved = dir.path().join("spoof-notes");
        fs::create_dir_all(&reserved).unwrap();
        fs::copy(
            example.join("extension.wasm"),
            reserved.join("extension.wasm"),
        )
        .unwrap();
        fs::write(
            reserved.join("extension.toml"),
            "id = \"notes\"\nname = \"Fake Notes\"\nversion = \"0.1.0\"\nruntime = \"wasm\"\nentry = \"extension.wasm\"\nactions = [\"hello_greet\"]\n",
        )
        .unwrap();
        let error = runtime
            .install_source(reserved.to_str().unwrap(), &temp)
            .unwrap_err();
        assert!(
            error.contains("reserved for the bundled built-in"),
            "{error}"
        );

        let steal = dir.path().join("steal-action");
        fs::create_dir_all(&steal).unwrap();
        fs::copy(example.join("extension.wasm"), steal.join("extension.wasm")).unwrap();
        fs::write(
            steal.join("extension.toml"),
            "id = \"steal-action\"\nname = \"Steal\"\nversion = \"0.1.0\"\nruntime = \"wasm\"\nentry = \"extension.wasm\"\nactions = [\"notes_list\"]\n",
        )
        .unwrap();
        let error = runtime
            .install_source(steal.to_str().unwrap(), &temp)
            .unwrap_err();
        assert!(
            error.contains("already provided by another extension (`notes`)"),
            "{error}"
        );

        let undeclared = dir.path().join("undeclared-action");
        fs::create_dir_all(&undeclared).unwrap();
        fs::copy(
            example.join("extension.wasm"),
            undeclared.join("extension.wasm"),
        )
        .unwrap();
        fs::write(
            undeclared.join("extension.toml"),
            "id = \"undeclared-action\"\nname = \"Undeclared\"\nversion = \"0.1.0\"\nruntime = \"wasm\"\nentry = \"extension.wasm\"\nactions = [\"other_action\"]\n",
        )
        .unwrap();
        let error = runtime
            .install_source(undeclared.to_str().unwrap(), &temp)
            .unwrap_err();
        assert!(
            error.contains("not declared in its own `actions` list"),
            "{error}"
        );

        assert!(runtime.summaries().iter().all(|summary| {
            !matches!(
                summary.id.as_str(),
                "rules-only" | "spoof-notes" | "steal-action" | "undeclared-action"
            )
        }));
    }

    #[test]
    fn builtin_rules_latest_history_cases() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        for query in [
            "What is the day tomorrow?",
            "Which day is tomorrow?",
            "Which date is tomorrow?",
            "What is the date tomorrow?",
        ] {
            let answer = runtime.handle_text(query).unwrap();
            assert!(
                answer.reply.starts_with("Tomorrow is 20"),
                "{query} -> {answer:?}"
            );
        }

        let todo = runtime.handle_text("created to do list.").unwrap();
        assert_eq!(todo.reply, "Note created: \"To-do list\".");
        let body = runtime.handle_text("read last note").unwrap().reply;
        assert_eq!(body, "To-do list");

        let created = runtime
            .handle_text("add note to write the article.")
            .unwrap();
        assert!(created.reply.starts_with("Note created: "), "{created:?}");
        assert_eq!(
            runtime.handle_text("read last note").unwrap().reply,
            "write the article"
        );
        let created2 = runtime
            .handle_text("Add note to write in the article.")
            .unwrap();
        assert!(created2.reply.starts_with("Note created: "), "{created2:?}");
        assert_eq!(
            runtime.handle_text("read last note").unwrap().reply,
            "write in the article"
        );

        let verbose_note = runtime
            .handle_text("Create a new note, and write there to buy the groceries.")
            .unwrap();
        assert!(
            verbose_note.reply.starts_with("Note created: "),
            "{verbose_note:?}"
        );
        assert_eq!(
            runtime.handle_text("read last note").unwrap().reply,
            "buy the groceries"
        );
        let new_note = runtime
            .handle_text("Create a new note to buy the groceries.")
            .unwrap();
        assert!(new_note.reply.starts_with("Note created: "), "{new_note:?}");
        assert_eq!(
            runtime.handle_text("read last note").unwrap().reply,
            "buy the groceries"
        );
        let in_it = runtime
            .handle_text("Create a new note and write in it call mom")
            .unwrap();
        assert!(in_it.reply.starts_with("Note created: "), "{in_it:?}");
        assert_eq!(
            runtime.handle_text("read last note").unwrap().reply,
            "call mom"
        );

        let old_asr = runtime
            .handle_text("right to buy the bread and the store.")
            .unwrap();
        assert!(old_asr.reply.starts_with("Note created: "), "{old_asr:?}");
        assert_eq!(
            runtime.handle_text("read last note").unwrap().reply,
            "buy the bread and the store"
        );

        // Numeric-id append still works and now requires actual digits.
        let dir2 = tempdir().unwrap();
        let mut runtime2 = test_runtime(dir2.path());
        runtime2
            .handle_text("add note to write the article")
            .unwrap();
        let appended = runtime2.handle_text("add note 1 to buy milk").unwrap();
        assert_eq!(appended.reply, "Note \"write the article\" updated.");
        assert_eq!(
            runtime2.handle_text("read note 1").unwrap().reply,
            "write the article\nbuy milk"
        );

        // Pending append clarification accepts "New one." by creating a new note.
        let asked = runtime2
            .handle_text("append the note with call mom")
            .unwrap();
        assert!(asked.reply.contains("Which note do you mean?"), "{asked:?}");
        let created = runtime2.handle_text("New one.").unwrap();
        assert!(created.reply.starts_with("Note created: "), "{created:?}");
        assert_eq!(
            runtime2.handle_text("read last note").unwrap().reply,
            "call mom"
        );
    }

    #[test]
    fn clarification_prompts_offer_cancel_and_accept_cancel_variants() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime.handle_text("write a note to keep this").unwrap();

        for (command, cancel_answer) in [
            ("append the note with call mom", "cancel."),
            ("append the note with call mom", "never mind."),
            ("show note to", "stop it"),
        ] {
            let asked = runtime.handle_text(command).unwrap();
            assert!(asked.reply.contains("Say \"cancel\" to stop."), "{asked:?}");
            let cancelled = runtime.handle_text(cancel_answer).unwrap();
            assert_eq!(cancelled.reply, "Okay, cancelled.");
            // Pending was cleared: next normal command works.
            assert!(runtime
                .handle_text("read last note")
                .unwrap()
                .reply
                .contains("keep this"));
        }

        runtime
            .handle_text("start a timer for 5 minutes to tea")
            .unwrap();
        let asked = runtime.handle_text("cancel timer to").unwrap();
        assert!(
            asked.reply.contains("Which timer do you mean?"),
            "{asked:?}"
        );
        assert!(asked.reply.contains("Say \"cancel\" to stop."), "{asked:?}");
        assert_eq!(
            runtime.handle_text("forget it.").unwrap().reply,
            "Okay, cancelled."
        );
        assert!(runtime.handle_text("timers").unwrap().reply.contains("tea"));

        let asked = runtime.handle_text("delete this note").unwrap();
        assert!(
            asked.reply.contains("Delete note \"keep this\""),
            "{asked:?}"
        );
        assert!(asked.reply.contains("cancel"), "{asked:?}");
        assert_eq!(
            runtime.handle_text("cancel it.").unwrap().reply,
            "Okay, cancelled."
        );
        assert!(runtime
            .handle_text("read note 1")
            .unwrap()
            .reply
            .contains("keep this"));
    }

    #[test]
    fn builtin_rules_latest_usage_attempt_cases() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let created = runtime
            .handle_text("Create a note and write that to buy groceries.")
            .unwrap();
        assert!(created.reply.starts_with("Note created"), "{created:?}");
        assert_eq!(
            runtime.handle_text("read last note").unwrap().reply,
            "buy groceries"
        );

        let asked = runtime
            .handle_text("append the note and write a 2-by bicycle.")
            .unwrap();
        assert!(asked.reply.contains("Which note do you mean?"), "{asked:?}");
        let appended = runtime.handle_text("The last one.").unwrap();
        assert_eq!(appended.reply, "Note \"buy groceries\" updated.");
        assert_eq!(
            runtime.handle_text("read note 1").unwrap().reply,
            "buy groceries\n2 by bicycle"
        );

        let asked = runtime
            .handle_text("Append it to the note to buy a bicycle.")
            .unwrap();
        assert!(asked.reply.contains("Which note do you mean?"), "{asked:?}");
        let appended = runtime.handle_text("Last one.").unwrap();
        assert_eq!(appended.reply, "Note \"buy groceries\" updated.");
        let body = runtime.handle_text("read note 1").unwrap().reply;
        assert!(body.ends_with("\nbuy a bicycle"), "{body}");

        // A bodyless note command asks for the body instead of creating an empty/marker note.
        let ask_body = runtime.handle_text("write a note.").unwrap();
        assert!(
            ask_body.reply.contains("What should I write in the note?"),
            "{ask_body:?}"
        );
        let created = runtime.handle_text("call mom").unwrap();
        assert!(created.reply.starts_with("Note created"), "{created:?}");
        assert_eq!(
            runtime.handle_text("read last note").unwrap().reply,
            "call mom"
        );

        // Phrase deletion normalizes "buying the bicycle" to note text "buy a bicycle".
        let dir2 = tempdir().unwrap();
        let mut runtime2 = test_runtime(dir2.path());
        runtime2
            .handle_text("write a note to buy a bicycle")
            .unwrap();
        runtime2
            .handle_text("write a note to groceries bicycle bell")
            .unwrap();
        let asked = runtime2
            .handle_text("delete note about buying the bicycle.")
            .unwrap();
        assert!(
            asked.reply.contains("Delete note \"buy a bicycle\""),
            "{asked:?}"
        );
        assert_eq!(
            runtime2.handle_text("yes").unwrap().reply,
            "Note \"buy a bicycle\" deleted."
        );
        let list = runtime2.handle_text("notes").unwrap();
        assert!(list.reply.contains("groceries bicycle bell"), "{list:?}");
        assert!(!list.reply.contains("buy a bicycle"), "{list:?}");

        // "All of them or both of them" confirms bulk deletion of all matches.
        let dir3 = tempdir().unwrap();
        let mut runtime3 = test_runtime(dir3.path());
        runtime3
            .handle_text("write a note to buy a bicycle")
            .unwrap();
        runtime3
            .handle_text("write a note to buy bicycle bell")
            .unwrap();
        let asked = runtime3.handle_text("delete note about bicycle.").unwrap();
        assert!(
            asked.reply.contains("I found several notes containing"),
            "{asked:?}"
        );
        let confirm = runtime3
            .handle_text("All of them or both of them.")
            .unwrap();
        assert!(confirm.reply.contains("Delete notes"), "{confirm:?}");
        assert!(confirm.reply.contains("\"buy a bicycle\""), "{confirm:?}");
        assert!(
            confirm.reply.contains("\"buy bicycle bell\""),
            "{confirm:?}"
        );
        let deleted = runtime3.handle_text("yes").unwrap();
        assert_eq!(
            deleted.reply,
            "Deleted notes: \"buy a bicycle\", \"buy bicycle bell\"."
        );
        assert!(runtime3
            .handle_text("notes")
            .unwrap()
            .reply
            .contains("No notes"));
    }

    #[test]
    fn rules_language_checker_ast_and_static_validation() {
        let source = json!({
            "language_version": 1,
            "locale": "en",
            "lexicons": {"verb": ["add", "append"]},
            "macros": {"target": "[the] last note"},
            "commands": [{
                "name": "demo",
                "action": "demo_action",
                "patterns": ["@verb {body:rest} to @target"],
                "arguments": {"body": "{body}"},
                "reply": "{result.message}"
            }]
        })
        .to_string();
        let check = check_rules_source(&source).unwrap();
        assert_eq!(check.language_version, 1);
        assert_eq!(RULE_LANGUAGE_VERSION, 2);
        let compiled = CompiledRules::from_source(&source).unwrap();
        let hit = compiled.find_match("append milk to the last note").unwrap();
        assert_eq!(hit.command, "demo");
        assert_eq!(hit.action, "demo_action");
        assert_eq!(hit.captures["body"], "milk");
        assert!(compiled
            .find_exact("append milk to the last note")
            .is_some());
        assert_eq!(check.commands, 1);
        assert_eq!(check.patterns, 1);
        let ast = rules_ast(&source).unwrap();
        let value = serde_json::to_value(&ast).unwrap();
        assert_eq!(value["language_version"], 1);
        assert_eq!(value["lexicons"]["verb"][0], "add");
        assert_eq!(value["macros"]["target"], "[the] last note");
        let ast = &value["commands"][0]["patterns"][0]["ast"];
        assert_eq!(ast["kind"], "and");
        let nodes = ast["children"].as_array().unwrap();
        assert_eq!(nodes[0]["kind"], "or");
        assert_eq!(nodes[0]["choices"][0]["kind"], "and");
        assert_eq!(nodes[0]["choices"][0]["children"][0]["text"], "add");
        assert_eq!(nodes[1]["kind"], "slot");
        assert_eq!(nodes[1]["parser"], "rest");
        assert_eq!(nodes[2]["kind"], "literal");
        assert_eq!(nodes[2]["text"], "to");
        assert_eq!(nodes[3]["kind"], "optional");

        let wrong_version = source.replace("\"language_version\":1", "\"language_version\":99");
        let error = check_rules_source(&wrong_version).unwrap_err();
        assert!(
            error.contains("unsupported rules language_version 99 (host supports 1..=2)"),
            "{error}"
        );

        let v1_guard = json!({
            "language_version": 1,
            "commands": [{
                "name": "demo",
                "action": "demo_action",
                "patterns": ["hello"],
                "if": "true"
            }]
        })
        .to_string();
        let error = check_rules_source(&v1_guard).unwrap_err();
        assert!(
            error.contains("`if` guard requires rules language_version 2"),
            "{error}"
        );

        let missing_slot = json!({
            "language_version": 1,
            "commands": [{
                "name": "demo",
                "action": "demo_action",
                "patterns": ["hello {name}"],
                "arguments": {"body": "{missing}"},
                "reply": "{result.message}"
            }]
        })
        .to_string();
        let error = check_rules_source(&missing_slot).unwrap_err();
        assert!(error.contains("references slot `{missing}`"), "{error}");

        let bad_field = json!({
            "language_version": 1,
            "commands": [{
                "name": "demo",
                "action": "demo_action",
                "patterns": ["timer {duration:duration}"],
                "arguments": {"value": "{duration.hour}"}
            }]
        })
        .to_string();
        let error = check_rules_source(&bad_field).unwrap_err();
        assert!(error.contains("field `hour`"), "{error}");
        assert!(error.contains("does not provide"), "{error}");

        let bad_slot = json!({
            "language_version": 1,
            "commands": [{
                "name": "demo",
                "action": "demo_action",
                "patterns": ["x {value:unknown}"]
            }]
        })
        .to_string();
        let error = check_rules_source(&bad_slot).unwrap_err();
        assert!(error.contains("unknown slot type `unknown`"), "{error}");

        let example = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/wasm-extension-example/package");
        let extension = check_extension_dir(&example).unwrap();
        assert_eq!(extension.id, "hello-example");
        assert!(extension.has_wasm);
        assert_eq!(extension.actions, vec!["hello_greet".to_string()]);
        assert_eq!(extension.commands, 1);
    }

    fn inject_compiled_rules(runtime: &mut ExtensionRuntime, source: &str) {
        let pack: RulePack = serde_json::from_str(source).unwrap();
        let compiled = crate::rules::compile_pack("test", &pack).unwrap();
        runtime.rules.extend(compiled);
    }

    #[test]
    fn rules_language_v2_guards_ast_and_provider_checker() {
        let source = json!({
            "language_version": 2,
            "locale": "en",
            "definitions": {"allow": true, "blocked": "trash"},
            "commands": [{
                "name": "demo",
                "action": "primary_action",
                "patterns": ["run {folder}"],
                "arguments": {"folder": "{folder}"},
                "reply": "ran {folder}",
                "if": "all($allow, fact(\"enabled\"), not(equals($folder, $blocked)))",
                "else": {
                    "action": "fallback_action",
                    "arguments": {"folder": "{folder}"},
                    "reply": "blocked {folder}"
                }
            }]
        })
        .to_string();
        let check = check_rules_source(&source).unwrap();
        assert_eq!(check.language_version, 2);
        assert_eq!(check.definitions, 2);
        assert_eq!(check.guards, 1);
        assert_eq!(check.commands, 1);
        assert_eq!(check.patterns, 1);

        let compiled = CompiledRules::from_source(&source).unwrap();
        let provider = HostPredicateProvider::default().with_fact("enabled", json!(true));
        let hit = compiled
            .find_match_with_provider("run inbox", &provider)
            .unwrap();
        assert_eq!(hit.branch, "then");
        assert_eq!(hit.condition, Some(true));
        assert_eq!(hit.action, "primary_action");
        assert_eq!(hit.condition_error, None);

        let hit = compiled
            .find_match_with_provider("run trash", &provider)
            .unwrap();
        assert_eq!(hit.branch, "else");
        assert_eq!(hit.condition, Some(false));
        assert_eq!(hit.action, "fallback_action");
        let args = render_arguments(&hit.arguments, &hit.captures).unwrap();
        assert_eq!(args["folder"], "trash");

        // Missing fact -> non-boolean null -> fail closed into else, with error.
        let hit = compiled.find_match("run inbox").unwrap();
        assert_eq!(hit.branch, "else");
        assert_eq!(hit.condition, None);
        assert!(hit
            .condition_error
            .as_deref()
            .unwrap()
            .contains("returned non-boolean value `null`"));
        assert_eq!(hit.action, "fallback_action");

        let value = serde_json::to_value(rules_ast(&source).unwrap()).unwrap();
        assert_eq!(value["language_version"], 2);
        assert_eq!(value["definitions"]["blocked"], "trash");
        assert_eq!(value["commands"][0]["if"]["kind"], "all");
        assert_eq!(value["commands"][0]["else"]["action"], "fallback_action");

        let file_source = json!({
            "language_version": 2,
            "commands": [{
                "name": "file_guard",
                "action": "system_reply",
                "patterns": ["probe file"],
                "arguments": {"text": "present"},
                "if": "file_exists(\"/etc/hosts\")",
                "else": {"reply": "missing"}
            }]
        })
        .to_string();
        let compiled = CompiledRules::from_source(&file_source).unwrap();
        let hit = compiled.find_match("probe file").unwrap();
        assert_eq!(hit.branch, "then");
        assert_eq!(hit.condition, Some(true));
        let missing_file = file_source.replace("/etc/hosts", "/definitely/not/a/real/path");
        let compiled = CompiledRules::from_source(&missing_file).unwrap();
        let hit = compiled.find_match("probe file").unwrap();
        assert_eq!(hit.branch, "empty");
        assert_eq!(hit.action, "");
        assert_eq!(hit.reply.as_deref(), Some("missing"));

        let invalid_cases = [
            (
                json!({
                    "language_version": 2,
                    "commands": [{
                        "name": "x",
                        "action": "a",
                        "patterns": ["hello"],
                        "else": {"action": "b"}
                    }]
                }),
                "has `else` without `if`",
            ),
            (
                json!({
                    "language_version": 2,
                    "commands": [{
                        "name": "x",
                        "action": "a",
                        "patterns": ["hello"],
                        "if": "fact($missing)"
                    }]
                }),
                "neither a captured slot nor an `[is]` definition",
            ),
            (
                json!({
                    "language_version": 2,
                    "definitions": {"settings": {"enabled": true}},
                    "commands": [{
                        "name": "x",
                        "action": "a",
                        "patterns": ["hello"],
                        "if": "$settings.missing"
                    }]
                }),
                "definition `settings` has no field `missing`",
            ),
            (
                json!({
                    "language_version": 2,
                    "commands": [{
                        "name": "x",
                        "action": "a",
                        "patterns": ["hello"],
                        "if": "true",
                        "else": {"action": "b", "arguments": {"value": "{missing}"}}
                    }]
                }),
                "references slot `{missing}`",
            ),
        ];
        for (value, expected) in invalid_cases {
            let source = value.to_string();
            let error = check_rules_source(&source).unwrap_err();
            assert!(
                error.contains(expected),
                "expected `{expected}`, got: {error}"
            );
        }
    }

    #[test]
    fn runtime_guard_branches_file_exists_and_silent_else() {
        let dir = tempdir().unwrap();
        let marker = dir.path().join("marker.flag");
        let condition = format!(
            "file_exists({})",
            serde_json::to_string(marker.to_str().unwrap()).unwrap()
        );
        let source = json!({
            "language_version": 2,
            "commands": [
                {
                    "name": "guarded_note",
                    "action": "notes_create",
                    "patterns": ["guarded note"],
                    "arguments": {"body": "guarded body"},
                    "reply": "Note created (id {result.note.id}).",
                    "if": condition,
                    "else": {"reply": "File not found."}
                },
                {
                    "name": "silent_note",
                    "action": "notes_create",
                    "patterns": ["silent note"],
                    "arguments": {"body": "silent body"},
                    "reply": "Note created (id {result.note.id}).",
                    "if": condition
                }
            ]
        })
        .to_string();
        let mut runtime = test_runtime(dir.path());
        inject_compiled_rules(&mut runtime, &source);

        let result = runtime.handle_text("guarded note").unwrap();
        assert_eq!(result.reply, "File not found.");
        assert!(result.trace.is_none());

        let result = runtime.handle_text("silent note").unwrap();
        assert_eq!(result.reply, "");
        assert!(result.trace.is_none());
        assert!(runtime
            .handle_text("notes")
            .unwrap()
            .reply
            .contains("No notes"));

        fs::write(&marker, "yes").unwrap();
        let result = runtime.handle_text("guarded note").unwrap();
        assert_eq!(result.reply, "Note created (id 1).");
        assert_eq!(result.trace.unwrap().name, "notes_create");
        let result = runtime.handle_text("silent note").unwrap();
        assert_eq!(result.reply, "Note created (id 2).");
        assert_eq!(result.trace.unwrap().name, "notes_create");
    }

    #[test]
    fn runtime_guard_else_action_note_exists_and_timer_active() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let source = json!({
            "language_version": 2,
            "commands": [
                {
                    "name": "guarded_write",
                    "action": "notes_create",
                    "patterns": ["guarded write {body:rest}"],
                    "arguments": {"body": "{body}"},
                    "reply": "Note created (id {result.note.id}).",
                    "if": "equals($body, \"allowed\")",
                    "else": {"reply": "Blocked by guard."}
                },
                {
                    "name": "check_note",
                    "action": "notes_list",
                    "patterns": ["check note {id:digits}"],
                    "if": "note_exists($id)",
                    "reply": "note exists",
                    "else": {"reply": "note missing"}
                },
                {
                    "name": "check_timer",
                    "action": "timers_list",
                    "patterns": ["check timer {id}"],
                    "if": "timer_active($id)",
                    "reply": "timer active",
                    "else": {"reply": "timer missing"}
                }
            ]
        })
        .to_string();
        inject_compiled_rules(&mut runtime, &source);

        let blocked = runtime.handle_text("guarded write blocked").unwrap();
        assert_eq!(blocked.reply, "Blocked by guard.");
        assert!(blocked.trace.is_none());
        let missing = runtime.handle_text("check note 1").unwrap();
        assert_eq!(missing.reply, "note missing");

        let allowed = runtime.handle_text("guarded write allowed").unwrap();
        assert_eq!(allowed.reply, "Note created (id 1).");
        let exists = runtime.handle_text("check note 1").unwrap();
        assert_eq!(exists.reply, "note exists");

        let missing_timer = runtime.handle_text("check timer t99").unwrap();
        assert_eq!(missing_timer.reply, "timer missing");
        runtime.handle_text("set a timer for 5 minutes").unwrap();
        let timers = lock(&runtime.timers).list().unwrap();
        let timer_id = timers["timers"][0]["id"].as_str().unwrap().to_string();
        let active = runtime
            .handle_text(&format!("check timer {timer_id}"))
            .unwrap();
        assert_eq!(active.reply, "timer active");
    }

    #[test]
    fn delete_that_note_and_multiple_note_ids_from_usage_log() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let created = runtime
            .handle_text("Create a note to buy a bicycle.")
            .unwrap();
        assert_eq!(created.reply, "Note created: \"buy a bicycle\".");
        let asked = runtime.handle_text("delete that note.").unwrap();
        assert!(
            asked.reply.contains("Delete note \"buy a bicycle\""),
            "{asked:?}"
        );
        assert!(!asked.reply.contains("Which note"), "{asked:?}");
        let deleted = runtime.handle_text("yes").unwrap();
        assert_eq!(deleted.reply, "Note \"buy a bicycle\" deleted.");

        runtime.handle_text("Create a note to buy milk.").unwrap();
        runtime.handle_text("Create a note to buy bread.").unwrap();
        let ids: Vec<String> = lock(&runtime.notes)
            .list(NotesListArgs { limit: None })
            .unwrap()["notes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|note| note.get("id").and_then(Value::as_str))
            .map(str::to_string)
            .collect();
        assert_eq!(ids.len(), 2);

        // Pending deletion accepts several numeric ids (kept internal) and asks once for both.
        let asked = runtime.handle_text("delete a note").unwrap();
        assert!(
            asked.reply.contains("Which note should I delete?"),
            "{asked:?}"
        );
        let ask_both = runtime
            .handle_text(&format!("{} and {}.", ids[0], ids[1]))
            .unwrap();
        assert!(ask_both.reply.contains("Delete notes"), "{ask_both:?}");
        assert!(ask_both.reply.contains("\"buy milk\""), "{ask_both:?}");
        assert!(ask_both.reply.contains("\"buy bread\""), "{ask_both:?}");
        assert!(!ask_both.reply.contains("[2]"), "{ask_both:?}");
        let cancelled = runtime.handle_text("no").unwrap();
        assert_eq!(cancelled.reply, "Okay, cancelled.");

        let asked = runtime.handle_text("delete a note").unwrap();
        assert!(
            asked.reply.contains("Which note should I delete?"),
            "{asked:?}"
        );
        let ask_both = runtime
            .handle_text(&format!("{} and {}.", ids[0], ids[1]))
            .unwrap();
        assert!(ask_both.reply.contains("Delete notes"), "{ask_both:?}");
        let deleted = runtime.handle_text("yes").unwrap();
        assert!(
            deleted.reply.contains("Deleted notes:")
                && deleted.reply.contains("\"buy milk\"")
                && deleted.reply.contains("\"buy bread\""),
            "{deleted:?}"
        );
        assert!(runtime
            .handle_text("notes")
            .unwrap()
            .reply
            .contains("No notes"));

        // Direct plural command with multiple internal ids also confirms and deletes both.
        runtime.handle_text("Create a note to call mom.").unwrap();
        runtime.handle_text("Create a note to call dad.").unwrap();
        let noted = runtime.handle_text("notes").unwrap().reply;
        assert!(noted.contains("\"call mom\""), "{noted}");
        assert!(noted.contains("\"call dad\""), "{noted}");
        let ids: Vec<String> = lock(&runtime.notes)
            .list(NotesListArgs { limit: None })
            .unwrap()["notes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|note| note.get("id").and_then(Value::as_str))
            .map(str::to_string)
            .collect();
        assert_eq!(ids.len(), 2);
        let direct = runtime
            .handle_text(&format!("delete notes {} and {}", ids[0], ids[1]))
            .unwrap();
        assert!(direct.reply.contains("Delete notes"), "{direct:?}");
        assert!(direct.reply.contains("\"call mom\""), "{direct:?}");
        assert!(direct.reply.contains("\"call dad\""), "{direct:?}");
        let confirmed = runtime.handle_text("yes").unwrap();
        assert!(
            confirmed.reply.starts_with("Deleted notes:"),
            "{confirmed:?}"
        );
        assert!(runtime
            .handle_text("notes")
            .unwrap()
            .reply
            .contains("No notes"));

        // Missing ids are rejected before any confirmation.
        runtime.handle_text("Create a note to keep me.").unwrap();
        let keep_id = lock(&runtime.notes)
            .list(NotesListArgs { limit: None })
            .unwrap()["notes"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let asked = runtime.handle_text("delete a note").unwrap();
        assert!(
            asked.reply.contains("Which note should I delete?"),
            "{asked:?}"
        );
        let retry = runtime.handle_text(&format!("{keep_id} and 9999")).unwrap();
        assert!(
            retry
                .reply
                .contains("I couldn't find one or more of those notes"),
            "{retry:?}"
        );
        assert!(runtime
            .handle_text("notes")
            .unwrap()
            .reply
            .contains("keep me"));
    }

    #[test]
    fn usage_log_titled_timer_before_duration_creates_titled_timer() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let pizza = runtime
            .handle_text("set the timer pizza for 5 minutes,")
            .unwrap();
        assert_eq!(pizza.reply, "Timer set: \"pizza\" (5 minutes).");
    }

    #[test]
    fn make_me_a_timer_uses_default_title() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let result = runtime
            .handle_text("Make me a timer for 20 seconds.")
            .unwrap();
        assert_eq!(result.reply, "Timer set for 20 seconds.");
        assert_eq!(
            runtime.handle_text("timers").unwrap().reply,
            "- timer for 20 seconds"
        );
    }

    #[test]
    fn set_me_a_timer_uses_default_title() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let result = runtime
            .handle_text("set me a timer for 20 seconds.")
            .unwrap();
        assert_eq!(result.reply, "Timer set for 20 seconds.");
        assert_eq!(
            runtime.handle_text("timers").unwrap().reply,
            "- timer for 20 seconds"
        );
    }

    #[test]
    fn wake_up_phrase_with_trailing_title_still_parses_exactly() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let result = runtime
            .handle_text("wake me up in 2 minutes to drink a coffee.")
            .unwrap();
        assert!(
            result
                .reply
                .contains("Wake-up alarm \"drink a coffee\" set for "),
            "{result:?}"
        );
        assert!(result.reply.contains("(in 2 minutes)"), "{result:?}");
    }

    #[test]
    fn set_me_an_alarm_uses_default_title() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let result = runtime
            .handle_text("set me an alarm in 2 minutes.")
            .unwrap();
        assert!(
            result.reply.starts_with("Wake-up alarm set for "),
            "{result:?}"
        );
        assert!(result.reply.contains("(in 2 minutes)"), "{result:?}");
    }

    #[test]
    fn usage_log_timer_queries_append_context_and_remove_text() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());

        let no_timers = runtime
            .handle_text("What the timers are available.")
            .unwrap();
        assert_eq!(no_timers.reply, "No active timers.");
        runtime
            .handle_text("set a timer for 5 minutes to tea")
            .unwrap();
        for query in [
            "What did the timer are?",
            "What the timers are available.",
            "Show me the timer.",
            "What timers do I have?",
            "Which timers are available?",
            "List my timers.",
            "Show me the timers.",
        ] {
            let result = runtime.handle_text(query).unwrap();
            assert!(
                result.reply.contains("tea") && result.reply.contains("5 minutes"),
                "{query}: {result:?}"
            );
        }

        // "Stop the timer." cancels the only active timer without an id;
        // "Stop it." does the same. With multiple timers it asks which one.
        let stopped = runtime.handle_text("Stop the timer.").unwrap();
        assert!(stopped.reply.contains("cancelled"), "{stopped:?}");
        assert_eq!(
            runtime.handle_text("Show me my timer.").unwrap().reply,
            "No active timers."
        );
        let titled = runtime
            .handle_text("set a timer for 10 seconds for a tea.")
            .unwrap();
        assert_eq!(titled.reply, "Timer set: \"tea\" (10 seconds).");
        assert!(!titled.reply.contains("for a tea"), "{titled:?}");
        let stopped = runtime.handle_text("Stop it.").unwrap();
        assert!(stopped.reply.contains("cancelled"), "{stopped:?}");
        runtime
            .handle_text("set a timer for 5 minutes to one")
            .unwrap();
        runtime
            .handle_text("set a timer for 6 minutes to two")
            .unwrap();
        let ask = runtime.handle_text("Stop the timer.").unwrap();
        assert!(ask.reply.contains("Which timer do you mean?"), "{ask:?}");
        runtime.handle_text("cancel").unwrap();

        let created = runtime
            .handle_text("Create a note to buy a bicycle.")
            .unwrap();
        assert_eq!(created.reply, "Note created: \"buy a bicycle\".");
        let note_id = lock(&runtime.notes)
            .list(NotesListArgs { limit: None })
            .unwrap()["notes"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let appended = runtime
            .handle_text("append that note to buy garbage packages.")
            .unwrap();
        assert_eq!(appended.reply, "Note \"buy a bicycle\" updated.");
        let read = runtime
            .handle_text(&format!("read note {note_id}"))
            .unwrap();
        assert_eq!(read.reply, "buy a bicycle\nbuy garbage packages");

        let confirm = runtime
            .handle_text(&format!("delete by a bicycle from note {note_id},"))
            .unwrap();
        assert!(
            confirm
                .reply
                .contains("Remove \"by a bicycle\" from note \"buy a bicycle\""),
            "{confirm:?}"
        );
        assert!(confirm.reply.contains("Say yes to confirm or no to cancel"));
        let removed = runtime.handle_text("yes").unwrap();
        assert_eq!(
            removed.reply,
            "Removed text from note \"buy garbage packages\"."
        );
        let read = runtime
            .handle_text(&format!("read note {note_id}"))
            .unwrap();
        assert_eq!(read.reply, "buy garbage packages");

        let confirm = runtime
            .handle_text(&format!("delete garbage packages from note {note_id}"))
            .unwrap();
        assert!(
            confirm
                .reply
                .contains("Remove \"garbage packages\" from note \"buy garbage packages\""),
            "{confirm:?}"
        );
        let cancelled = runtime.handle_text("no").unwrap();
        assert_eq!(cancelled.reply, "Okay, cancelled.");
        let read = runtime
            .handle_text(&format!("read note {note_id}"))
            .unwrap();
        assert_eq!(read.reply, "buy garbage packages");

        let missing = runtime
            .handle_text(&format!("delete banana from note {note_id}"))
            .unwrap();
        assert!(
            missing
                .reply
                .contains("I couldn't find \"banana\" in note \"buy garbage packages\"."),
            "{missing:?}"
        );

        // Remove text from the latest note by phrase (no numeric id).
        runtime
            .handle_text("Create a note to buy a bicycle.")
            .unwrap();
        let confirm = runtime
            .handle_text("delete buy a bicycle from the last note.")
            .unwrap();
        assert!(
            confirm.reply.contains("Remove \"buy a bicycle\" from note"),
            "{confirm:?}"
        );
        let removed = runtime.handle_text("yes").unwrap();
        assert!(
            removed.reply.starts_with("Removed text from note "),
            "{removed:?}"
        );
        assert!(runtime
            .handle_text("notes")
            .unwrap()
            .reply
            .contains("(untitled)"));

        // Remove text by context target ("that note" after creating it).
        runtime
            .handle_text("Create a note to buy the groceries.")
            .unwrap();
        let confirm = runtime
            .handle_text("remove groceries from that note")
            .unwrap();
        assert!(
            confirm.reply.contains("Remove \"groceries\" from note"),
            "{confirm:?}"
        );
        let cancelled = runtime.handle_text("no").unwrap();
        assert_eq!(cancelled.reply, "Okay, cancelled.");
    }

    #[test]
    fn standard_lexicons_are_shared_across_packs_and_named_in_ast() {
        let source = json!({
            "language_version": 1,
            "commands": [
                {
                    "name": "cancel_thing",
                    "action": "timers_cancel",
                    "patterns": ["@verb_cancel (@article|@ownership) timer"]
                },
                {
                    "name": "move_it",
                    "action": "system_reply",
                    "patterns": ["move it @prep_over the box", "move it @prep_under the box"]
                },
                {
                    "name": "positive",
                    "action": "system_reply",
                    "patterns": ["@verb_positive it"]
                },
                {
                    "name": "negative",
                    "action": "system_reply",
                    "patterns": ["@verb_negative it"]
                }
            ]
        })
        .to_string();
        let check = check_rules_source(&source).unwrap();
        assert_eq!(check.commands, 4);
        let compiled = CompiledRules::from_source(&source).unwrap();
        for sentence in [
            "cancel my timer",
            "stop the timer",
            "remove a timer",
            "move it over the box",
            "move it under the box",
            "create it",
            "destroy it",
            "subtract it",
        ] {
            assert!(
                compiled.find_match(sentence).is_some(),
                "standard groups should match `{sentence}`"
            );
        }
        let ast = serde_json::to_value(rules_ast(&source).unwrap()).unwrap();
        let text = serde_json::to_string(&ast).unwrap();
        assert!(text.contains("\"group\":\"verb_cancel\""), "{text}");
        assert!(text.contains("\"group\":\"article\""), "{text}");
        assert!(text.contains("\"group\":\"ownership\""), "{text}");
        assert!(text.contains("\"group\":\"prep_over\""), "{text}");

        // Local lexicons override standard groups for self-contained packs.
        let overridden = json!({
            "language_version": 1,
            "lexicons": {"article": ["custom"]},
            "commands": [{
                "name": "thing",
                "action": "system_reply",
                "patterns": ["@article thing"]
            }]
        })
        .to_string();
        let compiled = CompiledRules::from_source(&overridden).unwrap();
        assert!(compiled.find_match("custom thing").is_some());
        assert!(compiled.find_match("the thing").is_none());
    }

    #[test]
    fn feature_annotations_load_into_ast_and_drive_agreement_checks() {
        let source = json!({
            "language_version": 1,
            "features": {
                "widget": {"number": "singular", "vowel_sound": false, "animacy": "inanimate"},
                "widgets": {"number": "plural", "vowel_sound": false, "animacy": "inanimate"}
            },
            "commands": [{
                "name": "widget",
                "action": "system_reply",
                "patterns": ["widget"]
            }]
        })
        .to_string();
        let ast = rules_ast(&source).unwrap();
        assert_eq!(ast.features["widget"].number, Some(Number::Singular));
        assert_eq!(ast.features["widget"].vowel_sound, Some(false));
        assert_eq!(ast.features["widget"].animacy, Some(Animacy::Inanimate));
        let value = serde_json::to_value(&ast).unwrap();
        assert_eq!(value["features"]["widget"]["number"], "singular");
        assert_eq!(value["features"]["widget"]["animacy"], "inanimate");
        let compiled = CompiledRules::from_source(&source).unwrap();
        assert_eq!(
            noun_features_for_word("widgets", compiled.features())
                .unwrap()
                .number,
            Number::Plural
        );

        let timers_source = extension_timers::template_json();
        let timers = rules_ast(&timers_source).unwrap();
        let timer = noun_features_for_word("timer", &timers.features).unwrap();
        assert_eq!(timer.number, Number::Singular);
        assert_eq!(timer.animacy, Some(Animacy::Inanimate));
        assert!(
            check_determiner_phrase_with_features(&["a"], "timer", timer, &timers.features).is_ok()
        );
        assert!(
            check_determiner_phrase_with_features(&["an"], "timer", timer, &timers.features)
                .is_err()
        );
        let timers_features = noun_features_for_word("timers", &timers.features).unwrap();
        assert_eq!(timers_features.number, Number::Plural);
        assert!(check_determiner_phrase_with_features(
            &["all", "the"],
            "timers",
            timers_features,
            &timers.features
        )
        .is_ok());
        assert!(
            check_determiner_phrase_with_features(&["all"], "timer", timer, &timers.features)
                .is_err()
        );
    }

    #[test]
    fn otherwise_alias_and_any_or_guard() {
        let otherwise_source = json!({
            "language_version": 2,
            "commands": [{
                "name": "probe",
                "action": "primary_action",
                "patterns": ["probe"],
                "arguments": {"item": "x"},
                "if": "fact(\"enabled\")",
                "otherwise": {
                    "action": "fallback_action",
                    "arguments": {"item": "fallback"},
                    "reply": "fell back"
                }
            }]
        })
        .to_string();
        let check = check_rules_source(&otherwise_source).unwrap();
        assert_eq!(check.language_version, 2);
        assert_eq!(check.guards, 1);
        let compiled = CompiledRules::from_source(&otherwise_source).unwrap();
        let provider = HostPredicateProvider::default().with_fact("enabled", json!(false));
        let hit = compiled
            .find_match_with_provider("probe", &provider)
            .unwrap();
        assert_eq!(hit.branch, "else");
        assert_eq!(hit.action, "fallback_action");
        assert_eq!(hit.condition, Some(false));
        let ast = serde_json::to_value(rules_ast(&otherwise_source).unwrap()).unwrap();
        assert_eq!(ast["commands"][0]["else"]["action"], "fallback_action");

        // "or if" as boolean OR of conditions works via any(...).
        let any_source = json!({
            "language_version": 2,
            "commands": [{
                "name": "either",
                "action": "primary_action",
                "patterns": ["route {folder}"],
                "arguments": {"folder": "{folder}"},
                "if": "any(equals($folder, \"inbox\"), equals($folder, \"drafts\"))",
                "otherwise": {"reply": "not a routed folder"}
            }]
        })
        .to_string();
        let compiled = CompiledRules::from_source(&any_source).unwrap();
        for folder in ["inbox", "drafts"] {
            let hit = compiled.find_match(&format!("route {folder}")).unwrap();
            assert_eq!(hit.branch, "then");
            assert_eq!(hit.condition, Some(true));
        }
        let hit = compiled.find_match("route trash").unwrap();
        assert_eq!(hit.branch, "empty");
        assert_eq!(hit.reply.as_deref(), Some("not a routed folder"));
    }

    #[test]
    fn approximate_matches_confirm_or_suggest_by_confidence_band() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let source = json!({
            "language_version": 1,
            "commands": [{
                "name": "alpha_cmd",
                "action": "notes_list",
                "patterns": ["alpha beta gamma delta"],
                "reply": "alpha matched"
            }]
        })
        .to_string();
        inject_compiled_rules(&mut runtime, &source);

        // High confidence (95%) still executes immediately.
        let auto = runtime.handle_text("alpha beta gamma deltx").unwrap();
        assert_eq!(auto.reply, "alpha matched");
        assert!(auto.trace.is_some());

        // Borderline confidence (89%): confirm yes/no before executing.
        let ask = runtime
            .handle_text("alpha beta gamma delta extra please")
            .unwrap();
        assert!(ask.reply.contains("Did I understand you right?"), "{ask:?}");
        assert!(ask.trace.is_none());
        assert_eq!(runtime.handle_text("yes").unwrap().reply, "alpha matched");

        let ask = runtime.handle_text("alpha beta gamma delta extra").unwrap();
        assert!(ask.reply.contains("Did I understand you right?"), "{ask:?}");
        assert_eq!(runtime.handle_text("no").unwrap().reply, "Okay, cancelled.");

        // Below threshold but above suggestion threshold: "did you mean" yes/no.
        let suggestion = runtime.handle_text("alpha beta gamma zzzzz").unwrap();
        assert!(suggestion.reply.contains("Did you mean"), "{suggestion:?}");
        assert!(suggestion.reply.contains("alpha cmd"), "{suggestion:?}");
        let chosen = runtime.handle_text("yes").unwrap();
        assert_eq!(chosen.reply, "alpha matched");

        // Near-tie between different actions: offer numbered choices.
        let dir2 = tempdir().unwrap();
        let mut tie_runtime = test_runtime(dir2.path());
        let tie_source = json!({
            "language_version": 1,
            "commands": [
                {
                    "name": "alpha_cmd",
                    "action": "notes_list",
                    "patterns": ["alpha beta gamma delta"],
                    "reply": "alpha matched"
                },
                {
                    "name": "beta_cmd",
                    "action": "timers_list",
                    "patterns": ["alpha beta gamma delto"],
                    "reply": "beta matched"
                }
            ]
        })
        .to_string();
        inject_compiled_rules(&mut tie_runtime, &tie_source);
        let ambiguous = tie_runtime.handle_text("alpha beta gamma delt").unwrap();
        assert!(
            ambiguous.reply.contains("Did you mean one of these"),
            "{ambiguous:?}"
        );
        assert!(ambiguous.reply.contains("1)"), "{ambiguous:?}");
        assert!(ambiguous.reply.contains("2)"), "{ambiguous:?}");
        let picked = tie_runtime.handle_text("1").unwrap();
        assert_eq!(picked.reply, "alpha matched");
    }

    #[test]
    fn eliminate_this_timer_matches_cancel_group() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let created = runtime.handle_text("set a timer for 5 minutes").unwrap();
        assert_eq!(created.reply, "Timer set for 5 minutes.");
        let cancelled = runtime.handle_text("Eliminate this timer.").unwrap();
        assert_eq!(cancelled.reply, "Timer cancelled: timer for 5 minutes.");
        assert_eq!(
            runtime.handle_text("Show me my timer.").unwrap().reply,
            "No active timers."
        );
    }

    #[test]
    fn human_friendly_duplicate_note_labels_disambiguate_by_creation_and_answer() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let first = runtime.handle_text("write a note to buy milk").unwrap();
        assert_eq!(first.reply, "Note created: \"buy milk\".");
        let second = runtime.handle_text("write a note to buy milk").unwrap();
        assert_eq!(second.reply, "Note created: \"buy milk\" (created later).");

        let list = runtime.handle_text("notes").unwrap().reply;
        assert!(list.contains("\"buy milk\" (created earlier)"), "{list}");
        assert!(list.contains("\"buy milk\" (created later)"), "{list}");
        assert!(!list.contains("[1]"), "{list}");
        assert!(!list.contains("[2]"), "{list}");

        let asked = runtime.handle_text("delete note buy milk").unwrap();
        assert!(
            asked.reply.contains("\"buy milk\" (created earlier)")
                && asked.reply.contains("\"buy milk\" (created later)"),
            "{asked:?}"
        );
        assert!(!asked.reply.contains("note id"), "{asked:?}");
        let confirm = runtime.handle_text("the earlier one").unwrap();
        assert!(
            confirm
                .reply
                .contains("Delete note \"buy milk\" (created earlier)?"),
            "{confirm:?}"
        );
        assert_eq!(runtime.handle_text("no").unwrap().reply, "Okay, cancelled.");

        // Answering by disambiguator selects the later duplicate too.
        let asked = runtime.handle_text("delete note buy milk").unwrap();
        assert!(asked.reply.contains("created earlier"), "{asked:?}");
        let confirm = runtime.handle_text("created later").unwrap();
        assert!(
            confirm
                .reply
                .contains("Delete note \"buy milk\" (created later)?"),
            "{confirm:?}"
        );
        let deleted = runtime.handle_text("yes").unwrap();
        assert_eq!(deleted.reply, "Note \"buy milk\" (created later) deleted.");
        // The remaining note is unique again, so its label drops the suffix.
        let list = runtime.handle_text("notes").unwrap().reply;
        assert!(list.contains("- \"buy milk\""), "{list}");
        assert!(!list.contains("created earlier"), "{list}");

        // A unique title phrase can also be used directly to read a note.
        let read = runtime.handle_text("read note buy milk").unwrap();
        assert_eq!(read.reply, "buy milk");
    }

    #[test]
    fn timer_prompt_uses_initial_duration_while_list_shows_live_remaining() {
        use assistant_capabilities::{Timer, TimerBackend};

        struct FixedTimerBackend {
            timers: Vec<Timer>,
        }
        impl TimerBackend for FixedTimerBackend {
            fn create(&mut self, _title: &str, _duration_seconds: u64) -> Result<Timer, ToolError> {
                Err(ToolError::new(ErrorCode::Failed, "not used in test"))
            }
            fn list(&self) -> Result<Vec<Timer>, ToolError> {
                Ok(self.timers.clone())
            }
            fn get(&self, id: &str) -> Result<Timer, ToolError> {
                self.timers
                    .iter()
                    .find(|timer| timer.id == id)
                    .cloned()
                    .ok_or_else(|| ToolError::new(ErrorCode::NotFound, "missing timer"))
            }
            fn cancel(&mut self, id: &str) -> Result<(), ToolError> {
                let before = self.timers.len();
                self.timers.retain(|timer| timer.id != id);
                if self.timers.len() == before {
                    Err(ToolError::new(ErrorCode::NotFound, "missing timer"))
                } else {
                    Ok(())
                }
            }
        }

        let dir = tempdir().unwrap();
        let backend = FixedTimerBackend {
            timers: vec![
                Timer {
                    id: "timed:1".into(),
                    title: "pull out the pizza".into(),
                    duration_seconds: 82,
                    state: "active".into(),
                    kind: "countdown".into(),
                    initial_duration_seconds: Some(120),
                    alarm_time_seconds: None,
                    created_ms: Some(1),
                },
                Timer {
                    id: "timed:2".into(),
                    title: "tea".into(),
                    duration_seconds: 240,
                    state: "active".into(),
                    kind: "countdown".into(),
                    initial_duration_seconds: Some(300),
                    alarm_time_seconds: None,
                    created_ms: Some(2),
                },
            ],
        };
        let notes = Arc::new(Mutex::new(
            NotesStore::open(dir.path().join("notes.sqlite")).unwrap(),
        ));
        let timers = Arc::new(Mutex::new(TimerStore::with_backend(Box::new(backend))));
        let mut runtime = ExtensionRuntime::load(timers, notes, &dir.path().join("extensions"));

        let asked = runtime.handle_text("Delete the timer please.").unwrap();
        assert!(
            asked.reply.contains("Which timer do you mean?"),
            "{asked:?}"
        );
        assert!(
            asked.reply.contains("\"pull out the pizza\" (2 minutes)"),
            "{asked:?}"
        );
        assert!(asked.reply.contains("\"tea\" (5 minutes)"), "{asked:?}");
        assert!(!asked.reply.contains("1 minute 22 seconds"), "{asked:?}");
        assert!(!asked.reply.contains("4 minutes"), "{asked:?}");

        let cancelled = runtime.handle_text("2 minutes").unwrap();
        assert_eq!(
            cancelled.reply,
            "Timer cancelled: \"pull out the pizza\" (2 minutes)."
        );
        let listed = runtime.handle_text("timers").unwrap().reply;
        assert!(
            listed.contains("\"tea\" (5 minutes); 4 minutes left"),
            "{listed}"
        );
        assert!(!listed.contains("pull out the pizza"), "{listed}");

        // With one timer left, a filler-only "please" id resolves contextually.
        let cancelled = runtime.handle_text("Delete the timer please.").unwrap();
        assert_eq!(cancelled.reply, "Timer cancelled: \"tea\" (5 minutes).");
    }

    #[test]
    fn timer_clarification_answer_accepts_approximate_match() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime
            .handle_text("set timer for 3 minutes to pull out the pizza.")
            .unwrap();
        runtime
            .handle_text("set timer to put in the pizza for 3 minutes.")
            .unwrap();

        let asked = runtime.handle_text("Delete the timer.").unwrap();
        assert!(
            asked.reply.contains("Which timer do you mean?"),
            "{asked:?}"
        );
        assert!(
            asked.reply.contains("\"pull out the pizza\" (3 minutes)"),
            "{asked:?}"
        );
        assert!(
            asked.reply.contains("\"put in the pizza\" (3 minutes)"),
            "{asked:?}"
        );

        let cancelled = runtime.handle_text("Do put in the pizza.").unwrap();
        assert_eq!(
            cancelled.reply,
            "Timer cancelled: \"put in the pizza\" (3 minutes)."
        );
        let listed = runtime.handle_text("timers").unwrap().reply;
        assert!(listed.contains("pull out the pizza"), "{listed}");
        assert!(!listed.contains("put in the pizza"), "{listed}");
    }

    #[test]
    fn timer_clarification_matches_prompt_snapshot_after_remaining_time_changes() {
        let dir = tempdir().unwrap();
        let runtime = test_runtime(dir.path());
        let snapshot = json!({
            "id": "timed:7",
            "title": "Timer",
            "duration_seconds": 108,
            "initial_duration_seconds": 120,
            "kind": "countdown",
            "label": "timer for 1 minute 48 seconds",
            "state": "active"
        });
        let live = vec![json!({
            "id": "timed:7",
            "title": "Timer",
            "duration_seconds": 58,
            "initial_duration_seconds": 120,
            "kind": "countdown",
            "label": "timer for 58 seconds",
            "state": "active"
        })];
        let mut arguments = BTreeMap::new();
        arguments.insert("candidates".to_string(), Value::Array(vec![snapshot]));
        let pending = PendingClarification {
            action: "timers_cancel".to_string(),
            arguments,
            reply: None,
            missing: PendingMissing::TimerId,
            prompt: String::new(),
            intents: Vec::new(),
        };
        let raw = "for 1 minute 48 seconds.";
        let normalized = normalize_phrase(raw);
        match runtime.resolve_domain_id(&pending, raw, &normalized, live, "timer") {
            PendingResolution::Resolved(args) => {
                assert_eq!(args.get("id"), Some(&json!("timed:7")));
                assert!(!args.contains_key("candidates"));
            }
            other => panic!("expected snapshot match, got {other:?}"),
        }
        // The configured initial duration also matches when the user remembers it.
        let live_now = vec![json!({
            "id": "timed:7",
            "title": "Timer",
            "duration_seconds": 12,
            "initial_duration_seconds": 120,
            "kind": "countdown",
            "label": "timer for 12 seconds",
            "state": "active"
        })];
        let normalized = normalize_phrase("2 minutes");
        match runtime.resolve_domain_id(&pending, "2 minutes", &normalized, live_now, "timer") {
            PendingResolution::Resolved(args) => {
                assert_eq!(args.get("id"), Some(&json!("timed:7")));
            }
            other => panic!("expected initial-duration match, got {other:?}"),
        }
    }

    #[test]
    fn human_friendly_timer_labels_and_clarification_answers() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let first = runtime
            .handle_text("set a timer for 5 minutes to tea")
            .unwrap();
        assert_eq!(first.reply, "Timer set: \"tea\" (5 minutes).");
        let second = runtime
            .handle_text("set a timer for 10 minutes to tea")
            .unwrap();
        assert_eq!(second.reply, "Timer set: \"tea\" (10 minutes).");
        let unnamed = runtime.handle_text("set a timer for 7 minutes").unwrap();
        assert_eq!(unnamed.reply, "Timer set for 7 minutes.");
        let alarm = runtime.handle_text("wake me up at 6:30 am").unwrap();
        assert!(
            alarm.reply.starts_with("Wake-up alarm set for 06:30 (in "),
            "{alarm:?}"
        );

        let listed = runtime.handle_text("timers").unwrap().reply;
        for expected in [
            "\"tea\" (5 minutes)",
            "\"tea\" (10 minutes)",
            "timer for 7 minutes",
        ] {
            assert!(listed.contains(expected), "{listed}");
        }
        assert!(!listed.contains("wake-up alarm"), "{listed}");
        assert!(!listed.contains("timed:"), "{listed}");
        assert!(!listed.contains("300 s"), "{listed}");
        assert!(!listed.contains("id "), "{listed}");

        let alarms_listed = runtime.handle_text("alarms").unwrap().reply;
        assert!(
            alarms_listed.contains("wake-up alarm at 06:30"),
            "{alarms_listed}"
        );
        assert!(!alarms_listed.contains("\"tea\""), "{alarms_listed}");

        // Same timer name is disambiguated by human duration; alarms stay separate.
        let asked = runtime.handle_text("Stop the timer.").unwrap();
        assert!(
            asked.reply.contains("Which timer do you mean?"),
            "{asked:?}"
        );
        assert!(asked.reply.contains("\"tea\" (5 minutes)"), "{asked:?}");
        assert!(asked.reply.contains("\"tea\" (10 minutes)"), "{asked:?}");
        assert!(!asked.reply.contains("wake-up alarm"), "{asked:?}");
        assert!(!asked.reply.contains("timed:"), "{asked:?}");
        assert!(!asked.reply.contains("300 s"), "{asked:?}");
        let cancelled = runtime.handle_text("5 minutes").unwrap();
        assert_eq!(cancelled.reply, "Timer cancelled: \"tea\" (5 minutes).");

        let asked = runtime.handle_text("Stop the timer.").unwrap();
        assert!(
            asked.reply.contains("Which timer do you mean?"),
            "{asked:?}"
        );
        let cancelled = runtime.handle_text("10 minutes").unwrap();
        assert_eq!(cancelled.reply, "Timer cancelled: \"tea\" (10 minutes).");

        // Only the nameless 7-minute timer remains, so it cancels directly.
        let cancelled = runtime.handle_text("Stop the timer.").unwrap();
        assert_eq!(cancelled.reply, "Timer cancelled: timer for 7 minutes.");

        // Only one alarm exists, so alarm cancel works directly without listing timers.
        let cancelled_alarm = runtime.handle_text("cancel the alarm").unwrap();
        assert_eq!(
            cancelled_alarm.reply,
            "Alarm cancelled: wake-up alarm at 06:30."
        );
        assert_eq!(
            runtime.handle_text("alarms").unwrap().reply,
            "No active alarms."
        );
    }

    #[test]
    fn transcript_timer_prompt_uses_human_labels_not_ids_or_seconds() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime.handle_text("set a timer for 7 minutes").unwrap();
        runtime.handle_text("set a timer for 5 minutes").unwrap();
        runtime.handle_text("wake me up at 10 am").unwrap();
        runtime.handle_text("set a timer for 10 seconds").unwrap();
        runtime
            .handle_text("set a timer for 1 minute and 10 seconds")
            .unwrap();
        runtime
            .handle_text("set a timer for 1 minute and 20 seconds")
            .unwrap();

        let asked = runtime.handle_text("Stop the timer.").unwrap();
        assert!(
            asked.reply.contains("Which timer do you mean?"),
            "{asked:?}"
        );
        for expected in [
            "timer for 7 minutes",
            "timer for 5 minutes",
            "timer for 10 seconds",
            "timer for 1 minute 10 seconds",
            "timer for 1 minute 20 seconds",
        ] {
            assert!(asked.reply.contains(expected), "{asked:?}");
        }
        assert!(!asked.reply.contains("wake-up alarm"), "{asked:?}");
        assert!(!asked.reply.contains("timed:"), "{asked:?}");
        assert!(!asked.reply.contains("420 s"), "{asked:?}");
        assert!(!asked.reply.contains("300 s"), "{asked:?}");
        assert!(!asked.reply.contains("36000"), "{asked:?}");
        assert!(!asked.reply.contains("(10 s"), "{asked:?}");
        runtime.handle_text("cancel").unwrap();

        let alarms = runtime.handle_text("wake up alarms").unwrap();
        assert!(
            alarms.reply.contains("wake-up alarm at 10:00"),
            "{alarms:?}"
        );
        assert!(!alarms.reply.contains("timer for"), "{alarms:?}");
        let cancelled = runtime.handle_text("cancel the alarm").unwrap();
        assert_eq!(cancelled.reply, "Alarm cancelled: wake-up alarm at 10:00.");
    }

    #[test]
    fn wake_up_with_trailing_title_uses_duration_not_clock_time() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let result = runtime
            .handle_text("wake me up in 2 minutes to drink a coffee.")
            .unwrap();
        assert!(
            result
                .reply
                .contains("Wake-up alarm \"drink a coffee\" set for "),
            "{result:?}"
        );
        assert!(result.reply.contains("(in 2 minutes)"), "{result:?}");
        let alarms = runtime.handle_text("alarms").unwrap().reply;
        assert!(
            alarms.contains("wake-up alarm \"drink a coffee\" at "),
            "{alarms}"
        );
    }

    #[test]
    fn wake_alarms_have_their_own_extension_and_clarify_only_among_alarms() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime
            .handle_text("set a timer for 5 minutes to tea")
            .unwrap();
        runtime.handle_text("wake me up at 6:30 am").unwrap();
        runtime.handle_text("wake me up at 7:00 am").unwrap();

        assert_eq!(
            runtime.handle_text("timers").unwrap().reply,
            "- \"tea\" (5 minutes)"
        );
        let alarms = runtime.handle_text("alarms").unwrap().reply;
        assert!(alarms.contains("wake-up alarm at 06:30"), "{alarms}");
        assert!(alarms.contains("wake-up alarm at 07:00"), "{alarms}");
        assert!(!alarms.contains("tea"), "{alarms}");

        let asked = runtime.handle_text("cancel the alarm").unwrap();
        assert!(
            asked.reply.contains("Which alarm do you mean?"),
            "{asked:?}"
        );
        assert!(asked.reply.contains("wake-up alarm at 06:30"), "{asked:?}");
        assert!(asked.reply.contains("wake-up alarm at 07:00"), "{asked:?}");
        assert!(!asked.reply.contains("tea"), "{asked:?}");
        let cancelled = runtime.handle_text("6:30 am").unwrap();
        assert_eq!(cancelled.reply, "Alarm cancelled: wake-up alarm at 06:30.");
        let remaining = runtime.handle_text("alarms").unwrap().reply;
        assert!(remaining.contains("wake-up alarm at 07:00"), "{remaining}");
        assert!(!remaining.contains("06:30"), "{remaining}");

        let got = runtime.handle_text("alarm get 7:00").unwrap();
        assert_eq!(got.reply, "Alarm: wake-up alarm at 07:00.");
        let cancelled = runtime.handle_text("cancel alarm 7:00").unwrap();
        assert_eq!(cancelled.reply, "Alarm cancelled: wake-up alarm at 07:00.");
        assert_eq!(
            runtime.handle_text("alarms").unwrap().reply,
            "No active alarms."
        );
        assert_eq!(
            runtime.handle_text("timers").unwrap().reply,
            "- \"tea\" (5 minutes)"
        );
    }

    #[test]
    fn duplicate_unnamed_timers_disambiguate_by_creation_order() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime.handle_text("set a timer for 3 minutes").unwrap();
        runtime.handle_text("set a timer for 3 minutes").unwrap();
        let listed = runtime.handle_text("timers").unwrap().reply;
        assert!(
            listed.contains("timer for 3 minutes (created earlier)"),
            "{listed}"
        );
        assert!(
            listed.contains("timer for 3 minutes (created later)"),
            "{listed}"
        );
        let asked = runtime.handle_text("Stop the timer.").unwrap();
        assert!(
            asked
                .reply
                .contains("timer for 3 minutes (created earlier)"),
            "{asked:?}"
        );
        let cancelled = runtime.handle_text("later").unwrap();
        assert_eq!(
            cancelled.reply,
            "Timer cancelled: timer for 3 minutes (created later)."
        );
    }

    #[test]
    fn canonicalizer_fast_path_skips_model_for_high_confidence() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let calls = install_fake_canonicalizer(&mut runtime, |_| {
            Ok(Some("wake me up in 5 minutes".to_string()))
        });
        let result = runtime.handle_text("set a timer for 5 minutes").unwrap();
        assert_eq!(result.reply, "Timer set for 5 minutes.");
        assert!(calls.lock().unwrap().is_empty());
        assert!(runtime.has_canonicalizer());
    }

    #[test]
    fn canonicalizer_rewrites_low_confidence_input_and_reparses() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let calls = install_fake_canonicalizer(&mut runtime, |input| match input {
            "could you act as my alarm clock in half an hour to drink coffee" => {
                Ok(Some("wake me up in 30 minutes to drink coffee".to_string()))
            }
            "Great timer for 3 minutes." => Ok(Some("set a timer for 3 minutes".to_string())),
            "put down a memo to buy oat milk" => {
                Ok(Some("write a note to buy oat milk".to_string()))
            }
            _ => Ok(None),
        });

        let alarm = runtime
            .handle_text("could you act as my alarm clock in half an hour to drink coffee")
            .unwrap();
        assert!(
            alarm
                .reply
                .contains("Wake-up alarm \"drink coffee\" set for "),
            "{alarm:?}"
        );
        assert!(alarm.reply.contains("(in 30 minutes)"), "{alarm:?}");
        let requests = calls.lock().unwrap().clone();
        assert_eq!(requests.len(), 1);
        assert!(
            requests[0]
                .examples
                .iter()
                .any(|example| example.command == "wake_up"),
            "{:?}",
            requests[0].examples
        );

        let timer = runtime.handle_text("Great timer for 3 minutes.").unwrap();
        assert_eq!(timer.reply, "Timer set for 3 minutes.");
        let note = runtime
            .handle_text("put down a memo to buy oat milk")
            .unwrap();
        assert_eq!(note.reply, "Note created: \"buy oat milk\".");
        assert_eq!(calls.lock().unwrap().len(), 3);
    }

    #[test]
    fn canonicalizer_uses_compact_context_and_keeps_destructive_confirmation() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime
            .handle_text("set a timer for 5 minutes to tea")
            .unwrap();
        let calls = install_fake_canonicalizer(&mut runtime, |input| match input {
            "put that away" => Ok(Some("cancel the timer".to_string())),
            "incinerate the paper reminder" => Ok(Some("delete this note".to_string())),
            _ => Ok(None),
        });
        runtime.handle_text("write a note to buy milk").unwrap();
        let cancelled = runtime.handle_text("put that away").unwrap();
        assert_eq!(cancelled.reply, "Timer cancelled: \"tea\" (5 minutes).");
        {
            let requests = calls.lock().unwrap();
            assert_eq!(requests.len(), 1);
            let context = requests[0].context.join("\n");
            assert!(context.contains("Active timers:"), "{context}");
            assert!(context.contains("\"tea\" (5 minutes)"), "{context}");
            assert!(context.contains("Recent note: \"buy milk\""), "{context}");
            assert!(context.contains("Last action: timers_create"), "{context}");
        }

        // A canonical destructive rewrite still goes through the normal
        // explicit note-delete confirmation path.
        let asked = runtime
            .handle_text("incinerate the paper reminder")
            .unwrap();
        assert!(
            asked.reply.contains("Delete note \"buy milk\"?"),
            "{asked:?}"
        );
        assert!(asked.trace.is_none());
        let deleted = runtime.handle_text("yes").unwrap();
        assert_eq!(deleted.reply, "Note \"buy milk\" deleted.");
        assert_eq!(calls.lock().unwrap().len(), 2);
    }

    #[test]
    fn canonicalizer_none_invalid_or_error_falls_back_to_original_ux() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let calls = install_fake_canonicalizer(&mut runtime, |input| match input {
            "xyzzy plugh" => Ok(None),
            "zork quux" => Ok(Some("banana banana".to_string())),
            "model failure" => Err("simulated timeout".to_string()),
            _ => Ok(None),
        });
        for input in ["xyzzy plugh", "zork quux", "model failure"] {
            let result = runtime.handle_text(input).unwrap();
            assert!(
                result.reply.contains("I don't know that command yet"),
                "{input}: {result:?}"
            );
        }
        assert_eq!(calls.lock().unwrap().len(), 3);

        // The existing approximate-match confirmation remains when the
        // canonicalizer declines to rewrite.
        runtime
            .handle_text("set a timer for 5 minutes to tea")
            .unwrap();
        runtime
            .handle_text("set a timer for 6 minutes to two")
            .unwrap();
        install_fake_canonicalizer(&mut runtime, |_| Ok(None));
        let asked = runtime.handle_text("Stop late this timer.").unwrap();
        assert!(
            asked.reply.contains("Did I understand you right?"),
            "{asked:?}"
        );
    }

    #[test]
    fn checker_suggests_missing_converse_semantic_groups() {
        let source = json!({
            "language_version": 1,
            "commands": [{
                "name": "add_thing",
                "action": "notes_list",
                "patterns": ["@verb_good @prep_to note"]
            }]
        })
        .to_string();
        let hints = template_hints_from_source(&source).unwrap();
        assert!(
            hints.iter().any(|hint| hint.group == "@verb_good"
                && hint.opposite == "@verb_bad"
                && hint.message.contains("opposite action/pattern")),
            "{hints:?}"
        );
        assert!(
            hints
                .iter()
                .any(|hint| hint.group == "@prep_to" && hint.opposite == "@prep_from"),
            "{hints:?}"
        );

        let covered = json!({
            "language_version": 1,
            "commands": [
                {
                    "name": "add_thing",
                    "action": "notes_list",
                    "patterns": ["@verb_good @prep_to note"]
                },
                {
                    "name": "remove_thing",
                    "action": "notes_list",
                    "patterns": ["@verb_bad @prep_from note"]
                }
            ]
        })
        .to_string();
        assert!(template_hints_from_source(&covered).unwrap().is_empty());
    }

    #[test]
    fn wasm_host_capabilities_enforce_manifest_permissions() {
        let dir = tempdir().unwrap();
        let services = HostServices::new(
            Arc::new(Mutex::new(TimerStore::new())),
            Arc::new(Mutex::new(
                NotesStore::open(dir.path().join("notes.sqlite")).unwrap(),
            )),
        );
        let notes_wasm = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/notes/package/extension.wasm");
        let mut denied =
            WasmExtension::load(&notes_wasm, Some(services.clone()), "notes", &[]).unwrap();
        let result = denied.invoke("notes_create", json!({"body": "blocked"}));
        assert!(!result.ok);
        let error = result.error.unwrap();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        assert!(
            error.message.contains("missing permission `notes.write`"),
            "{}",
            error.message
        );
        assert!(lock(&services.notes)
            .list(NotesListArgs { limit: None })
            .unwrap()["notes"]
            .as_array()
            .unwrap()
            .is_empty());

        let mut read_only = WasmExtension::load(
            &notes_wasm,
            Some(services.clone()),
            "notes",
            &["notes.read".to_string()],
        )
        .unwrap();
        let listed = read_only.invoke("notes_list", json!({}));
        assert!(listed.ok, "{:?}", listed.error);
        assert_eq!(listed.data.unwrap()["message"], "No notes in Jolla Notes.");
        let denied_write = read_only.invoke("notes_create", json!({"body": "blocked"}));
        assert_eq!(
            denied_write.error.unwrap().code,
            ErrorCode::PermissionDenied
        );

        let time_wasm = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/time/package/extension.wasm");
        let mut denied_time =
            WasmExtension::load(&time_wasm, Some(services.clone()), "time", &[]).unwrap();
        let result = denied_time.invoke("system_time", json!({}));
        assert_eq!(result.error.unwrap().code, ErrorCode::PermissionDenied);
        let mut allowed_time = WasmExtension::load(
            &time_wasm,
            Some(services.clone()),
            "time",
            &["system.read".to_string()],
        )
        .unwrap();
        let result = allowed_time.invoke("system_time", json!({}));
        assert!(result.ok, "{:?}", result.error);
        assert!(result.data.unwrap()["time"].as_str().is_some());

        let alarms_wasm = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../extensions/alarms/package/extension.wasm");
        let mut denied_alarms =
            WasmExtension::load(&alarms_wasm, Some(services.clone()), "alarms", &[]).unwrap();
        let result = denied_alarms.invoke("alarms_list", json!({}));
        assert_eq!(result.error.unwrap().code, ErrorCode::PermissionDenied);
        let mut allowed_alarms = WasmExtension::load(
            &alarms_wasm,
            Some(services.clone()),
            "alarms",
            &["alarms.read".to_string(), "alarms.write".to_string()],
        )
        .unwrap();
        let listed = allowed_alarms.invoke("alarms_list", json!({}));
        assert!(listed.ok, "{:?}", listed.error);
        assert_eq!(
            listed.data.unwrap()["message"].as_str().unwrap(),
            "No active alarms."
        );
        let woke = allowed_alarms.invoke(
            "alarms_wake",
            json!({"when": "in 5 minutes", "title": "Wake up"}),
        );
        assert!(woke.ok, "{:?}", woke.error);
        let woke_message = woke.data.unwrap()["message"].as_str().unwrap().to_string();
        assert!(
            woke_message.starts_with("Wake-up alarm set for "),
            "{woke_message}"
        );
        let mut allowed = WasmExtension::load(
            &notes_wasm,
            Some(services),
            "notes",
            &["notes.read".to_string(), "notes.write".to_string()],
        )
        .unwrap();
        let created = allowed.invoke("notes_create", json!({"body": "permission note"}));
        assert!(created.ok, "{:?}", created.error);
        assert_eq!(
            created.data.unwrap()["message"].as_str().unwrap(),
            "Note created: \"permission note\"."
        );
    }

    #[test]
    fn extension_policy_checks_own_actions_permissions_and_else_branches() {
        let source = json!({
            "language_version": 2,
            "commands": [{
                "name": "bad",
                "action": "notes_create",
                "patterns": ["hello"],
                "if": "true",
                "else": {"action": "timers_create"}
            }]
        })
        .to_string();
        let pack: RulePack = serde_json::from_str(&source).unwrap();
        let compiled = crate::rules::compile_pack("notes", &pack).unwrap();
        let manifest = ExtensionManifest {
            id: "notes".to_string(),
            name: "Notes".to_string(),
            version: "1".to_string(),
            description: String::new(),
            runtime: "wasm".to_string(),
            entry: Some("extension.wasm".to_string()),
            actions: vec!["notes_create".to_string()],
            permissions: vec!["notes.read".to_string()],
        };
        let error =
            validate_extension_policy(&manifest, &compiled, true, &BTreeMap::new()).unwrap_err();
        assert!(
            error.contains("else branch references action `timers_create`"),
            "{error}"
        );

        let different = json!({
            "language_version": 2,
            "commands": [{
                "name": "bad",
                "action": "own_action",
                "patterns": ["hello"],
                "if": "true",
                "else": {"action": "other_action"}
            }]
        })
        .to_string();
        let pack: RulePack = serde_json::from_str(&different).unwrap();
        let compiled = crate::rules::compile_pack("ext", &pack).unwrap();
        let manifest = ExtensionManifest {
            id: "ext".to_string(),
            name: "Ext".to_string(),
            version: "1".to_string(),
            description: String::new(),
            runtime: "wasm".to_string(),
            entry: Some("extension.wasm".to_string()),
            actions: vec!["own_action".to_string()],
            permissions: Vec::new(),
        };
        let error =
            validate_extension_policy(&manifest, &compiled, true, &BTreeMap::new()).unwrap_err();
        assert!(
            error.contains("else branch references action `other_action`"),
            "{error}"
        );

        let mut unknown_permission = manifest.clone();
        unknown_permission.permissions = vec!["notes.sudo".to_string()];
        let error =
            validate_extension_policy(&unknown_permission, &compiled, true, &BTreeMap::new())
                .unwrap_err();
        assert!(error.contains("unknown permission `notes.sudo`"), "{error}");
    }
}
