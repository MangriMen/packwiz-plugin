//! The functions the launcher calls. What they do is in `packwiz-core`.

mod launcher;

use aether_core_plugin_pdk::{
    Wire,
    api::v0::{PluginImportInstanceDto, PluginInternalEventDto, UpdateInstanceParamsDto},
};
use extism_pdk::{FnResult, plugin_fn};
use packwiz_core::{Host, LogLevel};

use launcher::{Launcher, failure};

#[plugin_fn]
pub fn on_load() -> FnResult<()> {
    Launcher.log(LogLevel::Debug, "Load packwiz plugin");
    Ok(())
}

#[plugin_fn]
pub fn on_unload() -> FnResult<()> {
    Launcher.log(LogLevel::Debug, "Unload packwiz plugin");
    Ok(())
}

#[plugin_fn]
pub fn import(Wire(params): Wire<PluginImportInstanceDto>) -> FnResult<()> {
    Ok(packwiz_core::import(&Launcher, &params).map_err(failure)?)
}

#[plugin_fn]
pub fn update(Wire(params): Wire<UpdateInstanceParamsDto>) -> FnResult<()> {
    Ok(packwiz_core::update(&Launcher, &params.instance_id).map_err(failure)?)
}

#[plugin_fn]
pub fn handle_event(Wire(event): Wire<PluginInternalEventDto>) -> FnResult<()> {
    if let PluginInternalEventDto::BeforeInstanceLaunch { instance_id } = event {
        packwiz_core::update_before_launch(&Launcher, &instance_id).map_err(failure)?;
    }

    Ok(())
}
