use aether_core_plugin_pdk::api::v0::{ReadInstanceFileParamsDto, WriteInstanceFileParamsDto};
use packwiz_format::PackwizSettings;

use crate::{ResultExt, features::instance};

/// Name of this plugin's settings file inside its per-instance directory.
pub const PACKWIZ_SETTINGS_FILE_NAME: &str = "packwiz.toml";

/// Read the settings through `read_instance_file`: the host does not promise the plugin a
/// mounted instance directory.
pub fn get_from_instance(instance_id: &str) -> crate::Result<PackwizSettings> {
    let relative_path =
        instance::instance_plugin_relative_path(instance_id, PACKWIZ_SETTINGS_FILE_NAME)?;

    let bytes = instance::read_instance_file(ReadInstanceFileParamsDto {
        instance_id: instance_id.to_owned(),
        relative_path,
    })
    .context(format!("Failed to read {PACKWIZ_SETTINGS_FILE_NAME}"))?;

    Ok(PackwizSettings::from_toml(&bytes)?)
}

/// Save the settings through `write_instance_file`, which also creates the parent directories.
pub fn save_to_instance(instance_id: &str, settings: &PackwizSettings) -> crate::Result<()> {
    let relative_path =
        instance::instance_plugin_relative_path(instance_id, PACKWIZ_SETTINGS_FILE_NAME)?;

    instance::write_instance_file(WriteInstanceFileParamsDto {
        instance_id: instance_id.to_owned(),
        relative_path,
        bytes: settings.to_toml()?.into_bytes(),
    })
}
