//! Experimental typed Rust builder for rule packs/templates.
//!
//! Goal: make Rust code the source of truth for templates (names, actions,
//! patterns, features) with compile-time checked constants/enums, exporting
//! TOML only as an optional interchange format.

use std::collections::BTreeMap;

use crate::grammar::{FeatureTable, WordFeatures};
use crate::rules::{CommandRule, RulePack};

#[derive(Debug, Clone, Default)]
pub struct CommandBuilder {
    name: String,
    action: String,
    patterns: Vec<String>,
    arguments: BTreeMap<String, String>,
    reply: Option<String>,
}

impl CommandBuilder {
    pub fn new(name: impl Into<String>, action: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            action: action.into(),
            ..Self::default()
        }
    }

    pub fn patterns(mut self, patterns: &[&str]) -> Self {
        self.patterns = patterns
            .iter()
            .map(|pattern| (*pattern).to_string())
            .collect();
        self
    }

    pub fn arguments(mut self, arguments: &[(&str, &str)]) -> Self {
        self.arguments = arguments
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect();
        self
    }

    pub fn reply(mut self, reply: impl Into<String>) -> Self {
        self.reply = Some(reply.into());
        self
    }

    fn build(self) -> CommandRule {
        CommandRule {
            name: self.name,
            action: self.action,
            patterns: self.patterns,
            arguments: self.arguments,
            reply: self.reply,
            condition: None,
            else_branch: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RulePackBuilder {
    language_version: u32,
    locale: String,
    lexicons: BTreeMap<String, Vec<String>>,
    macros: BTreeMap<String, String>,
    features: FeatureTable,
    commands: Vec<CommandRule>,
}

impl RulePackBuilder {
    pub fn new(language_version: u32, locale: impl Into<String>) -> Self {
        Self {
            language_version,
            locale: locale.into(),
            lexicons: BTreeMap::new(),
            macros: BTreeMap::new(),
            features: BTreeMap::new(),
            commands: Vec::new(),
        }
    }

    pub fn lexicon(mut self, name: impl Into<String>, entries: &[&str]) -> Self {
        self.lexicons.insert(
            name.into(),
            entries.iter().map(|entry| (*entry).to_string()).collect(),
        );
        self
    }

    pub fn macro_(mut self, name: impl Into<String>, fragment: impl Into<String>) -> Self {
        self.macros.insert(name.into(), fragment.into());
        self
    }

    pub fn feature(mut self, word: impl Into<String>, features: WordFeatures) -> Self {
        self.features.insert(word.into(), features);
        self
    }

    pub fn command(mut self, command: CommandBuilder) -> Self {
        self.commands.push(command.build());
        self
    }

    pub fn build(self) -> RulePack {
        RulePack {
            language_version: self.language_version,
            locale: self.locale,
            lexicons: self.lexicons,
            macros: self.macros,
            definitions: BTreeMap::new(),
            features: self.features,
            commands: self.commands,
        }
    }
}
