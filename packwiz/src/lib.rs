//! The functions the launcher calls. Each one hands over to the module that does the work.

mod disabled;
mod host;
mod import;
mod installer;
mod settings;
mod update;

// The plugin's error is the SDK's: a host error keeps its kind on the way back to the launcher
// (a refused command or host reaches the user as such), and `ResultExt::context` puts the
// plugin's words in front of it.
pub(crate) use aether_core_plugin_pdk::{Result, ResultExt};

use aether_core_plugin_pdk::{
    Wire,
    api::v0::{PluginImportInstanceDto, PluginInternalEventDto, UpdateInstanceParamsDto},
};
use extism_pdk::{FnResult, plugin_fn};

use host::{LogLevel, log};

#[plugin_fn]
pub fn on_load() -> FnResult<()> {
    log(LogLevel::Debug, "Load packwiz plugin");
    Ok(())
}

#[plugin_fn]
pub fn on_unload() -> FnResult<()> {
    log(LogLevel::Debug, "Unload packwiz plugin");
    Ok(())
}

#[plugin_fn]
pub fn import(Wire(params): Wire<PluginImportInstanceDto>) -> FnResult<()> {
    Ok(import::import(&params)?)
}

#[plugin_fn]
pub fn update(Wire(params): Wire<UpdateInstanceParamsDto>) -> FnResult<()> {
    Ok(update::update(&params.instance_id)?)
}

#[plugin_fn]
pub fn handle_event(Wire(event): Wire<PluginInternalEventDto>) -> FnResult<()> {
    if let PluginInternalEventDto::BeforeInstanceLaunch { instance_id } = event {
        update::update_before_launch(&instance_id)?;
    }

    Ok(())
}
