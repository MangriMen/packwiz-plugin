//! The plugin's settings of an instance, `packwiz.toml` in its folder there.

use serde::{Deserialize, Serialize};

use crate::{Result, ResultExt, host::Host, parse, plugin_folder::plugin_folder};

const FILE_NAME: &str = "packwiz.toml";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct PackwizSettings {
    /// What `packwiz-installer` is given on every update: a URL, or the plugin-side path of a
    /// file, which the host turns into its own (`/mnt/d/…` → `D:\…`) when it runs the command.
    pub pack_path: String,
    pub update_on_launch: bool,
}

impl PackwizSettings {
    pub fn load(host: &dyn Host, instance_id: &str) -> Result<Self> {
        let bytes = host
            .read_instance_file(instance_id, &relative_path(host, instance_id)?)
            .context(format!("Failed to read {FILE_NAME}"))?;

        parse::toml(FILE_NAME, &bytes)
    }

    pub fn save(&self, host: &dyn Host, instance_id: &str) -> Result<()> {
        let toml =
            toml::to_string(self).map_err(|e| format!("Failed to serialize {FILE_NAME}: {e}"))?;

        host.write_instance_file(
            instance_id,
            &relative_path(host, instance_id)?,
            toml.into_bytes(),
        )
    }
}

fn relative_path(host: &dyn Host, instance_id: &str) -> Result<String> {
    Ok(format!("{}/{FILE_NAME}", plugin_folder(host, instance_id)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::{FakeHost, INSTANCE, SETTINGS};

    #[test]
    fn should_read_back_what_it_wrote() {
        let host = FakeHost::default();
        let settings = PackwizSettings {
            pack_path: r#"/mnt/d/Мои паки/"Пак" \ один/pack.toml"#.to_owned(),
            update_on_launch: true,
        };

        settings.save(&host, INSTANCE).unwrap();

        assert!(host.files.borrow().contains_key(SETTINGS));
        assert_eq!(PackwizSettings::load(&host, INSTANCE).unwrap(), settings);
    }

    #[test]
    fn should_refuse_missing_and_broken_settings() {
        let host = FakeHost::default();
        let error = || {
            PackwizSettings::load(&host, INSTANCE)
                .unwrap_err()
                .to_string()
        };

        let missing = error();
        assert!(
            missing.starts_with("Failed to read packwiz.toml: "),
            "{missing}"
        );

        host.put_in_instance(SETTINGS, "pack_path = \"pack.toml\"");
        let incomplete = error();
        assert!(
            incomplete.contains("missing field `update_on_launch`"),
            "{incomplete}"
        );

        for broken in [&b""[..], b"pack_path = ", b"pack_path = \"\xff\""] {
            host.put_in_instance(SETTINGS, broken);
            let broken = error();
            assert!(
                broken.starts_with("Failed to parse packwiz.toml: "),
                "{broken}"
            );
        }
    }
}
