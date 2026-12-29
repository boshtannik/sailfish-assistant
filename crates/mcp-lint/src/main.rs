use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use assistant_contract::{
    host_architecture, inspect_package, render_markdown_docs, Diagnostic, Severity,
};
use clap::{Parser, Subcommand, ValueEnum};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Validate a package metadata JSON file or package directory (mcp.toml + metadata.json + artifact)
    Check {
        package: PathBuf,
        /// Validate as if targeting this exact contract version (e.g. 0.1)
        #[arg(long)]
        contract: Option<String>,
        /// Output format: text or json
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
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
    let host_arch = host_architecture();
    match cli.command {
        Command::Check {
            package,
            contract,
            format,
        } => {
            let inspection = inspect_package(&package, host_arch, contract.as_deref())?;
            let ok = inspection.lint_ok;
            match format {
                OutputFormat::Json => {
                    let payload = json!({
                        "ok": ok,
                        "badge": inspection.badge,
                        "host_arch": inspection.host_arch,
                        "architecture_supported": inspection.architecture_supported,
                        "package_hash": inspection.package_hash,
                        "diagnostics": diagnostics_to_json(&inspection.diagnostics),
                    });
                    println!("{}", serde_json::to_string_pretty(&payload)?);
                }
                OutputFormat::Text => {
                    print_diagnostics(&inspection.diagnostics);
                    println!("{}", inspection.badge);
                    if ok && !inspection.diagnostics.is_empty() {
                        println!("warnings: {}", inspection.diagnostics.len());
                    }
                }
            }
            Ok(ok)
        }
        Command::Docs { package, out } => {
            let inspection = inspect_package(&package, host_arch, None)?;
            if !inspection.lint_ok {
                print_diagnostics(&inspection.diagnostics);
                return Ok(false);
            }
            let markdown = render_markdown_docs(&inspection.metadata);
            match out {
                Some(path) => {
                    write_output(&path, &markdown)?;
                    println!("wrote {}", path.display());
                }
                None => print!("{markdown}"),
            }
            Ok(true)
        }
        Command::Badge { package } => {
            let inspection = inspect_package(&package, host_arch, None)?;
            println!("{}", inspection.badge);
            if !inspection.lint_ok {
                print_diagnostics(&inspection.diagnostics);
            }
            Ok(inspection.lint_ok)
        }
    }
}

fn write_output(path: &Path, markdown: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, markdown).with_context(|| format!("writing {}", path.display()))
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
