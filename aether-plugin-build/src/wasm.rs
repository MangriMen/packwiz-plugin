//! The checks of the built wasm against what the plugin declares.

use std::{collections::BTreeSet, path::Path};

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use wasmparser::{ExternalKind, Parser, Payload, TypeRef};

/// Import module Extism puts the launcher's host functions in. `extism:host/env` (the Extism
/// kernel) and `wasi_snapshot_preview1` are not host functions of the launcher and are never
/// declared.
const HOST_FUNCTION_MODULE: &str = "extism:host/user";

/// The functions a wasm has in common with the launcher.
#[derive(Debug, Default)]
pub struct Interface {
    /// The host functions it imports.
    imports: BTreeSet<String>,
    exports: BTreeSet<String>,
}

impl Interface {
    pub fn read(path: &Path) -> Result<Self> {
        let read = || {
            let bytes = std::fs::read(path)?;
            let mut interface = Self::default();

            for payload in Parser::new(0).parse_all(&bytes) {
                match payload? {
                    Payload::ImportSection(section) => {
                        for import in section.into_imports() {
                            let import = import?;
                            if import.module == HOST_FUNCTION_MODULE
                                && matches!(import.ty, TypeRef::Func(_))
                            {
                                interface.imports.insert(import.name.to_owned());
                            }
                        }
                    }
                    Payload::ExportSection(section) => {
                        for export in section {
                            let export = export?;
                            if export.kind == ExternalKind::Func {
                                interface.exports.insert(export.name.to_owned());
                            }
                        }
                    }
                    _ => {}
                }
            }

            anyhow::Ok(interface)
        };

        read().with_context(|| format!("can't read {}", path.display()))
    }

    /// The launcher refuses to load a plugin that imports a host function it did not declare. A
    /// declared function that is never imported is only a warning: the plugin loads, but is
    /// granted something it does not use.
    pub fn check_host_functions(&self, declared: &[String]) -> Result<()> {
        let declared: BTreeSet<String> = declared.iter().cloned().collect();

        let unused = list(declared.difference(&self.imports));
        if !unused.is_empty() {
            eprintln!(
                "warning: `host_functions` declares functions the plugin never calls: {unused}. \
                 Drop them so that it is not granted what it does not use."
            );
        }

        let undeclared = list(self.imports.difference(&declared));
        ensure!(
            undeclared.is_empty(),
            "the plugin calls host functions that `host_functions` does not declare: \
             {undeclared}. The launcher would refuse to load it."
        );

        Ok(())
    }

    /// The launcher loads a plugin without them: a call of one fails only when the user gets to it.
    pub fn check_handlers(&self, capabilities: &Value) -> Result<()> {
        let missing = list(handlers(capabilities).difference(&self.exports));
        ensure!(
            missing.is_empty(),
            "capabilities.json names handlers the plugin does not export: {missing}"
        );

        Ok(())
    }
}

/// Every handler `capabilities.json` names. Taken from the JSON and not from the types of the API:
/// they would drop a handler that only a later version knows.
fn handlers(capabilities: &Value) -> BTreeSet<String> {
    let all = |kind: &str| capabilities[kind].as_array().into_iter().flatten();

    let own = all("importers")
        .chain(all("updaters"))
        .flat_map(|capability| [&capability["handler"], &capability["listOptionalFiles"]]);
    let of_providers = all("contentProviders")
        .filter_map(|provider| provider["handlers"].as_object())
        .flat_map(|handlers| handlers.values());

    own.chain(of_providers)
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn list<'a>(names: impl Iterator<Item = &'a String>) -> String {
    names.cloned().collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn interface(imports: &[&str], exports: &[&str]) -> Interface {
        let set = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        Interface {
            imports: set(imports),
            exports: set(exports),
        }
    }

    #[test]
    fn should_refuse_a_host_function_that_is_not_declared() {
        let check = |declared: &[&str]| {
            let declared: Vec<String> = declared.iter().map(|&name| name.to_owned()).collect();
            interface(&["log", "run_command"], &[]).check_host_functions(&declared)
        };

        assert!(check(&["run_command", "log"]).is_ok());
        assert!(check(&["run_command", "log", "http_get"]).is_ok());

        let error = check(&["log"]).unwrap_err().to_string();
        assert!(error.contains("not declare: run_command."), "{error}");
    }

    #[test]
    fn should_refuse_a_handler_that_is_not_exported() {
        let capabilities = json!({
            "importers": [
                { "id": "i", "name": "I", "handler": "import", "listOptionalFiles": "list" }
            ],
            "updaters": [{ "id": "u", "name": "U", "handler": "update" }],
            "contentProviders": [{
                "id": "c",
                "name": "C",
                "handlers": { "search": "search", "getContent": "get", "fromTheFuture": "new" }
            }]
        });
        let check = |exports: &[&str]| interface(&[], exports).check_handlers(&capabilities);

        assert!(check(&["import", "list", "update", "search", "get", "new", "other"]).is_ok());

        let error = check(&["update", "search"]).unwrap_err().to_string();
        assert!(error.ends_with(": get, import, list, new"), "{error}");

        for none in [json!({}), json!({ "importers": null, "updaters": [] })] {
            assert!(interface(&[], &[]).check_handlers(&none).is_ok());
        }
    }
}
