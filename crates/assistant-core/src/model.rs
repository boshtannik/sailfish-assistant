use std::collections::VecDeque;

use assistant_contract::ToolResult;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// Tool description passed to the model. Risk/policy metadata stays in the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// Plugin/resource id that owns this tool (for grouping and `<resource>_help`).
    pub resource: String,
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// One item in the persisted conversation/tool transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TranscriptItem {
    User(String),
    Assistant(String),
    ToolCall { name: String, arguments: Value },
    ToolResult { name: String, result: ToolResult },
}

/// Context visible to the model for the next action.
#[derive(Debug, Clone)]
pub struct ModelContext<'a> {
    pub transcript: &'a [TranscriptItem],
    pub tools: &'a [ToolSpec],
}

/// What the model proposes next. Only the core can authorize or execute it.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelAction {
    Reply(String),
    CallTool { name: String, arguments: Value },
}

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("scripted model has no remaining actions")]
    Exhausted,
    #[error("{0}")]
    Other(String),
}

pub trait Model {
    fn next_action(&mut self, context: &ModelContext<'_>) -> Result<ModelAction, ModelError>;
}

/// Deterministic model for tests and early demos.
#[derive(Debug, Default)]
pub struct ScriptedModel {
    actions: VecDeque<ModelAction>,
}

impl ScriptedModel {
    pub fn new(actions: impl IntoIterator<Item = ModelAction>) -> Self {
        Self {
            actions: actions.into_iter().collect(),
        }
    }

    pub fn remaining(&self) -> usize {
        self.actions.len()
    }
}

impl Model for ScriptedModel {
    fn next_action(&mut self, _context: &ModelContext<'_>) -> Result<ModelAction, ModelError> {
        self.actions.pop_front().ok_or(ModelError::Exhausted)
    }
}
