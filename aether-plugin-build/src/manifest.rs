//! `manifest.json`, which tells the launcher what the plugin is and what it may do.

use aether_core_plugin_api::v0::{
    ApiConfigDto, LoadConfigDto, PluginManifestDto, PluginMetadataDto, RuntimeConfigDto,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use crate::workspace::{METADATA_KEY, Package};

/// The launcher does not install a plugin with this id.
const RESERVED_ID: &str = "aether";

/// `[package.metadata.aether-plugin]` of the plugin's `Cargo.toml`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginMetadata {
    name: String,
    /// A SemVer requirement the launcher checks against the plugin API version it implements.
    api_version: semver::VersionReq,
    host_functions: Vec<String>,
    #[serde(default)]
    allowed_hosts: Vec<String>,
    memory_limit: Option<usize>,
}

/// The manifest of `package`, whose wasm is in `wasm_file` of the plugin's folder. With `id`, of
/// a copy of it: the id is its name too, to tell it from the original.
pub fn new(package: &Package, wasm_file: &str, id: Option<String>) -> Result<PluginManifestDto> {
    let metadata = package
        .plugin_metadata()
        .context("the package is not a plugin")
        .and_then(|metadata| Ok(PluginMetadata::deserialize(metadata)?))
        .with_context(|| format!("can't read [package.metadata.{METADATA_KEY}]"))?;

    let (id, name) = match id {
        Some(id) => (id.clone(), id),
        None => (package.name.clone(), metadata.name),
    };
    ensure!(id != RESERVED_ID, "`{id}` is the launcher's own id");
    ensure!(
        is_valid_id(&id),
        "`{id}` can't be the id of a plugin: it takes lowercase Latin letters, digits, `-` and \
         `_`, and starts with a letter or a digit"
    );

    Ok(PluginManifestDto {
        dollar_schema: None,
        metadata: PluginMetadataDto {
            id,
            name,
            version: package.version.clone(),
            description: package.description.clone(),
            authors: package.authors.clone(),
            license: package.license.clone(),
        },
        runtime: RuntimeConfigDto {
            allowed_hosts: metadata.allowed_hosts,
            // The launcher ignores it: the user gives folders to a plugin.
            allowed_paths: Vec::new(),
            // No launcher knows any yet, and one it does not know keeps the plugin disabled.
            permissions: Vec::new(),
        },
        load: LoadConfigDto::Extism {
            file: wasm_file.into(),
            memory_limit: metadata.memory_limit,
        },
        api: ApiConfigDto {
            version: metadata.api_version.to_string(),
            host_functions: Some(metadata.host_functions),
        },
    })
}

/// The pattern of the published schema, `^[a-z0-9][a-z0-9_\-]*$`.
fn is_valid_id(id: &str) -> bool {
    !id.starts_with(['-', '_'])
        && !id.is_empty()
        && id
            .chars()
            .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-' | '_'))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn package(plugin: Value) -> Package {
        serde_json::from_value(json!({
            "name": "my-plugin",
            "version": "1.2.3",
            "description": "Does things",
            "authors": ["Somebody"],
            "license": "MIT",
            "manifest_path": "/my-plugin/Cargo.toml",
            "metadata": { METADATA_KEY: plugin },
            "targets": [],
        }))
        .unwrap()
    }

    fn metadata() -> Value {
        json!({
            "name": "My plugin",
            "api_version": ">=0.5.0, <0.7.0",
            "host_functions": ["log"],
            "allowed_hosts": ["example.com"],
        })
    }

    #[test]
    fn should_write_what_the_launcher_reads() {
        let manifest = new(&package(metadata()), "my-plugin.wasm", None).unwrap();

        assert_eq!(
            serde_json::to_value(manifest).unwrap(),
            json!({
                "metadata": {
                    "id": "my-plugin",
                    "name": "My plugin",
                    "version": "1.2.3",
                    "description": "Does things",
                    "authors": ["Somebody"],
                    "license": "MIT",
                },
                "runtime": {
                    "allowedHosts": ["example.com"],
                    "allowedPaths": [],
                    "permissions": [],
                },
                "load": { "type": "extism", "file": "my-plugin.wasm", "memoryLimit": null },
                "api": { "version": ">=0.5.0, <0.7.0", "hostFunctions": ["log"] },
            })
        );
    }

    #[test]
    fn should_give_a_copy_its_own_id_and_name() {
        let copy = |id: &str| new(&package(metadata()), "my-plugin.wasm", Some(id.to_owned()));

        let manifest = copy("test-a").unwrap();
        assert_eq!(manifest.metadata.id, "test-a");
        assert_eq!(manifest.metadata.name, "test-a");

        for id in ["", "-a", "_a", "A", "a b", "a/b", "..", "плагин", "aether"] {
            assert!(copy(id).is_err(), "{id}");
        }
    }

    #[test]
    fn should_say_what_is_wrong_with_the_metadata() {
        for (key, value, message) in [
            ("host_functions", Value::Null, "invalid type: null"),
            ("api_version", json!("five"), "unexpected character"),
            ("allowed_host", json!([]), "unknown field `allowed_host`"),
        ] {
            let mut metadata = metadata();
            metadata[key] = value;

            let error = new(&package(metadata), "", None).unwrap_err();
            let error = format!("{error:#}");
            assert!(error.contains(message), "{error}");
        }
    }
}
