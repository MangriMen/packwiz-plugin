//! The check of the built wasm against `api.hostFunctions` (aether T-1.4.B, F-46).

use std::path::Path;

use anyhow::{Context, Result, ensure};
use wasmparser::{Parser, Payload, TypeRef};

/// Import module Extism puts the core's host functions in. `extism:host/env` (the Extism
/// kernel) and `wasi_snapshot_preview1` are not host functions of the core and are never
/// declared.
const HOST_FUNCTION_MODULE: &str = "extism:host/user";

/// The launcher refuses to load a plugin that imports a host function it did not declare, so
/// that is a build error here. A declared function the wasm never imports is only a warning:
/// it loads fine, but grants the plugin something it does not use.
pub fn check(wasm_path: &Path, declared: &[String]) -> Result<()> {
    let imported =
        read_imports(wasm_path).with_context(|| format!("can't read {}", wasm_path.display()))?;
    let check = HostFunctionCheck::compare(&imported, declared);

    if !check.unused.is_empty() {
        eprintln!(
            "warning: `host_functions` in [package.metadata] declares functions the wasm never \
             imports: {}. Drop them so the plugin is not granted what it does not use.",
            check.unused.join(", ")
        );
    }

    ensure!(
        check.undeclared.is_empty(),
        "the wasm imports host functions missing from `host_functions` in [package.metadata]: \
         {}. The launcher refuses to load a plugin that imports an undeclared host function.",
        check.undeclared.join(", ")
    );

    Ok(())
}

fn read_imports(wasm_path: &Path) -> Result<Vec<String>> {
    let bytes = std::fs::read(wasm_path)?;
    let mut imported = Vec::new();

    for payload in Parser::new(0).parse_all(&bytes) {
        let Payload::ImportSection(section) = payload? else {
            continue;
        };

        for import in section.into_imports() {
            let import = import?;
            if import.module == HOST_FUNCTION_MODULE && matches!(import.ty, TypeRef::Func(_)) {
                imported.push(import.name.to_owned());
            }
        }
    }

    Ok(imported)
}

/// How the `api.hostFunctions` a plugin declares lines up with what its wasm imports.
#[derive(Debug, Default, PartialEq, Eq)]
struct HostFunctionCheck {
    /// Imported but not declared: the launcher will refuse to load the plugin.
    undeclared: Vec<String>,
    /// Declared but never imported: granted to the plugin for nothing.
    unused: Vec<String>,
}

impl HostFunctionCheck {
    fn compare(imported: &[String], declared: &[String]) -> Self {
        let missing_from = |names: &[String], other: &[String]| {
            let mut missing: Vec<String> = names
                .iter()
                .filter(|name| !other.contains(name))
                .cloned()
                .collect();
            missing.sort();
            missing.dedup();
            missing
        };

        Self {
            undeclared: missing_from(imported, declared),
            unused: missing_from(declared, imported),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn should_pass_when_the_declaration_matches_the_imports() {
        let check =
            HostFunctionCheck::compare(&names(&["log", "get_id"]), &names(&["get_id", "log"]));

        assert_eq!(check, HostFunctionCheck::default());
    }

    #[test]
    fn should_report_imports_missing_from_the_declaration() {
        let check = HostFunctionCheck::compare(&names(&["log", "run_command"]), &names(&["log"]));

        assert_eq!(check.undeclared, ["run_command"]);
        assert!(check.unused.is_empty());
    }

    #[test]
    fn should_report_declarations_nothing_imports() {
        let check = HostFunctionCheck::compare(
            &names(&["log"]),
            &names(&["log", "http_post_json", "http_post_json"]),
        );

        assert!(check.undeclared.is_empty());
        assert_eq!(check.unused, ["http_post_json"]);
    }
}
