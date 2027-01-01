use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{Result, parse};

/// What the plugin needs of a `pack.toml`.
#[derive(Debug, Deserialize)]
pub struct PackwizPack {
    pub name: String,
    /// Optional in the format: packwiz leaves it out when the author gave none.
    pub version: Option<String>,
    #[expect(dead_code, reason = "see `PackIndex`")]
    index: PackIndex,
    pub versions: PackVersions,
}

/// Only `packwiz-installer` uses it. It is read here so that a pack the installer cannot install
/// is refused before an instance is created for it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[expect(dead_code, reason = "only has to be there")]
struct PackIndex {
    file: String,
    hash_format: String,
    hash: String,
}

#[derive(Debug, Deserialize)]
pub struct PackVersions {
    pub minecraft: String,
    /// Every other component, by the name packwiz gives it.
    #[serde(flatten)]
    components: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModLoader {
    Fabric,
    NeoForge,
    Forge,
    Quilt,
}

/// The loaders an instance can have, in the order they are looked for.
const MOD_LOADERS: [(&str, ModLoader); 4] = [
    ("fabric", ModLoader::Fabric),
    ("neoforge", ModLoader::NeoForge),
    ("forge", ModLoader::Forge),
    ("quilt", ModLoader::Quilt),
];

impl PackwizPack {
    pub fn from_toml(bytes: &[u8]) -> Result<Self> {
        parse::toml("pack.toml", bytes)
    }
}

impl PackVersions {
    /// The mod loader of the pack and its version, `None` for a vanilla pack.
    ///
    /// A pack of a loader not known here is an error: created without it, the instance would
    /// start with none of its mods.
    pub fn mod_loader(&self) -> Result<Option<(ModLoader, &str)>> {
        for (name, loader) in MOD_LOADERS {
            if let Some(version) = self.components.get(name) {
                return Ok(Some((loader, version)));
            }
        }

        match self.components.iter().next() {
            Some((name, version)) => {
                Err(format!("Unsupported mod loader: {name} {version}").into())
            }
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACK: &str = r#"
name = "Test"
author = "Somebody"
version = "1.2.3"
pack-format = "packwiz:1.1.0"

[index]
file = "index.toml"
hash-format = "sha256"
hash = "00"

[versions]
minecraft = "1.20.4"
"#;

    fn pack(versions: &str) -> PackwizPack {
        PackwizPack::from_toml(format!("{PACK}{versions}").as_bytes()).unwrap()
    }

    /// The error of the pack without `line`.
    fn error_without(line: &str) -> String {
        assert!(PACK.contains(line));
        PackwizPack::from_toml(PACK.replace(line, "").as_bytes())
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn should_read_a_pack_packwiz_wrote() {
        let pack = pack("");

        assert_eq!(pack.name, "Test");
        assert_eq!(pack.version.as_deref(), Some("1.2.3"));
        assert_eq!(pack.versions.minecraft, "1.20.4");
    }

    #[test]
    fn should_read_a_pack_without_the_optional_fields() {
        let bare = PACK
            .replace("author = \"Somebody\"\n", "")
            .replace("version = \"1.2.3\"\n", "");

        let pack = PackwizPack::from_toml(bare.as_bytes()).unwrap();

        assert_eq!(pack.version, None);
    }

    #[test]
    fn should_say_what_is_wrong_with_a_broken_pack() {
        for (line, field) in [
            ("name = \"Test\"\n", "name"),
            ("minecraft = \"1.20.4\"\n", "minecraft"),
            ("file = \"index.toml\"\n", "file"),
        ] {
            let error = error_without(line);
            assert!(
                error.contains(&format!("missing field `{field}`")),
                "{error}"
            );
        }

        assert!(PackwizPack::from_toml(b"name = ").is_err());
        assert!(PackwizPack::from_toml(b"name = \"\xff\"").is_err());
    }

    #[test]
    fn should_find_the_mod_loader() {
        for (name, loader) in [
            ("fabric", ModLoader::Fabric),
            ("neoforge", ModLoader::NeoForge),
            ("forge", ModLoader::Forge),
            ("quilt", ModLoader::Quilt),
        ] {
            let pack = pack(&format!("{name} = \"1.0\""));

            assert_eq!(pack.versions.mod_loader().unwrap(), Some((loader, "1.0")));
        }
    }

    #[test]
    fn should_find_no_mod_loader_in_a_vanilla_pack() {
        assert_eq!(pack("").versions.mod_loader().unwrap(), None);
    }

    #[test]
    fn should_refuse_a_mod_loader_it_does_not_know() {
        let error = pack("liteloader = \"1.0\"")
            .versions
            .mod_loader()
            .unwrap_err()
            .to_string();

        assert_eq!(error, "Unsupported mod loader: liteloader 1.0");
    }

    #[test]
    fn should_pass_over_an_unknown_component_beside_a_known_loader() {
        let pack = pack("another = \"2.0\"\nforge = \"1.0\"");

        assert_eq!(
            pack.versions.mod_loader().unwrap(),
            Some((ModLoader::Forge, "1.0"))
        );
    }
}
