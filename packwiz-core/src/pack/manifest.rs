//! `pack.toml`: only what the plugin needs of it, the rest is for `packwiz-installer`.

use std::collections::BTreeMap;

use aether_core_plugin_api::v0::{InstanceGameDto, LoaderVersionPreferenceDto, ModLoaderDto};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{Result, host::Host, parse};

use super::PackLocation;

#[derive(Debug, Deserialize)]
pub struct PackwizPack {
    pub name: String,
    /// Optional in the format: packwiz leaves it out when the author gave none.
    pub version: Option<String>,
    #[expect(dead_code, reason = "see `PackIndex`")]
    index: PackIndex,
    versions: PackVersions,
    /// Of the file this was read from, in hex.
    #[serde(skip)]
    pub sha256: String,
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
struct PackVersions {
    minecraft: String,
    /// Every other component, by the name packwiz gives it.
    #[serde(flatten)]
    components: BTreeMap<String, String>,
}

const MOD_LOADERS: [(&str, ModLoaderDto); 4] = [
    ("fabric", ModLoaderDto::Fabric),
    ("neoforge", ModLoaderDto::NeoForge),
    ("forge", ModLoaderDto::Forge),
    ("quilt", ModLoaderDto::Quilt),
];

impl PackwizPack {
    pub fn read(host: &dyn Host, location: &PackLocation) -> Result<Self> {
        Self::from_toml(&location.read(host)?)
    }

    fn from_toml(bytes: &[u8]) -> Result<Self> {
        let pack: Self = parse::toml("pack.toml", bytes)?;

        Ok(Self {
            sha256: format!("{:x}", Sha256::digest(bytes)),
            ..pack
        })
    }

    /// The game the mods of the pack are for.
    ///
    /// A pack of a loader not known here is an error: without it the instance would start with
    /// none of its mods.
    pub fn game(&self) -> Result<InstanceGameDto> {
        let (mod_loader, loader_version) = match self.versions.mod_loader()? {
            Some((loader, version)) => (
                loader,
                Some(LoaderVersionPreferenceDto::Exact(version.to_owned())),
            ),
            None => (ModLoaderDto::Vanilla, None),
        };

        Ok(InstanceGameDto {
            game_version: self.versions.minecraft.clone(),
            mod_loader,
            loader_version,
        })
    }
}

impl PackVersions {
    /// The mod loader of the pack and its version, `None` for a vanilla pack.
    fn mod_loader(&self) -> Result<Option<(ModLoaderDto, &str)>> {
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
        // `sha256sum` of the same text.
        assert_eq!(
            pack.sha256,
            "b36779ae4ec47196fd295de02a7d9dde9217b9ede0f326b82db380d4597d8388"
        );
    }

    #[test]
    fn should_name_the_exact_game() {
        let game = pack("fabric = \"0.16.0\"").game().unwrap();
        assert_eq!(game.game_version, "1.20.4");
        assert_eq!(game.mod_loader, ModLoaderDto::Fabric);
        assert!(matches!(
            game.loader_version,
            Some(LoaderVersionPreferenceDto::Exact(version)) if version == "0.16.0"
        ));

        let vanilla = pack("").game().unwrap();
        assert_eq!(vanilla.mod_loader, ModLoaderDto::Vanilla);
        assert!(vanilla.loader_version.is_none());

        assert!(pack("liteloader = \"1.0\"").game().is_err());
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
            ("fabric", ModLoaderDto::Fabric),
            ("neoforge", ModLoaderDto::NeoForge),
            ("forge", ModLoaderDto::Forge),
            ("quilt", ModLoaderDto::Quilt),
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
            Some((ModLoaderDto::Forge, "1.0"))
        );
    }
}
