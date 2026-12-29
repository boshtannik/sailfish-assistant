use std::collections::BTreeMap;

use assistant_contract::{
    strict_schema, tool_metadata, Manifest, PackageMetadata, Permission, RiskClass, Runtime,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetArgs {
    /// Optional message echoed back by the native plugin.
    pub message: Option<String>,
}

pub fn metadata() -> PackageMetadata {
    let arch = "x86_64";
    let mut manifest = Manifest::new(
        "native_example",
        "Native Example Plugin",
        Runtime::Native,
        [arch],
        [Permission::NotesRead],
    );
    manifest.description =
        "Example native fallback plugin executable demonstrating the per-architecture binary protocol."
            .to_string();
    let mut bins = BTreeMap::new();
    bins.insert(
        arch.to_string(),
        "bin/x86_64/native_example_plugin".to_string(),
    );
    manifest.bins = bins;

    let tools = vec![
        tool_metadata(
            "native_example_help",
            "Show usage information for the native example plugin.",
            strict_schema::<GetArgs>(),
            RiskClass::Read,
            &[],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            "native_example_get",
            "Echo a message through the native plugin process.",
            strict_schema::<GetArgs>(),
            RiskClass::Read,
            &[Permission::NotesRead],
            true,
            false,
            true,
            false,
        ),
    ];
    PackageMetadata::new(manifest, tools)
}
