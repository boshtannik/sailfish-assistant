use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{
    default_contract_registry, has_errors, ContractRegistry, Diagnostic, Manifest, PackageMetadata,
    Runtime, Severity,
};

#[derive(Debug, Error)]
pub enum PackageError {
    #[error("reading {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("writing {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("parsing {path}: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("manifest in mcp.toml does not match manifest in metadata.json")]
    ManifestMismatch,
}

/// Persisted record for an installed package and its granted permissions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledPackage {
    pub id: String,
    pub version: String,
    pub contract: String,
    pub runtime: Runtime,
    pub path: PathBuf,
    pub package_hash: String,
    #[serde(default)]
    pub granted_permissions: Vec<String>,
}

/// JSON-backed registry of installed packages (`packages.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallRegistry {
    #[serde(default)]
    pub packages: Vec<InstalledPackage>,
}

impl InstallRegistry {
    pub fn load(path: &Path) -> Result<Self, PackageError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = read_string(path)?;
        serde_json::from_str(&text).map_err(|error| PackageError::Parse {
            path: path.to_path_buf(),
            message: error.to_string(),
        })
    }

    pub fn save(&self, path: &Path) -> Result<(), PackageError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|source| PackageError::Write {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| PackageError::Parse {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, bytes).map_err(|source| PackageError::Write {
            path: tmp.clone(),
            source,
        })?;
        fs::rename(&tmp, path).map_err(|source| PackageError::Write {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&InstalledPackage> {
        self.packages.iter().find(|package| package.id == id)
    }

    pub fn upsert(&mut self, package: InstalledPackage) {
        if let Some(existing) = self
            .packages
            .iter_mut()
            .find(|existing| existing.id == package.id)
        {
            *existing = package;
        } else {
            self.packages.push(package);
        }
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.packages.len();
        self.packages.retain(|package| package.id != id);
        self.packages.len() != before
    }
}

/// Result of inspecting a package directory (or single metadata JSON file).
#[derive(Debug, Clone)]
pub struct PackageInspection {
    pub metadata: PackageMetadata,
    pub diagnostics: Vec<Diagnostic>,
    pub lint_ok: bool,
    pub architecture_supported: bool,
    pub host_arch: String,
    pub badge: String,
    pub package_hash: String,
}

/// Host architecture label using Sailfish/RPM-style names where possible.
pub fn host_architecture() -> &'static str {
    match std::env::consts::ARCH {
        "arm" => "armv7hl",
        "x86" => "i486",
        other => other,
    }
}

/// Format the host-style `mcp-lint` conformance badge.
pub fn format_badge(
    metadata: &PackageMetadata,
    lint_ok: bool,
    architecture_supported: bool,
    host_arch: &str,
) -> String {
    if !lint_ok {
        return "mcp-lint failed".to_string();
    }
    let manifest = &metadata.manifest;
    match manifest.runtime {
        Runtime::Wasm => format!(
            "mcp-lint ✓ · contract {} · WASM (all architectures)",
            manifest.contract
        ),
        Runtime::Native => {
            let package_archs = if manifest.architectures.is_empty() {
                "none".to_string()
            } else {
                manifest.architectures.join(", ")
            };
            if architecture_supported {
                format!(
                    "mcp-lint ✓ · contract {} · native ({host_arch}; package: {package_archs})",
                    manifest.contract
                )
            } else {
                format!(
                    "mcp-lint ✓ · contract {} · native (unsupported on {host_arch}; package: {package_archs})",
                    manifest.contract
                )
            }
        }
    }
}

/// Load and inspect a package directory (`mcp.toml` + `metadata.json` + artifact)
/// or a standalone generated metadata JSON file.
pub fn inspect_package(
    path: &Path,
    host_arch: &str,
    target_contract: Option<&str>,
) -> Result<PackageInspection, PackageError> {
    inspect_package_with_registry(
        path,
        host_arch,
        target_contract,
        default_contract_registry(),
    )
}

/// Like [`inspect_package`] but with an explicit multi-version contract registry.
pub fn inspect_package_with_registry(
    path: &Path,
    host_arch: &str,
    target_contract: Option<&str>,
    registry: &ContractRegistry,
) -> Result<PackageInspection, PackageError> {
    if path.is_dir() {
        inspect_package_dir(path, host_arch, target_contract, registry)
    } else {
        inspect_metadata_file(path, host_arch, target_contract, registry)
    }
}

fn inspect_package_dir(
    dir: &Path,
    host_arch: &str,
    target_contract: Option<&str>,
    registry: &ContractRegistry,
) -> Result<PackageInspection, PackageError> {
    let manifest_path = dir.join("mcp.toml");
    let manifest_text = read_string(&manifest_path)?;
    let manifest =
        Manifest::from_toml_str(&manifest_text).map_err(|error| PackageError::Parse {
            path: manifest_path.clone(),
            message: error.to_string(),
        })?;

    let metadata_path = dir.join("metadata.json");
    let metadata_text = read_string(&metadata_path)?;
    let metadata: PackageMetadata =
        serde_json::from_str(&metadata_text).map_err(|error| PackageError::Parse {
            path: metadata_path.clone(),
            message: error.to_string(),
        })?;

    if metadata.manifest != manifest {
        return Err(PackageError::ManifestMismatch);
    }

    let mut diagnostics = registry.validate(&metadata, target_contract);
    verify_artifacts(&manifest, dir, &mut diagnostics);
    let package_hash = hash_directory(dir)?;
    Ok(finish_inspection(
        metadata,
        diagnostics,
        host_arch,
        package_hash,
    ))
}

fn inspect_metadata_file(
    path: &Path,
    host_arch: &str,
    target_contract: Option<&str>,
    registry: &ContractRegistry,
) -> Result<PackageInspection, PackageError> {
    let text = read_string(path)?;
    let metadata: PackageMetadata =
        serde_json::from_str(&text).map_err(|error| PackageError::Parse {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
    let diagnostics = registry.validate(&metadata, target_contract);
    let bytes = fs::read(path).map_err(|source| PackageError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let package_hash = sha256_hex(&bytes);
    Ok(finish_inspection(
        metadata,
        diagnostics,
        host_arch,
        package_hash,
    ))
}

fn finish_inspection(
    metadata: PackageMetadata,
    diagnostics: Vec<Diagnostic>,
    host_arch: &str,
    package_hash: String,
) -> PackageInspection {
    let lint_ok = !has_errors(&diagnostics);
    let architecture_supported = match metadata.manifest.runtime {
        Runtime::Wasm => true,
        Runtime::Native => metadata
            .manifest
            .architectures
            .iter()
            .any(|arch| arch == host_arch),
    };
    let badge = format_badge(&metadata, lint_ok, architecture_supported, host_arch);
    PackageInspection {
        metadata,
        diagnostics,
        lint_ok,
        architecture_supported,
        host_arch: host_arch.to_string(),
        badge,
        package_hash,
    }
}

fn read_string(path: &Path) -> Result<String, PackageError> {
    fs::read_to_string(path).map_err(|source| PackageError::Read {
        path: path.to_path_buf(),
        source,
    })
}

fn verify_artifacts(manifest: &Manifest, dir: &Path, diagnostics: &mut Vec<Diagnostic>) {
    match manifest.runtime {
        Runtime::Wasm => {
            let Some(entry) = manifest.entry.as_deref() else {
                // validate_package already reports missing_entry.
                return;
            };
            check_artifact(entry, "manifest.entry", dir, diagnostics);
        }
        Runtime::Native => {
            for (arch, bin) in &manifest.bins {
                check_artifact(bin, format!("manifest.bins.{arch}"), dir, diagnostics);
            }
        }
    }
}

fn check_artifact(
    path_text: &str,
    report_path: impl Into<String>,
    dir: &Path,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let report_path = report_path.into();
    let Some(relative) = safe_relative_path(path_text) else {
        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            code: "invalid_artifact_path",
            path: report_path,
            message: format!("artifact path must be relative without `..`: `{path_text}`"),
        });
        return;
    };
    let artifact = dir.join(relative);
    let is_regular_file = fs::symlink_metadata(&artifact)
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false);
    if !is_regular_file {
        diagnostics.push(Diagnostic {
            severity: Severity::Error,
            code: "missing_artifact",
            path: report_path,
            message: format!(
                "artifact `{}` is missing or not a regular file",
                artifact.display()
            ),
        });
    }
}

pub fn safe_relative_path(path_text: &str) -> Option<&Path> {
    let relative = Path::new(path_text);
    if relative.as_os_str().is_empty()
        || relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return None;
    }
    Some(relative)
}

fn hash_directory(dir: &Path) -> Result<String, PackageError> {
    let mut files = Vec::new();
    collect_files(dir, dir, &mut files)?;
    files.sort();
    let mut hasher = Sha256::new();
    for relative in files {
        let full = dir.join(&relative);
        let bytes = fs::read(&full).map_err(|source| PackageError::Read {
            path: full.clone(),
            source,
        })?;
        hasher.update(relative.to_string_lossy().as_bytes());
        hasher.update([0]);
        hasher.update(&bytes);
        hasher.update([0]);
    }
    Ok(hex(&hasher.finalize()))
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), PackageError> {
    let entries = fs::read_dir(dir).map_err(|source| PackageError::Read {
        path: dir.to_path_buf(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| PackageError::Read {
            path: dir.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| PackageError::Read {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            collect_files(root, &path, out)?;
        } else if file_type.is_file() {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            out.push(relative.to_path_buf());
        }
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}
