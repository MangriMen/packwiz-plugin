//! What cargo knows about the plugin, and its build.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

const PLUGIN: &str = "packwiz";
const TARGET: &str = "wasm32-wasip1";

/// The part of `cargo metadata` that is used here.
#[derive(Deserialize)]
struct CargoMetadata {
    packages: Vec<Package>,
    target_directory: PathBuf,
}

#[derive(Deserialize)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub authors: Vec<String>,
    pub license: Option<String>,
    manifest_path: PathBuf,
    /// `[package.metadata]` as it is: only the plugin has it. See [`crate::manifest`].
    pub metadata: serde_json::Value,
}

pub struct Workspace {
    pub plugin: Package,
    target_dir: PathBuf,
}

impl Workspace {
    /// Ask cargo and not the files: it knows where `CARGO_TARGET_DIR` moved the build.
    pub fn read() -> Result<Self> {
        let output = Command::new("cargo")
            .args(["metadata", "--no-deps", "--format-version", "1"])
            .output()
            .context("can't run cargo")?;
        ensure!(
            output.status.success(),
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let metadata: CargoMetadata =
            serde_json::from_slice(&output.stdout).context("can't read cargo metadata")?;
        let plugin = metadata
            .packages
            .into_iter()
            .find(|package| package.name == PLUGIN)
            .with_context(|| format!("there is no package {PLUGIN} in the workspace"))?;

        Ok(Self {
            plugin,
            target_dir: metadata.target_directory,
        })
    }

    /// The folder of the plugin's `Cargo.toml`.
    pub fn plugin_dir(&self) -> &Path {
        self.plugin
            .manifest_path
            .parent()
            .expect("a manifest is in a folder")
    }

    /// Where the release build of the plugin goes.
    pub fn release_dir(&self) -> PathBuf {
        self.target_dir.join(TARGET).join("release")
    }

    /// Build the plugin and return the path of its wasm.
    pub fn build(&self) -> Result<PathBuf> {
        let status = Command::new("cargo")
            .args(["build", "--release", "--package", PLUGIN])
            .args(["--target", TARGET])
            .status()
            .context("can't run cargo")?;
        // Without this a failed build would go on with the wasm the previous one left.
        ensure!(status.success(), "the build of {PLUGIN} failed: {status}");

        Ok(self.release_dir().join(PLUGIN).with_extension("wasm"))
    }

    pub fn clean(&self) -> Result<()> {
        let dir = self.release_dir();

        match fs::remove_dir_all(&dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                Err(e).with_context(|| format!("can't delete {}", dir.display()))
            }
            _ => Ok(()),
        }
    }
}
