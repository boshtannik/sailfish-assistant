use std::collections::{BTreeMap, HashSet};

use assistant_contract::{
    has_errors, validate_package, ErrorCode, PackageMetadata, Plugin, ToolError, ToolMetadata,
    ToolResult,
};
use serde_json::Value;
use thiserror::Error;

use crate::model::ToolSpec;

#[derive(Debug, Error)]
pub enum RegistryError {
    #[error("package failed contract validation: {0}")]
    InvalidContract(String),
    #[error("plugin id `{0}` is already registered")]
    DuplicatePlugin(String),
    #[error("tool `{0}` is already registered")]
    DuplicateTool(String),
    #[error("cannot grant unknown permission `{0}`")]
    UnknownGrantPermission(String),
}

#[derive(Debug, Clone, Copy)]
struct ToolLocation {
    plugin_index: usize,
    tool_index: usize,
}

struct RegisteredPlugin {
    plugin: Box<dyn Plugin>,
    metadata: PackageMetadata,
    granted_permissions: HashSet<String>,
}

pub struct PluginRegistry {
    plugins: Vec<RegisteredPlugin>,
    tools: BTreeMap<String, ToolLocation>,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self {
            plugins: Vec::new(),
            tools: BTreeMap::new(),
        }
    }

    /// Register a plugin with an explicit subset of its declared permissions granted.
    pub fn register(
        &mut self,
        mut plugin: Box<dyn Plugin>,
        granted_permissions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<(), RegistryError> {
        let metadata = plugin.metadata();
        let diagnostics = validate_package(&metadata, None);
        if has_errors(&diagnostics) {
            let details = diagnostics
                .iter()
                .filter(|d| d.severity == assistant_contract::Severity::Error)
                .map(|d| format!("{}: {} ({})", d.path, d.message, d.code))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(RegistryError::InvalidContract(details));
        }

        let plugin_id = metadata.manifest.id.clone();
        if self
            .plugins
            .iter()
            .any(|p| p.metadata.manifest.id == plugin_id)
        {
            return Err(RegistryError::DuplicatePlugin(plugin_id));
        }

        for tool in &metadata.tools {
            if self.tools.contains_key(&tool.name) {
                return Err(RegistryError::DuplicateTool(tool.name.clone()));
            }
        }

        let manifest_permissions: HashSet<&str> = metadata
            .manifest
            .permissions
            .iter()
            .map(String::as_str)
            .collect();
        let mut granted = HashSet::new();
        for permission in granted_permissions {
            let permission = permission.into();
            if !manifest_permissions.contains(permission.as_str()) {
                return Err(RegistryError::UnknownGrantPermission(permission));
            }
            granted.insert(permission);
        }
        let granted_vec: Vec<String> = granted.iter().cloned().collect();
        plugin.set_granted_permissions(&granted_vec);

        let plugin_index = self.plugins.len();
        for (tool_index, tool) in metadata.tools.iter().enumerate() {
            self.tools.insert(
                tool.name.clone(),
                ToolLocation {
                    plugin_index,
                    tool_index,
                },
            );
        }
        self.plugins.push(RegisteredPlugin {
            plugin,
            metadata,
            granted_permissions: granted,
        });
        Ok(())
    }

    /// Prototype/development helper: grant every permission declared by the manifest.
    pub fn register_with_all_permissions(
        &mut self,
        plugin: Box<dyn Plugin>,
    ) -> Result<(), RegistryError> {
        let granted = plugin.metadata().manifest.permissions.clone();
        self.register(plugin, granted)
    }

    pub fn tool(&self, name: &str) -> Option<&ToolMetadata> {
        let location = self.tools.get(name)?;
        self.plugins
            .get(location.plugin_index)?
            .metadata
            .tools
            .get(location.tool_index)
    }

    pub fn is_permission_granted(&self, tool_name: &str, permission: &str) -> bool {
        let Some(location) = self.tools.get(tool_name) else {
            return false;
        };
        let Some(plugin) = self.plugins.get(location.plugin_index) else {
            return false;
        };
        plugin.granted_permissions.contains(permission)
    }

    pub fn tool_specs(&self) -> Vec<ToolSpec> {
        let mut specs = self
            .plugins
            .iter()
            .flat_map(|plugin| {
                let resource = plugin.metadata.manifest.id.clone();
                plugin.metadata.tools.iter().map(move |tool| ToolSpec {
                    resource: resource.clone(),
                    name: tool.name.clone(),
                    description: tool.description.clone(),
                    input_schema: tool.input_schema.clone(),
                })
            })
            .collect::<Vec<_>>();
        specs.sort_by(|a, b| a.name.cmp(&b.name));
        specs
    }

    /// Compact, resource-grouped list of available tools for model-readable errors.
    pub fn available_tool_summary(&self) -> String {
        let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for plugin in &self.plugins {
            let resource = plugin.metadata.manifest.id.as_str();
            groups
                .entry(resource)
                .or_default()
                .extend(plugin.metadata.tools.iter().map(|tool| tool.name.as_str()));
        }
        if groups.is_empty() {
            return "(none)".to_string();
        }
        groups
            .into_iter()
            .map(|(resource, mut names)| {
                names.sort_unstable();
                format!("{resource}: {}", names.join(", "))
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Standard actionable error for a tool name that is not registered.
    pub fn unknown_tool_result(&self, tool_name: &str) -> ToolResult {
        ToolResult::failure(
            ToolError::new(
                ErrorCode::NotFound,
                format!(
                    "unknown tool `{tool_name}`. Available tools: {}.",
                    self.available_tool_summary()
                ),
            )
            .with_hint(
                "use a listed tool; call the relevant `<resource>_help` tool for usage and examples; or tell the user the requested action is not supported. Do not invent tool names.",
            )
            .retryable(false),
        )
    }

    pub fn call(&mut self, tool_name: &str, arguments: Value) -> ToolResult {
        let Some(location) = self.tools.get(tool_name).copied() else {
            return self.unknown_tool_result(tool_name);
        };
        let Some(plugin) = self.plugins.get_mut(location.plugin_index) else {
            return ToolResult::failure(
                ToolError::new(
                    ErrorCode::Unavailable,
                    format!("plugin for tool `{tool_name}` is not loaded."),
                )
                .with_hint(
                    "tell the user the plugin is unavailable and should be reinstalled or re-enabled; do not retry the same call.",
                ),
            );
        };
        // Keep the tool location index check meaningful if a plugin's tool list is malformed.
        if plugin.metadata.tools.get(location.tool_index).is_none() {
            return ToolResult::failure(
                ToolError::new(
                    ErrorCode::Unavailable,
                    format!("tool `{tool_name}` metadata is missing."),
                )
                .with_hint(
                    "tell the user the plugin is misconfigured and should be reinstalled; do not retry the same call.",
                ),
            );
        }
        plugin.plugin.call(tool_name, arguments)
    }

    pub fn plugin_metadata(&self, plugin_id: &str) -> Option<&PackageMetadata> {
        self.plugins
            .iter()
            .find(|p| p.metadata.manifest.id == plugin_id)
            .map(|p| &p.metadata)
    }

    /// All loaded plugin metadata sorted by resource id (built-ins + installed packages).
    pub fn package_metadata_list(&self) -> Vec<&PackageMetadata> {
        let mut metas: Vec<&PackageMetadata> =
            self.plugins.iter().map(|plugin| &plugin.metadata).collect();
        metas.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        metas
    }
}
