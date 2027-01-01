//! The plugin's settings of an instance, `packwiz.toml` in its folder there. They are read and
//! written through the host, which does not promise the plugin a mounted instance directory.

use aether_core_plugin_pdk::{
    self as pdk,
    api::v0::{ReadInstanceFileParamsDto, WriteInstanceFileParamsDto},
};
use packwiz_format::PackwizSettings;

use crate::ResultExt;

const FILE_NAME: &str = "packwiz.toml";

pub fn read(instance_id: &str) -> crate::Result<PackwizSettings> {
    let bytes = pdk::host::read_instance_file(ReadInstanceFileParamsDto {
        instance_id: instance_id.to_owned(),
        relative_path: relative_path(instance_id)?,
    })
    .context(format!("Failed to read {FILE_NAME}"))?;

    Ok(PackwizSettings::from_toml(&bytes)?)
}

/// The host also creates the parent directories.
pub fn save(instance_id: &str, settings: &PackwizSettings) -> crate::Result<()> {
    pdk::host::write_instance_file(WriteInstanceFileParamsDto {
        instance_id: instance_id.to_owned(),
        relative_path: relative_path(instance_id)?,
        bytes: settings.to_toml()?.into_bytes(),
    })
}

/// Path of the settings **relative to the instance root**, the form `read_instance_file` and
/// `write_instance_file` take.
///
/// The plugin only knows its own directory as a plugin-space path
/// (`/instances/<id>/.metadata/plugins/<plugin_id>`), which these host functions do not accept.
/// Both that path and the instance root come from the same host and the same space, so the
/// relative form is the second with the first stripped off. Computed rather than hardcoded:
/// neither this plugin's id nor the core's layout of `.metadata` belongs in the plugin.
fn relative_path(instance_id: &str) -> crate::Result<String> {
    let instance_dir = pdk::host::instance_get_dir(instance_id)?.path;
    let plugin_dir = pdk::host::instance_plugin_get_dir(instance_id)?.path;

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
