use serde_json::{json, Map, Value};

use crate::tool::{parse_tool_args, ErrorCode, HelpArgs, PackageMetadata, ToolError, ToolResult};

/// Runtime implementation of the required `<resource>_help` tool.
///
/// Validates arguments with the standard tool-error format and returns an actionable
/// error (listing available tools) when the optional filter does not match.
pub fn help_response(metadata: &PackageMetadata, arguments: Value) -> ToolResult {
    let id = &metadata.manifest.id;
    let help_name = format!("{id}_help");
    let args = match parse_tool_args::<HelpArgs>(&help_name, arguments) {
        Ok(args) => args,
        Err(error) => return ToolResult::failure(error),
    };
    if let Some(filter) = args.tool.as_deref() {
        let matches = metadata
            .tools
            .iter()
            .any(|tool| tool.name == filter || tool.name == format!("{id}_{filter}"));
        if !matches {
            let available = metadata
                .tools
                .iter()
                .map(|tool| tool.name.clone())
                .collect::<Vec<_>>()
                .join(", ");
            return ToolResult::failure(
                ToolError::new(
                    ErrorCode::NotFound,
                    format!(
                        "no tool matching `{filter}` in `{id}` documentation. Available `{id}` tools: {available}."
                    ),
                )
                .with_field("tool")
                .with_hint(format!(
                    "call `{help_name}` with {{}} to list all tools, or pass one of the available tool names as `tool`."
                ))
                .retryable(true),
            );
        }
    }
    ToolResult::success(json!({
        "markdown": render_help(metadata, args.tool.as_deref())
    }))
}

/// Render the generated help/documentation payload for a package.
/// This is used both by `<resource>_help` and by `mcp-lint docs`.
pub fn render_help(metadata: &PackageMetadata, tool_filter: Option<&str>) -> String {
    let manifest = &metadata.manifest;
    let mut out = String::new();

    out.push_str(&format!(
        "# {} (`{}`) v{}\n\n",
        manifest.name, manifest.id, manifest.version
    ));
    out.push_str(&format!("Contract: `{}`  \n", manifest.contract));
    out.push_str(&format!(
        "Runtime: `{}` ({})\n\n",
        manifest.runtime.as_str(),
        if manifest.architecture_summary().is_empty() {
            "no architectures declared".to_string()
        } else {
            manifest.architecture_summary()
        }
    ));

    if !manifest.description.is_empty() {
        out.push_str(&manifest.description);
        out.push_str("\n\n");
    }

    if !manifest.permissions.is_empty() {
        out.push_str("Permissions: ");
        out.push_str(
            &manifest
                .permissions
                .iter()
                .map(|p| format!("`{p}`"))
                .collect::<Vec<_>>()
                .join(", "),
        );
        out.push_str("\n\n");
    }

    let help_name = format!("{}_help", manifest.id);
    out.push_str("## Calling these tools\n\n");
    out.push_str(&format!(
        "Tool names are flat `{id}_<verb>` values, grouped under the `{id}` resource. Call `{help_name}` with `{{}}` for all docs, or with `{{\"tool\":\"<tool_name>\"}}` for one tool.\n\n",
        id = manifest.id
    ));
    out.push_str("## Errors and recovery\n\n");
    out.push_str("Every tool returns `{\"ok\":false,\"error\":{\"code\":\"...\",\"message\":\"...\",\"field\":\"...\",\"retryable\":true|false}}` on failure. The `message` includes a concrete hint.\n\n");
    out.push_str("- `missing_field` / `invalid_argument`: fix the argument named in `field` according to the schema, then retry (the call is retryable).\n");
    out.push_str("- `not_found`: the item or id does not exist or the tool is unknown. Use a listed tool/id (for example from this resource's `list` or `search` tool); do not invent ids or tool names.\n");
    out.push_str("- `permission_denied`: the required permission is not granted or the user declined. Do not retry; tell the user.\n");
    out.push_str("- `conflict`: the item changed; refresh it with `list`/`get` before retrying.\n");
    out.push_str("- `unavailable` / `failed`: an environment or plugin problem. Tell the user; do not loop retrying.\n\n");

    let tools: Vec<_> = match tool_filter {
        Some(filter) => metadata
            .tools
            .iter()
            .filter(|tool| {
                tool.name == filter || tool.name == format!("{}_{}", manifest.id, filter)
            })
            .collect(),
        None => metadata.tools.iter().collect(),
    };

    if tools.is_empty() {
        if let Some(filter) = tool_filter {
            out.push_str(&format!("No tool matching `{filter}` was found.\n"));
        } else {
            out.push_str("No tools are declared.\n");
        }
        return out;
    }

    out.push_str("## Tools\n\n");
    for tool in tools {
        out.push_str(&format!("### `{}`\n\n", tool.name));
        out.push_str(&format!("{} \n\n", tool.description));
        out.push_str(&format!(
            "Risk: `{}` · read-only: `{}` · destructive: `{}` · idempotent: `{}` · open-world: `{}`\n\n",
            tool.risk.as_str(),
            tool.read_only,
            tool.destructive,
            tool.idempotent,
            tool.open_world
        ));
        if !tool.permissions.is_empty() {
            out.push_str("Required permissions: ");
            out.push_str(
                &tool
                    .permissions
                    .iter()
                    .map(|p| format!("`{p}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            out.push_str("\n\n");
        }
        let properties = tool
            .input_schema
            .get("properties")
            .and_then(Value::as_object);
        let required: Vec<&str> = tool
            .input_schema
            .get("required")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        match properties {
            Some(properties) if !properties.is_empty() => {
                out.push_str("Arguments:\n\n");
                for (name, schema) in properties {
                    let kind = schema_type_label(schema);
                    let requirement = if required.contains(&name.as_str()) {
                        "required"
                    } else {
                        "optional"
                    };
                    let description = schema
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if description.is_empty() {
                        out.push_str(&format!("- `{name}` ({kind}, {requirement})\n"));
                    } else {
                        out.push_str(&format!(
                            "- `{name}` ({kind}, {requirement}): {description}\n"
                        ));
                    }
                }
                out.push('\n');
            }
            _ => out.push_str("Arguments: none (`{}`).\n\n"),
        }
        out.push_str(&format!(
            "Example arguments: `{}`\n\n",
            example_arguments(&tool.input_schema)
        ));
        out.push_str("Input schema:\n\n```json\n");
        out.push_str(
            &serde_json::to_string_pretty(&tool.input_schema).unwrap_or_else(|_| "{}".to_string()),
        );
        out.push_str("\n```\n\n");
    }

    out
}

fn schema_type_label(schema: &Value) -> String {
    let mut types: Vec<&str> = match schema.get("type") {
        Some(Value::String(kind)) => vec![kind.as_str()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .filter(|kind| *kind != "null")
            .collect(),
        _ => Vec::new(),
    };
    if types.is_empty() {
        types.push("any");
    }
    types.join(" | ")
}

fn example_arguments(schema: &Value) -> String {
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let properties = schema.get("properties").and_then(Value::as_object);
    let mut object = Map::new();
    for field in required {
        let property = properties.and_then(|map| map.get(field));
        object.insert(
            field.to_string(),
            property
                .map(|schema| example_value(field, schema))
                .unwrap_or_else(|| Value::String(format!("<{field}>"))),
        );
    }
    serde_json::to_string(&Value::Object(object)).unwrap_or_else(|_| "{}".to_string())
}

fn example_value(field: &str, schema: &Value) -> Value {
    if let Some(first) = schema
        .get("enum")
        .and_then(Value::as_array)
        .and_then(|values| values.first())
    {
        return first.clone();
    }
    let types = match schema.get("type") {
        Some(Value::String(kind)) => vec![kind.as_str()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .filter(|kind| *kind != "null")
            .collect(),
        _ => Vec::new(),
    };
    if types.contains(&"integer") || types.contains(&"number") {
        return json!(1);
    }
    if types.contains(&"boolean") {
        return json!(true);
    }
    if types.contains(&"array") {
        return json!([]);
    }
    if types.contains(&"object") {
        return json!({});
    }
    json!(format!("<{field}>"))
}

/// Render developer-facing Markdown docs. Currently the same content as help,
/// with a generated-file notice prepended.
pub fn render_markdown_docs(metadata: &PackageMetadata) -> String {
    let mut out = String::new();
    out.push_str("<!-- Generated by mcp-lint from package metadata; do not edit by hand. -->\n\n");
    out.push_str(&render_help(metadata, None));
    out
}
