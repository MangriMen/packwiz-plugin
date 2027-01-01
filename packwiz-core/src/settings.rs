//! The plugin's settings of an instance, `packwiz.toml` in its folder there. They are read and
//! written through the host, which does not promise the plugin a mounted instance directory.

use serde::{Deserialize, Serialize};

use crate::{Result, ResultExt, host::Host, parse};

const FILE_NAME: &str = "packwiz.toml";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct PackwizSettings {
    /// What `packwiz-installer` is given: a URL, or the plugin-side path of a file.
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

/// Path of the settings **relative to the instance root**, the form the host takes.
///
/// The plugin only knows its own directory as a plugin-space path
/// (`/instances/<id>/.metadata/plugins/<plugin_id>`), which the host functions for instance
/// files do not accept. Both that path and the instance root come from the same host and the
/// same space, so the relative form is the second with the first stripped off. Computed rather
/// than hardcoded: neither this plugin's id nor the core's layout of `.metadata` belongs in the
/// plugin.
fn relative_path(host: &dyn Host, instance_id: &str) -> Result<String> {
    let instance_dir = host.instance_dir(instance_id)?;
    let plugin_dir = host.instance_plugin_dir(instance_id)?;

    // The `/` is stripped on its own: without it an instance `a` would look like a prefix of an
    // instance `ab`, and the relative path would silently point elsewhere.
    let relative = plugin_dir
        .strip_prefix(instance_dir.as_str())
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|rest| !rest.is_empty())
        .ok_or_else(|| {
            format!("Plugin directory {plugin_dir} is not inside instance directory {instance_dir}")
        })?;

    Ok(format!("{relative}/{FILE_NAME}"))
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

    #[test]
    fn should_refuse_a_plugin_folder_outside_the_instance() {
        for dir in ["/instances/one-more/plugin", "/instances/one", "/plugin"] {
            let host = FakeHost {
                plugin_dir: dir.to_owned(),
                ..FakeHost::default()
            };

            let error = relative_path(&host, INSTANCE).unwrap_err().to_string();
            assert!(
                error.contains("is not inside instance directory"),
                "{error}"
            );
        }
    }
}
