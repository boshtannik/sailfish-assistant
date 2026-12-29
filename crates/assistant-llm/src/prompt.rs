//! Shared model-facing tool catalog formatting.
//!
//! Small local models are unreliable at discovering tools from bare schema JSON,
//! so the prompt presents the flat MCP tool names grouped by resource, includes a
//! concise argument signature, and points to `<resource>_help` for full docs.

use std::collections::BTreeMap;

use assistant_core::ToolSpec;
use serde_json::Value;

use crate::TOOL_USAGE_RULES;

pub(crate) fn system_prompt_with_tools(instructions: &str, tools: &[ToolSpec]) -> String {
    let mut prompt = String::from(instructions);
    prompt.push_str("\n\n");
    prompt.push_str(TOOL_USAGE_RULES);
    prompt.push_str("\n\n");
    prompt.push_str("Available tools (flat names `<resource>_<verb>`, grouped by resource):\n");
    prompt.push_str(&format_tool_catalog(tools));
    prompt
}

pub(crate) fn format_tool_catalog(tools: &[ToolSpec]) -> String {
    if tools.is_empty() {
        return "(none)\n".to_string();
    }
    let mut groups: BTreeMap<&str, Vec<&ToolSpec>> = BTreeMap::new();
    for tool in tools {
        let resource = if tool.resource.is_empty() {
            tool.name
                .rsplit_once('_')
                .map(|(resource, _)| resource)
                .unwrap_or(tool.name.as_str())
        } else {
            tool.resource.as_str()
        };
        groups.entry(resource).or_default().push(tool);
    }
    let mut out = String::new();
    for (resource, mut resource_tools) in groups {
        resource_tools.sort_by(|a, b| a.name.cmp(&b.name));
        out.push_str(&format!(
            "Resource `{resource}` (docs: call `{resource}_help`):\n"
        ));
        for tool in resource_tools {
            out.push_str("- `");
            out.push_str(&tool.name);
            out.push('`');
            let signature = tool_signature(tool);
            if !signature.is_empty() {
                out.push('(');
                out.push_str(&signature);
                out.push(')');
            }
            out.push_str(": ");
            out.push_str(&truncate(&tool.description, 110));
            out.push('\n');
        }
    }
    out
}

fn tool_signature(tool: &ToolSpec) -> String {
    let properties = tool
        .input_schema
        .get("properties")
        .and_then(Value::as_object);
    let Some(properties) = properties else {
        return String::new();
    };
    if properties.is_empty() {
        return String::new();
    }
    let required: Vec<&str> = tool
        .input_schema
        .get("required")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut parts = Vec::new();
    for (name, schema) in properties {
        let types = schema_types(schema);
        let mut constraints = Vec::new();
        if let Some(minimum) = schema.get("minimum").and_then(Value::as_f64) {
            constraints.push(format!(">={minimum}"));
        }
        if let Some(maximum) = schema.get("maximum").and_then(Value::as_f64) {
            constraints.push(format!("<={maximum}"));
        }
        if let Some(values) = schema.get("enum").and_then(Value::as_array) {
            let allowed = values
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("|");
            constraints.push(format!("one of {allowed}"));
        }
        let requirement = if required.contains(&name.as_str()) {
            "required"
        } else {
            "optional"
        };
        let mut part = format!("{name}: {}", types.join("|"));
        if !constraints.is_empty() {
            part.push(' ');
            part.push_str(&constraints.join(" "));
        }
        part.push_str(&format!(" [{requirement}]"));
        parts.push(part);
    }
    parts.join("; ")
}

fn schema_types(schema: &Value) -> Vec<&str> {
    let mut types: Vec<&str> = match schema.get("type") {
        Some(Value::String(kind)) => vec![kind.as_str()],
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if types.is_empty() {
        types.push("any");
    }
    types
}

fn truncate(text: &str, max_chars: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = one_line.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec(resource: &str, name: &str, schema: Value) -> ToolSpec {
        ToolSpec {
            resource: resource.to_string(),
            name: name.to_string(),
            description: "Demo tool".to_string(),
            input_schema: schema,
        }
    }

    #[test]
    fn catalog_groups_by_resource_and_renders_schema_fields() {
        let tools = vec![
            spec(
                "timers",
                "timers_create",
                json!({
                    "type": "object",
                    "properties": {
                        "title": {"type": "string", "description": "Timer title"},
                        "duration_seconds": {"type": "integer", "minimum": 0}
                    },
                    "required": ["title", "duration_seconds"]
                }),
            ),
            spec(
                "notes",
                "notes_help",
                json!({"type": "object", "properties": {"tool": {"type": ["string", "null"]}}}),
            ),
        ];
        let catalog = format_tool_catalog(&tools);
        assert!(catalog.contains("Resource `timers`"));
        assert!(catalog.contains("`timers_help`"));
        assert!(catalog.contains("`timers_create`"));
        assert!(catalog.contains("title: string [required]"));
        assert!(catalog.contains("duration_seconds: integer >=0 [required]"));
        assert!(catalog.contains("Resource `notes` (docs: call `notes_help`)"));
        assert!(catalog.contains("Resource `notes`"));
        let prompt = system_prompt_with_tools("rules", &tools);
        assert!(prompt.contains("rules"));
        assert!(prompt.contains("`<resource>_help`"));
        assert!(prompt.contains("Available tools"));
    }
}
