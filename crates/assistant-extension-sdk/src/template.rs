//! Typed Rust builder for extension templates.
//!
//! Extension crates define their templates in Rust with these builders and
//! export the resulting JSON inside their WASM module; the host compiler
//! parses/validates that JSON into its RulePack.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const RULE_LANGUAGE_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Number {
    Singular,
    Plural,
    Mass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Animacy {
    Animate,
    Inanimate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct WordFeatures {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vowel_sound: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animacy: Option<Animacy>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ElseBranchSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub arguments: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommandSpec {
    pub name: String,
    pub action: String,
    pub patterns: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub arguments: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    #[serde(default, rename = "if", skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    #[serde(default, rename = "else", skip_serializing_if = "Option::is_none")]
    pub else_branch: Option<ElseBranchSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RulePackSpec {
    pub language_version: u32,
    pub locale: String,
    pub lexicons: BTreeMap<String, Vec<String>>,
    pub macros: BTreeMap<String, String>,
    pub definitions: BTreeMap<String, Value>,
    pub features: BTreeMap<String, WordFeatures>,
    pub commands: Vec<CommandSpec>,
}

impl Default for RulePackSpec {
    fn default() -> Self {
        Self {
            language_version: RULE_LANGUAGE_VERSION,
            locale: String::new(),
            lexicons: BTreeMap::new(),
            macros: BTreeMap::new(),
            definitions: BTreeMap::new(),
            features: BTreeMap::new(),
            commands: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CommandBuilder {
    name: String,
    action: String,
    patterns: Vec<String>,
    arguments: BTreeMap<String, String>,
    reply: Option<String>,
    condition: Option<String>,
    else_branch: Option<ElseBranchSpec>,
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

    pub fn condition(mut self, condition: impl Into<String>) -> Self {
        self.condition = Some(condition.into());
        self
    }

    pub fn otherwise(mut self, branch: ElseBranchSpec) -> Self {
        self.else_branch = Some(branch);
        self
    }

    fn build(self) -> CommandSpec {
        CommandSpec {
            name: self.name,
            action: self.action,
            patterns: self.patterns,
            arguments: self.arguments,
            reply: self.reply,
            condition: self.condition,
            else_branch: self.else_branch,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RulePackBuilder {
    language_version: u32,
    locale: String,
    lexicons: BTreeMap<String, Vec<String>>,
    macros: BTreeMap<String, String>,
    definitions: BTreeMap<String, Value>,
    features: BTreeMap<String, WordFeatures>,
    commands: Vec<CommandSpec>,
}

impl RulePackBuilder {
    pub fn new(language_version: u32, locale: impl Into<String>) -> Self {
        Self {
            language_version,
            locale: locale.into(),
            lexicons: BTreeMap::new(),
            macros: BTreeMap::new(),
            definitions: BTreeMap::new(),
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

    pub fn definition(mut self, name: impl Into<String>, value: Value) -> Self {
        self.definitions.insert(name.into(), value);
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

    pub fn build(self) -> RulePackSpec {
        RulePackSpec {
            language_version: self.language_version,
            locale: self.locale,
            lexicons: self.lexicons,
            macros: self.macros,
            definitions: self.definitions,
            features: self.features,
            commands: self.commands,
        }
    }
}

pub fn inanimate_number(number: Number, vowel_sound: bool) -> WordFeatures {
    WordFeatures {
        number: Some(number),
        vowel_sound: Some(vowel_sound),
        animacy: Some(Animacy::Inanimate),
    }
}
