//! Brings an instance up to date with its pack.

use aether_core_plugin_pdk as pdk;
use packwiz_format::PackwizSettings;

use crate::{
    disabled::DisabledContents,
    host::{LogLevel, log},
    installer, settings,
};

pub fn update(instance_id: &str) -> crate::Result<()> {
    update_with(instance_id, &settings::read(instance_id)?)
}

/// The update before a launch, for the instances whose settings ask for it.
pub fn update_before_launch(instance_id: &str) -> crate::Result<()> {
    let settings = settings::read(instance_id)?;

    if settings.update_on_launch {
        update_with(instance_id, &settings)?;
    }

    Ok(())
}

pub fn update_with(instance_id: &str, settings: &PackwizSettings) -> crate::Result<()> {
    log(
        LogLevel::Info,
        format!("Updating pack in instance {instance_id}"),
    );

    let command = installer::command(instance_id, &settings.pack_path)?;

    let disabled = DisabledContents::enable(instance_id)?;
    let updated = pdk::host::run_command(command).and_then(|output| installer::succeeded(&output));
    // Whatever the installer did, and before its result is looked at.
    let restored = disabled.map_or(Ok(()), |contents| {
        contents.disable(&settings.pack_path, updated.is_ok())
    });

    // The installer's failure goes first: the other one may only follow from it.
    updated?;
    restored?;

    log(
        LogLevel::Info,
        format!("Pack in instance {instance_id} updated successfully!"),
    );

    Ok(())
}
