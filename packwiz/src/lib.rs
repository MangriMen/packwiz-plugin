//! The functions the launcher calls. What they do is in `packwiz-core`.

mod launcher;

use aether_core_plugin_pdk::{
    Wire,
    api::v0::{
        PackReportDto, PluginImportInstanceDto, PluginInternalEventDto, UpdateInstanceParamsDto,
    },
};
use extism_pdk::{FnResult, plugin_fn};
use packwiz_core::Host;

use launcher::{Launcher, failure};

#[plugin_fn]
pub fn on_load() -> FnResult<()> {
    Launcher.debug("Load packwiz plugin");
    Ok(())
}

#[plugin_fn]
pub fn on_unload() -> FnResult<()> {
    Launcher.debug("Unload packwiz plugin");
    Ok(())
}

#[plugin_fn]
pub fn import(Wire(params): Wire<PluginImportInstanceDto>) -> FnResult<()> {
    Ok(packwiz_core::import(&Launcher, &params).map_err(failure)?)
}

#[plugin_fn]
pub fn update(Wire(params): Wire<UpdateInstanceParamsDto>) -> FnResult<Wire<PackReportDto>> {
    let report = packwiz_core::update(&Launcher, &params.instance_id, &params.game);
    Ok(Wire(report.map_err(failure)?))
}

#[plugin_fn]
pub fn handle_event(
    Wire(event): Wire<PluginInternalEventDto>,
) -> FnResult<Wire<Option<PackReportDto>>> {
    let PluginInternalEventDto::BeforeInstanceLaunch { instance_id, game } = event else {
        return Ok(Wire(None));
    };

    let report = packwiz_core::update_before_launch(&Launcher, &instance_id, &game);
    Ok(Wire(report.map_err(failure)?))
}
