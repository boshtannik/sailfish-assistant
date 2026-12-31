//! On-device GGUF inference using pure-Rust `candle`.
//!
//! Supports the Qwen2/2.5 and Llama quantized GGUF architectures used by the
//! downloadable models in the GUI. Generation is greedy with a strict JSON
//! action protocol, matching the other local model adapters.

use std::fs::File;
use std::path::PathBuf;

use assistant_core::{Model, ModelAction, ModelContext, ModelError, ToolSpec, TranscriptItem};
use candle_core::quantized::gguf_file;
use candle_core::quantized::tokenizer::TokenizerFromGguf;
use candle_core::{Device, IndexOp, Tensor};
use candle_transformers::models::{quantized_llama, quantized_qwen2};
use serde_json::{json, Value};
use thiserror::Error;
use tokenizers::Tokenizer;

const ACTION_KEY_TYPE: &str = "type";
const ACTION_KEY_NAME: &str = "name";
const ACTION_KEY_TOOL: &str = "tool";
const ACTION_KEY_ARGUMENTS: &str = "arguments";
const ACTION_KEY_TEXT: &str = "text";
const ACTION_KEY_REPLY: &str = "reply";
const ACTION_TOOL_CALL: &str = "tool_call";
const ACTION_REPLY: &str = "reply";

const DEFAULT_N_CTX: usize = 4096;
const DEFAULT_MAX_TOKENS: usize = 128;
const MAX_PROMPT_TOKENS: usize = 1024;

const DEFAULT_SYSTEM_INSTRUCTIONS: &str = "\
You are a private local assistant on Sailfish OS. Reply with ONLY one JSON object per turn.\n\
Tool call: {\"type\":\"tool_call\",\"name\":\"<tool_name>\",\"arguments\":{...}}\n\
Reply: {\"type\":\"reply\",\"text\":\"...\"}\n\
Example: User: Set a timer for 5 minutes.\n\
Assistant: {\"type\":\"tool_call\",\"name\":\"timers_create\",\"arguments\":{\"title\":\"Timer\",\"duration_seconds\":300}}\n\
Tool result: {\"ok\":true,\"data\":{\"timer\":{\"id\":\"timed:1\"}}}\n\
Assistant: {\"type\":\"reply\",\"text\":\"Timer set.\"}\n\
Use tools for actions; never claim success without a tool call; ask if required info is missing; answer in English; keep replies short.";

#[derive(Debug, Error)]
pub enum CandleSetupError {
    #[error("could not open model `{path}`: {message}")]
    Open { path: String, message: String },
    #[error("invalid GGUF model `{path}`: {message}")]
    Gguf { path: String, message: String },
    #[error("unsupported model architecture `{0}` (supported: qwen2, llama)")]
    UnsupportedArchitecture(String),
    #[error("tokenizer error: {0}")]
    Tokenizer(String),
}

#[derive(Debug, Clone)]
pub struct CandleConfig {
    pub model_path: PathBuf,
    pub n_ctx: usize,
    pub max_tokens: usize,
    pub system_instructions: String,
}

impl CandleConfig {
    pub fn new(model_path: impl Into<PathBuf>) -> Self {
        Self {
            model_path: model_path.into(),
            n_ctx: DEFAULT_N_CTX,
            max_tokens: DEFAULT_MAX_TOKENS,
            system_instructions: DEFAULT_SYSTEM_INSTRUCTIONS.to_string(),
        }
    }
}

enum Weights {
    Qwen2(quantized_qwen2::ModelWeights),
    Llama(quantized_llama::ModelWeights),
}

impl Weights {
    fn clear_kv_cache(&mut self) {
        match self {
            Weights::Qwen2(model) => model.clear_kv_cache(),
            Weights::Llama(model) => model.clear_kv_cache(),
        }
    }

    fn forward(&mut self, input: &Tensor, index_pos: usize) -> candle_core::Result<Tensor> {
        match self {
            Weights::Qwen2(model) => model.forward(input, index_pos),
            Weights::Llama(model) => model.forward(input, index_pos),
        }
    }
}

/// Local GGUF model loaded into memory with `candle`.
pub struct CandleModel {
    tokenizer: Tokenizer,
    weights: Weights,
    stop_tokens: Vec<u32>,
    config: CandleConfig,
}

impl CandleModel {
    pub fn new(config: CandleConfig) -> Result<Self, CandleSetupError> {
        let path = config.model_path.display().to_string();
        let mut file = File::open(&config.model_path).map_err(|error| CandleSetupError::Open {
            path: path.clone(),
            message: error.to_string(),
        })?;
        let content =
            gguf_file::Content::read(&mut file).map_err(|error| CandleSetupError::Gguf {
                path: path.clone(),
                message: error.to_string(),
            })?;
        let architecture = content
            .metadata
            .get("general.architecture")
            .and_then(|value| value.to_string().ok())
            .cloned()
            .unwrap_or_default();

        let tokenizer = Tokenizer::from_gguf(&content)
            .map_err(|error| CandleSetupError::Tokenizer(error.to_string()))?;
        let mut stop_tokens = Vec::new();
        if let Some(eos) = content
            .metadata
            .get("tokenizer.ggml.eos_token_id")
            .and_then(|value| value.to_u32().ok())
        {
            stop_tokens.push(eos);
        }
        for token in ["<|im_end|>", "<|endoftext|>", "</s>"] {
            if let Some(id) = tokenizer.token_to_id(token) {
                if !stop_tokens.contains(&id) {
                    stop_tokens.push(id);
                }
            }
        }
        let device = Device::Cpu;
        let weights = match architecture.as_str() {
            "qwen2" => Weights::Qwen2(
                quantized_qwen2::ModelWeights::from_gguf(content, &mut file, &device).map_err(
                    |error| CandleSetupError::Gguf {
                        path: path.clone(),
                        message: error.to_string(),
                    },
                )?,
            ),
            "llama" => Weights::Llama(
                quantized_llama::ModelWeights::from_gguf(content, &mut file, &device).map_err(
                    |error| CandleSetupError::Gguf {
                        path: path.clone(),
                        message: error.to_string(),
                    },
                )?,
            ),
            other => return Err(CandleSetupError::UnsupportedArchitecture(other.to_string())),
        };
        Ok(Self {
            tokenizer,
            weights,
            stop_tokens,
            config,
        })
    }

    pub fn config(&self) -> &CandleConfig {
        &self.config
    }

    fn build_prompt(&self, context: &ModelContext<'_>) -> String {
        let system = system_prompt(&self.config.system_instructions, context.tools);
        let transcript = context.transcript;
        // Keep the prompt bounded by dropping oldest entries if necessary.
        let max_prompt_tokens = self
            .config
            .n_ctx
            .saturating_sub(self.config.max_tokens + 16)
            .min(MAX_PROMPT_TOKENS);
        let mut start = 0;
        loop {
            let prompt = render_chatml(&system, &transcript[start..]);
            match self.tokenizer.encode(prompt.as_str(), false) {
                Ok(encoding) => {
                    if encoding.len() <= max_prompt_tokens || start + 1 >= transcript.len() {
                        return prompt;
                    }
                }
                Err(_) => return prompt,
            }
            start += 1;
        }
    }

    /// Generate free-form text for a single user message using the configured
    /// system instructions. Used by optional utilities such as the canonicalizer
    /// proxy prototype; does not parse the result as a JSON action.
    pub fn generate_text(&mut self, user_message: &str) -> Result<String, ModelError> {
        let mut prompt = String::new();
        prompt.push_str("<|im_start|>system\n");
        prompt.push_str(&self.config.system_instructions);
        prompt.push_str("<|im_end|>\n<|im_start|>user\n");
        prompt.push_str(user_message);
        prompt.push_str("<|im_end|>\n<|im_start|>assistant\n");
        self.generate_with_stop(&prompt, |text| {
            text.contains('\n') || text.trim_end().ends_with('.')
        })
    }

    fn generate(&mut self, prompt: &str) -> Result<String, ModelError> {
        self.generate_with_stop(prompt, complete_json_object)
    }

    fn generate_with_stop<F>(&mut self, prompt: &str, should_stop: F) -> Result<String, ModelError>
    where
        F: Fn(&str) -> bool,
    {
        let tokens = self
            .tokenizer
            .encode(prompt, false)
            .map_err(|error| ModelError::Other(format!("tokenize prompt: {error}")))?
            .get_ids()
            .to_vec();
        if tokens.is_empty() {
            return Err(ModelError::Other("empty prompt".to_string()));
        }
        if std::env::var_os("SAILFISH_ASSISTANT_DEBUG_LLM").is_some() {
            eprintln!(
                "[candle] prompt_tokens={} max_tokens={}",
                tokens.len(),
                self.config.max_tokens
            );
        }
        let max_prompt = self.config.n_ctx.saturating_sub(self.config.max_tokens);
        if tokens.len() > max_prompt {
            return Err(ModelError::Other(format!(
                "prompt is {} tokens; model context allows {}",
                tokens.len(),
                max_prompt
            )));
        }

        let device = Device::Cpu;
        self.weights.clear_kv_cache();
        let input = Tensor::new(tokens.as_slice(), &device)
            .and_then(|tensor| tensor.unsqueeze(0))
            .map_err(|error| ModelError::Other(format!("prompt tensor: {error}")))?;
        let logits = self
            .weights
            .forward(&input, 0)
            .map_err(|error| ModelError::Other(format!("model forward: {error}")))?;
        let mut next = logits
            .i(0)
            .and_then(|row| row.argmax(0))
            .and_then(|token| token.to_scalar::<u32>())
            .map_err(|error| ModelError::Other(format!("sample next token: {error}")))?;
        let mut output = Vec::new();
        for (step, position) in (tokens.len()..).take(self.config.max_tokens).enumerate() {
            if self.stop_tokens.contains(&next) {
                break;
            }
            output.push(next);
            // Stop as soon as the JSON action object is complete; tiny models
            // otherwise keep babbling until max_tokens, wasting seconds.
            if step >= 3 {
                if let Ok(partial) = self.tokenizer.decode(&output, true) {
                    if should_stop(&partial) {
                        break;
                    }
                }
            }
            let input = Tensor::new(&[next], &device)
                .and_then(|tensor| tensor.unsqueeze(0))
                .map_err(|error| ModelError::Other(format!("token tensor: {error}")))?;
            let logits = self
                .weights
                .forward(&input, position)
                .map_err(|error| ModelError::Other(format!("model forward: {error}")))?;
            next = logits
                .i(0)
                .and_then(|row| row.argmax(0))
                .and_then(|token| token.to_scalar::<u32>())
                .map_err(|error| ModelError::Other(format!("sample next token: {error}")))?;
        }
        self.tokenizer
            .decode(&output, true)
            .map_err(|error| ModelError::Other(format!("decode output: {error}")))
    }
}

impl Model for CandleModel {
    fn next_action(&mut self, context: &ModelContext<'_>) -> Result<ModelAction, ModelError> {
        let prompt = self.build_prompt(context);
        let output = self.generate(&prompt)?;
        if std::env::var_os("SAILFISH_ASSISTANT_DEBUG_LLM").is_some() {
            eprintln!("[candle raw output] {output}");
        }
        Ok(parse_action(&output))
    }
}

fn render_chatml(system: &str, transcript: &[TranscriptItem]) -> String {
    let mut prompt = String::new();
    prompt.push_str("<|im_start|>system\n");
    prompt.push_str(system);
    prompt.push_str("<|im_end|>\n");
    for item in transcript {
        match item {
            TranscriptItem::User(text) => {
                prompt.push_str("<|im_start|>user\n");
                prompt.push_str(text);
                prompt.push_str("<|im_end|>\n");
            }
            TranscriptItem::Assistant(text) => {
                prompt.push_str("<|im_start|>assistant\n");
                prompt.push_str(text);
                prompt.push_str("<|im_end|>\n");
            }
            TranscriptItem::ToolCall { name, arguments } => {
                let content = json!({
                    "type": "tool_call",
                    "name": name,
                    "arguments": arguments,
                });
                prompt.push_str("<|im_start|>assistant\n");
                prompt.push_str(&content.to_string());
                prompt.push_str("<|im_end|>\n");
            }
            TranscriptItem::ToolResult { name, result } => {
                prompt.push_str("<|im_start|>user\n");
                prompt.push_str(&crate::format_tool_result_for_model(name, result));
                prompt.push_str("<|im_end|>\n");
            }
        }
    }
    prompt.push_str("<|im_start|>assistant\n");
    prompt
}

fn system_prompt(instructions: &str, tools: &[ToolSpec]) -> String {
    crate::prompt::system_prompt_with_tools(instructions, tools)
}

/// True when `text` contains a complete JSON object starting at the first `{`.
fn complete_json_object(text: &str) -> bool {
    let trimmed = text.trim_start();
    if !trimmed.starts_with('{') {
        return false;
    }
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for ch in trimmed.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn parse_action(output: &str) -> ModelAction {
    let trimmed = output.trim();
    let candidate = trimmed
        .find('{')
        .and_then(|start| trimmed.rfind('}').map(|end| &trimmed[start..=end]));
    if let Some(candidate) = candidate {
        if let Ok(value) = serde_json::from_str::<Value>(candidate) {
            let kind = value.get(ACTION_KEY_TYPE).and_then(Value::as_str);
            let tool_name = value
                .get(ACTION_KEY_NAME)
                .and_then(Value::as_str)
                .or_else(|| value.get(ACTION_KEY_TOOL).and_then(Value::as_str))
                .or_else(|| match kind {
                    Some(kind) if kind != ACTION_REPLY && kind != ACTION_TOOL_CALL => Some(kind),
                    _ => None,
                });
            let has_tool_key = value.get(ACTION_KEY_TOOL).is_some();
            if kind == Some(ACTION_TOOL_CALL)
                || has_tool_key
                || (value.get(ACTION_KEY_ARGUMENTS).is_some() && tool_name.is_some())
            {
                if let Some(name) = tool_name {
                    let arguments = value
                        .get(ACTION_KEY_ARGUMENTS)
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    let arguments = match arguments {
                        Value::String(raw) => {
                            serde_json::from_str(&raw).unwrap_or(Value::String(raw))
                        }
                        other => other,
                    };
                    return ModelAction::CallTool {
                        name: name.to_string(),
                        arguments,
                    };
                }
            }
            if let Some(text) = value
                .get(ACTION_KEY_TEXT)
                .or_else(|| value.get(ACTION_KEY_REPLY))
                .and_then(Value::as_str)
            {
                return ModelAction::Reply(text.to_string());
            }
        }
    }
    // If the model wrapped a reply without JSON, strip any accidental code fence.
    let plain = trimmed
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    ModelAction::Reply(plain.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use assistant_core::ToolSpec;

    fn tool(name: &str) -> ToolSpec {
        ToolSpec {
            resource: name.split('_').next().unwrap_or("demo").to_string(),
            name: name.to_string(),
            description: "Demo tool".to_string(),
            input_schema: json!({"type": "object", "properties": {}, "additionalProperties": false}),
        }
    }

    #[test]
    fn parses_tool_call_and_reply() {
        assert_eq!(
            parse_action(
                r#"{"type":"tool_call","name":"timers_create","arguments":{"title":"Tea","duration_seconds":60}}"#
            ),
            ModelAction::CallTool {
                name: "timers_create".into(),
                arguments: json!({"title": "Tea", "duration_seconds": 60}),
            }
        );
        assert_eq!(
            parse_action(r#"{"type":"reply","text":"Done."}"#),
            ModelAction::Reply("Done.".into())
        );
        assert_eq!(
            parse_action(r#"{"tool":"notes_create","arguments":{"body":"buy milk"}}"#),
            ModelAction::CallTool {
                name: "notes_create".into(),
                arguments: json!({"body": "buy milk"}),
            }
        );
        assert_eq!(
            parse_action("Just a plain answer."),
            ModelAction::Reply("Just a plain answer.".into())
        );
    }

    #[test]
    fn detects_complete_json_object_early_stop() {
        assert!(complete_json_object(r#"{"type":"reply","text":"Привет"}"#));
        assert!(!complete_json_object(r#"{"type":"reply","text":"При"#));
        assert!(!complete_json_object("plain text"));
        assert!(complete_json_object(
            r#"{"type":"tool_call","arguments":{"text":"a } brace"}}"#
        ));
    }

    #[test]
    fn chatml_contains_tool_schema_and_tool_result() {
        let prompt = render_chatml(
            &system_prompt("rules", &[tool("timers_create")]),
            &[
                TranscriptItem::User("timer please".into()),
                TranscriptItem::ToolCall {
                    name: "timers_create".into(),
                    arguments: json!({"title": "Tea"}),
                },
            ],
        );
        assert!(prompt.contains("<|im_start|>system"));
        assert!(prompt.contains("timers_create"));
        assert!(prompt.contains("Resource `timers`"));
        assert!(prompt.contains("timers_help"));
        assert!(prompt.contains("<resource>_help"));
        assert!(prompt.contains("retryable"));
        assert!(prompt.contains("\"type\":\"tool_call\""));
        assert!(prompt.ends_with("<|im_start|>assistant\n"));
    }

    #[test]
    #[ignore = "requires SA_TEST_GGUF pointing to a local Qwen2 GGUF model"]
    fn smoke_generates_with_local_gguf() {
        let path = std::env::var("SA_TEST_GGUF").expect("SA_TEST_GGUF");
        let mut model = CandleModel::new(CandleConfig::new(path)).unwrap();
        let tools = vec![tool("timers_create")];
        let transcript = Vec::new();
        // Ensure the struct can be moved to a worker thread.
        let output = std::thread::spawn(move || {
            let context = ModelContext {
                transcript: &transcript,
                tools: &tools,
            };
            model.next_action(&context).unwrap()
        })
        .join()
        .unwrap();
        assert!(matches!(output, ModelAction::Reply(_)));
    }
}
