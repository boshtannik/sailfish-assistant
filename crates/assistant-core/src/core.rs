use assistant_contract::{ErrorCode, RiskClass, ToolError, ToolResult};
use serde_json::Value;
use thiserror::Error;

use crate::model::{Model, ModelAction, ModelContext, TranscriptItem};
use crate::plugin::PluginRegistry;

#[derive(Debug, Clone)]
pub struct ConfirmationRequest {
    pub tool_name: String,
    pub description: String,
    pub arguments: Value,
    pub risk: RiskClass,
}

pub trait ConfirmationHandler {
    fn confirm(&mut self, request: &ConfirmationRequest) -> bool;
}

/// Programmable confirmation handler for tests/demos.
#[derive(Debug, Default)]
pub struct AutoConfirm {
    pub answer: bool,
    pub requests: Vec<ConfirmationRequest>,
}

impl AutoConfirm {
    pub fn new(answer: bool) -> Self {
        Self {
            answer,
            requests: Vec::new(),
        }
    }
}

impl ConfirmationHandler for AutoConfirm {
    fn confirm(&mut self, request: &ConfirmationRequest) -> bool {
        self.requests.push(request.clone());
        self.answer
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AuditEvent {
    UserMessage(String),
    AssistantReply(String),
    ToolCall { name: String, arguments: Value },
    ConfirmationRequested { name: String, risk: RiskClass },
    ConfirmationResult { name: String, approved: bool },
    ToolResult { name: String, ok: bool },
}

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("model error: {0}")]
    Model(String),
    #[error("turn exceeded the maximum of {0} model steps")]
    StepLimit(usize),
}

pub struct Core {
    registry: PluginRegistry,
    transcript: Vec<TranscriptItem>,
    audit: Vec<AuditEvent>,
    max_steps: usize,
}

impl Core {
    pub fn new(registry: PluginRegistry) -> Self {
        Self {
            registry,
            transcript: Vec::new(),
            audit: Vec::new(),
            max_steps: 8,
        }
    }

    pub fn with_max_steps(mut self, max_steps: usize) -> Self {
        self.max_steps = max_steps;
        self
    }

    pub fn registry(&self) -> &PluginRegistry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut PluginRegistry {
        &mut self.registry
    }

    pub fn transcript(&self) -> &[TranscriptItem] {
        &self.transcript
    }

    pub fn audit(&self) -> &[AuditEvent] {
        &self.audit
    }

    /// Process one user turn: model proposes actions, core authorizes and executes tools.
    pub fn handle_user_message(
        &mut self,
        model: &mut dyn Model,
        user_text: &str,
        confirmation: &mut dyn ConfirmationHandler,
    ) -> Result<String, CoreError> {
        self.transcript
            .push(TranscriptItem::User(user_text.to_string()));
        self.audit
            .push(AuditEvent::UserMessage(user_text.to_string()));

        for _ in 0..self.max_steps {
            let action = {
                let tools = self.registry.tool_specs();
                let context = ModelContext {
                    transcript: &self.transcript,
                    tools: &tools,
                };
                model
                    .next_action(&context)
                    .map_err(|error| CoreError::Model(error.to_string()))?
            };

            match action {
                ModelAction::Reply(text) => {
                    self.transcript
                        .push(TranscriptItem::Assistant(text.clone()));
                    self.audit.push(AuditEvent::AssistantReply(text.clone()));
                    return Ok(text);
                }
                ModelAction::CallTool { name, arguments } => {
                    self.transcript.push(TranscriptItem::ToolCall {
                        name: name.clone(),
                        arguments: arguments.clone(),
                    });
                    self.audit.push(AuditEvent::ToolCall {
                        name: name.clone(),
                        arguments: arguments.clone(),
                    });

                    let result = self.dispatch_tool(&name, arguments, confirmation);
                    self.audit.push(AuditEvent::ToolResult {
                        name: name.clone(),
                        ok: result.ok,
                    });
                    self.transcript
                        .push(TranscriptItem::ToolResult { name, result });
                }
            }
        }

        Err(CoreError::StepLimit(self.max_steps))
    }

    fn dispatch_tool(
        &mut self,
        name: &str,
        arguments: Value,
        confirmation: &mut dyn ConfirmationHandler,
    ) -> ToolResult {
        let Some(tool) = self.registry.tool(name).cloned() else {
            return ToolResult::failure(ToolError::new(
                ErrorCode::NotFound,
                format!("unknown tool `{name}`"),
            ));
        };

        // 1. Capability/permission check.
        for permission in &tool.permissions {
            if !self.registry.is_permission_granted(name, permission) {
                return ToolResult::failure(
                    ToolError::new(
                        ErrorCode::PermissionDenied,
                        format!("missing capability permission `{permission}` for `{name}`"),
                    )
                    .retryable(false),
                );
            }
        }

        // 2. Risk-based confirmation (write tools do not prompt by default).
        let needs_confirmation = tool.risk == RiskClass::Dangerous || tool.destructive;
        if needs_confirmation {
            let request = ConfirmationRequest {
                tool_name: name.to_string(),
                description: tool.description.clone(),
                arguments: arguments.clone(),
                risk: tool.risk,
            };
            self.audit.push(AuditEvent::ConfirmationRequested {
                name: name.to_string(),
                risk: tool.risk,
            });
            let approved = confirmation.confirm(&request);
            self.audit.push(AuditEvent::ConfirmationResult {
                name: name.to_string(),
                approved,
            });
            if !approved {
                return ToolResult::failure(
                    ToolError::new(ErrorCode::PermissionDenied, "user declined confirmation")
                        .retryable(false),
                );
            }
        }

        // 3. Plugin validates and executes.
        self.registry.call(name, arguments)
    }
}
