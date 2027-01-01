//! `manifest.json`, which tells the launcher what the plugin is and what it may do.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::workspace::Package;

#[derive(Serialize)]
pub struct PluginManifest {
    metadata: Metadata,
    runtime: Runtime,
    load: Load,
    pub api: Api,
}

#[derive(Serialize)]
struct Metadata {
    id: String,
    name: String,
    version: String,
    description: Option<String>,
    authors: Vec<String>,
    license: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Runtime {
    allowed_hosts: Vec<String>,
    allowed_paths: Vec<PathMapping>,
}

/// A path on the disk and the one the plugin sees.
type PathMapping = (String, String);

#[derive(Serialize)]
#[serde(rename_all = "snake_case", tag = "type")]
enum Load {
    #[serde(rename_all = "camelCase")]
    Extism {
        file: String,
        memory_limit: Option<usize>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Api {
    /// A SemVer requirement the launcher checks against the plugin API version it implements.
    version: semver::VersionReq,
    /// Host functions the plugin imports; the core links only these.
    pub host_functions: Vec<String>,
}

/// `[package.metadata]` of the plugin's `Cargo.toml`.
#[derive(Deserialize)]
struct PackageMetadata {
    name: String,
    api_version: semver::VersionReq,
    #[serde(default)]
    allowed_hosts: Vec<String>,
    #[serde(default)]
    allowed_paths: Vec<PathMapping>,
    memory_limit: Option<usize>,
    /// Required: the launcher refuses a manifest without `api.hostFunctions` (aether T-1.4.A).
    host_functions: Vec<String>,
}

impl PluginManifest {
    pub fn new(package: &Package) -> Result<Self> {
        let metadata = PackageMetadata::deserialize(&package.metadata)
            .context("can't read [package.metadata]")?;

        Ok(Self {
            metadata: Metadata {
                id: package.name.clone(),
                name: metadata.name,
                version: package.version.clone(),
                description: package.description.clone(),
                authors: package.authors.clone(),
                license: package.license.clone(),
            },
            runtime: Runtime {
                allowed_hosts: metadata.allowed_hosts,
                allowed_paths: metadata.allowed_paths,
            },
            load: Load::Extism {
                file: format!("{}.wasm", package.name),
                memory_limit: metadata.memory_limit,
            },
            api: Api {
                version: metadata.api_version,
                host_functions: metadata.host_functions,
            },
        })
    }
}
