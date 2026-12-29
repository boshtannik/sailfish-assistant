use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Runtime required by a plugin package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    Wasm,
    Native,
}

impl Runtime {
    pub fn as_str(self) -> &'static str {
        match self {
            Runtime::Wasm => "wasm",
            Runtime::Native => "native",
        }
    }
}

/// Package manifest. Mirrors the `mcp.toml` draft in `docs/MCP_CONTRACT.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub contract: String,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub runtime: Runtime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default)]
    pub architectures: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bins: BTreeMap<String, String>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

impl Manifest {
    /// Parse `mcp.toml` manifest text with the strict manifest schema.
    pub fn from_toml_str(input: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(input)
    }

    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        runtime: Runtime,
        architectures: impl IntoIterator<Item = impl Into<String>>,
        permissions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            contract: crate::CONTRACT_VERSION.to_string(),
            id: id.into(),
            name: name.into(),
            version: "0.1.0".to_string(),
            description: String::new(),
            license: Some("MIT".to_string()),
            runtime,
            entry: None,
            architectures: architectures.into_iter().map(Into::into).collect(),
            bins: BTreeMap::new(),
            permissions: permissions.into_iter().map(Into::into).collect(),
        }
    }
}
