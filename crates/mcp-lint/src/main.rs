use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use assistant_contract::{
    has_errors, render_markdown_docs, validate_package, Diagnostic, PackageMetadata, Severity,
};
use clap::{Parser, Subcommand};
use serde_json::json;

#[derive(Parser, Debug)]
#[command(
    name = "mcp-lint",
    about = "Strict contract validator for Sailfish Assistant MCP packages"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Validate a package metadata JSON file (or a directory containing metadata.json)
    Check {
        package: PathBuf,
        /// Validate as if targeting this exact contract version (e.g. 0.1)
        #[arg(long)]
        contract: Option<String>,
        /// Output format: text or json
        #[arg(long, default_value = "text")]
        format: String,
    },
    /// Generate Markdown documentation from package metadata
    Docs {
        package: PathBuf,
        /// Write to this path instead of stdout
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Print the host-style conformance badge for a package
    Badge { package: PathBuf },
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<bool> {
    let cli = Cli::parse();
    match cli.command {
        Command::Check {
            package,
            contract,
            format,
        } => {
            let metadata = load_package(&package)?;
            let diagnostics = validate_package(&metadata, contract.as_deref());
            let ok = !has_errors(&diagnostics);
            if format == "json" {
                let payload = json!({
                    "ok": ok,
                    "badge": badge(&metadata, ok),
                    "diagnostics": diagnostics_to_json(&diagnostics),
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                print_diagnostics(&diagnostics);
                if ok {
                    println!("{}", badge(&metadata, true));
                    if !diagnostics.is_empty() {
                        println!("warnings: {}", diagnostics.len());
                    }
                } else {
                    println!("{}", badge(&metadata, false));
                }
            }
            Ok(ok)
        }
        Command::Docs { package, out } => {
            let metadata = load_package(&package)?;
            let diagnostics = validate_package(&metadata, None);
            if has_errors(&diagnostics) {
                print_diagnostics(&diagnostics);
                return Ok(false);
            }
            let markdown = render_markdown_docs(&metadata);
            match out {
                Some(path) => {
                    if let Some(parent) = path.parent() {
                        if !parent.as_os_str().is_empty() {
                            fs::create_dir_all(parent)?;
                        }
                    }
                    fs::write(&path, markdown)
                        .with_context(|| format!("writing {}", path.display()))?;
                    println!("wrote {}", path.display());
                }
                None => print!("{markdown}"),
            }
            Ok(true)
        }
        Command::Badge { package } => {
            let metadata = load_package(&package)?;
            let diagnostics = validate_package(&metadata, None);
            let ok = !has_errors(&diagnostics);
            println!("{}", badge(&metadata, ok));
            if !ok {
                print_diagnostics(&diagnostics);
            }
            Ok(ok)
        }
    }
}

fn load_package(path: &Path) -> Result<PackageMetadata> {
    let file = if path.is_dir() {
        path.join("metadata.json")
    } else {
        path.to_path_buf()
    };
    let text = fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", file.display()))
}

fn badge(metadata: &PackageMetadata, ok: bool) -> String {
    if !ok {
        return "mcp-lint failed".to_string();
    }
    let manifest = &metadata.manifest;
    let arch = if manifest.architectures.is_empty() {
        "no architectures".to_string()
    } else {
        manifest.architectures.join(", ")
    };
    let runtime = match manifest.runtime {
        assistant_contract::Runtime::Wasm => "WASM (all architectures)",
        assistant_contract::Runtime::Native => "native",
    };
    if manifest.runtime == assistant_contract::Runtime::Wasm {
        format!("mcp-lint ✓ · contract {} · {}", manifest.contract, runtime)
    } else {
        format!(
            "mcp-lint ✓ · contract {} · {} ({})",
            manifest.contract, runtime, arch
        )
    }
}

fn print_diagnostics(diagnostics: &[Diagnostic]) {
    for d in diagnostics {
        let label = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        eprintln!("{label}[{}] {}: {}", d.code, d.path, d.message);
    }
}

fn diagnostics_to_json(diagnostics: &[Diagnostic]) -> Vec<serde_json::Value> {
    diagnostics
        .iter()
        .map(|d| {
            json!({
                "severity": d.severity.as_str(),
                "code": d.code,
                "path": d.path,
                "message": d.message,
            })
        })
        .collect()
}
