//! What cargo knows about the plugin, and its build.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

/// The table under `[package.metadata]` that makes a package a plugin.
pub const METADATA_KEY: &str = "aether-plugin";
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
    metadata: serde_json::Value,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}

impl Package {
    /// `[package.metadata.aether-plugin]` as it is. See [`crate::manifest`].
    pub fn plugin_metadata(&self) -> Option<&serde_json::Value> {
        self.metadata.get(METADATA_KEY)
    }

    /// The name cargo gives the wasm, which is not that of the package: a `-` in it becomes `_`,
    /// and `[lib]` may set another one.
    fn wasm_name(&self) -> Result<String> {
        let library = self
            .targets
            .iter()
            .find(|target| target.kind.iter().any(|kind| kind == "cdylib"))
            .with_context(|| {
                format!(
                    "{} builds no wasm: add `crate-type = [\"cdylib\"]` to its [lib]",
                    self.name
                )
            })?;

        Ok(format!("{}.wasm", library.name.replace('-', "_")))
    }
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

        Ok(Self {
            plugin: find_plugin(metadata.packages)?,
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
    fn release_dir(&self) -> PathBuf {
        self.target_dir.join(TARGET).join("release")
    }

    pub fn bundle_dir(&self) -> PathBuf {
        self.release_dir().join("bundle")
    }

    pub fn package_dir(&self) -> PathBuf {
        self.release_dir().join("package")
    }

    /// Build the plugin and return the path of its wasm.
    pub fn build(&self) -> Result<PathBuf> {
        let wasm = self.release_dir().join(self.plugin.wasm_name()?);

        // A failure stops here, or the wasm of the previous build would be packaged.
        self.cargo("build")?;

        Ok(wasm)
    }

    /// Delete what the build left.
    pub fn clean(&self) -> Result<()> {
        self.cargo("clean")
    }

    /// Run `cargo <command>` on the release build of the plugin.
    fn cargo(&self, command: &str) -> Result<()> {
        let status = Command::new("cargo")
            .args([command, "--release", "--package", &self.plugin.name])
            .args(["--target", TARGET])
            .status()
            .context("can't run cargo")?;
        ensure!(
            status.success(),
            "`cargo {command}` of {} failed: {status}",
            self.plugin.name
        );

        Ok(())
    }
}

fn find_plugin(packages: Vec<Package>) -> Result<Package> {
    let mut plugins: Vec<Package> = packages
        .into_iter()
        .filter(|package| package.plugin_metadata().is_some())
        .collect();

    match plugins.len() {
        1 => Ok(plugins.remove(0)),
        0 => bail!("no package of the workspace has [package.metadata.{METADATA_KEY}]"),
        _ => {
            let names: Vec<&str> = plugins.iter().map(|plugin| plugin.name.as_str()).collect();
            bail!(
                "several packages of the workspace have [package.metadata.{METADATA_KEY}]: {}",
                names.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn package(name: &str, metadata: serde_json::Value, kind: &str) -> Package {
        serde_json::from_value(json!({
            "name": name,
            "version": "0.1.0",
            "description": null,
            "authors": [],
            "license": null,
            "manifest_path": format!("/{name}/Cargo.toml"),
            "metadata": metadata,
            "targets": [{ "name": name, "kind": [kind] }],
        }))
        .unwrap()
    }

    #[test]
    fn should_find_the_only_plugin() {
        let plugin = || package("plugin", json!({ "aether-plugin": {} }), "cdylib");
        let other = || package("xtask", json!(null), "bin");
        let error = |packages| find_plugin(packages).err().unwrap().to_string();

        assert_eq!(find_plugin(vec![other(), plugin()]).unwrap().name, "plugin");
        assert!(error(vec![other()]).starts_with("no package of the workspace"));
        assert!(error(vec![plugin(), plugin()]).ends_with(": plugin, plugin"));
    }

    #[test]
    fn should_name_the_wasm_as_cargo_does() {
        let plugin = package("my-plugin", json!(null), "cdylib");
        assert_eq!(plugin.wasm_name().unwrap(), "my_plugin.wasm");

        let mut renamed = package("my-plugin", json!(null), "cdylib");
        renamed.targets[0].name = "other".to_owned();
        assert_eq!(renamed.wasm_name().unwrap(), "other.wasm");

        let library = package("my-plugin", json!(null), "lib");
        assert!(library.wasm_name().is_err());
    }
}
