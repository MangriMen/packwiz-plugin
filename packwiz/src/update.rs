//! Brings an instance up to date with its pack.

use aether_core_plugin_pdk::{self as pdk, api::v0::ChangeContentsParamsDto};
use packwiz_format::PackwizSettings;

use crate::{
    ResultExt,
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

    // The installer knows a content file only by its enabled name.
    let disabled = disabled_contents(instance_id)?;
    if let Some(contents) = &disabled {
        pdk::host::enable_contents(contents.clone())
            .inspect_err(|e| log(LogLevel::Error, e.to_string()))
            .context("Failed to enable contents")?;
    }

    // Whatever the installer did, the contents the user had disabled are disabled again before
    // its result is looked at.
    let updated = pdk::host::run_command(command).and_then(|output| installer::succeeded(&output));
    let restored = disabled.map_or(Ok(()), |contents| {
        pdk::host::disable_contents(contents)
            .inspect_err(|e| log(LogLevel::Error, e.to_string()))
            .context("Failed to disable contents")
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

/// The contents the user disabled, `None` when there are none.
fn disabled_contents(instance_id: &str) -> crate::Result<Option<ChangeContentsParamsDto>> {
    let paths: Vec<String> = pdk::host::list_content(instance_id)
        .inspect_err(|e| log(LogLevel::Error, e.to_string()))
        .context("Failed to list contents")?
        .files
        .into_values()
        .filter(|content| content.disabled)
        .map(|content| content.content_path)
        .collect();

    Ok((!paths.is_empty()).then(|| ChangeContentsParamsDto {
        instance_id: instance_id.to_owned(),
        paths,
    }))
}
