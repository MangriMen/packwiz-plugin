//! Creates an instance from a `pack.toml` and installs the pack into it.

use aether_core_plugin_pdk::{
    self as pdk,
    api::v0::{
        ImportSourceDto, LoaderVersionPreferenceDto, ModLoaderDto, NewInstanceDto, PackInfoDto,
        PluginImportInstanceDto, ProviderIdDto,
    },
};
use packwiz_format::{ModLoader, PackwizPack, PackwizSettings};

use crate::{
    ResultExt,
    host::{LogLevel, http_get_bytes, log},
    settings, update,
};

/// The importer and the updater in `capabilities.json`.
const CAPABILITY_ID: &str = "packwiz";

pub fn import(params: &PluginImportInstanceDto) -> crate::Result<()> {
    if params.importer_id != CAPABILITY_ID {
        let message = format!("Unsupported importer: {}", params.importer_id);
        log(LogLevel::Error, message.clone());
        return Err(message.into());
    }

    let pack = read_pack(&params.source)?;
    log(LogLevel::Debug, format!("Pack loaded: {}", pack.name));
    log(LogLevel::Trace, format!("Pack: {pack:?}"));

    let instance_id = create_instance(&pack)?;
    log(LogLevel::Debug, format!("Instance created: {instance_id}"));

    // What `packwiz-installer` is given on every update: the URL as it is, or the plugin-side
    // path, which the host turns back into the host path (`/mnt/d/…` → `D:\…`) when it runs it.
    let pack_path = match &params.source {
        ImportSourceDto::Url { url } => url,
        ImportSourceDto::File { path } => path,
    };
    let settings = PackwizSettings {
        pack_path: pack_path.to_owned(),
        update_on_launch: true,
    };
    settings::save(&instance_id, &settings)?;
    log(
        LogLevel::Debug,
        format!("Pack settings saved: {settings:?}"),
    );

    update::update_with(&instance_id, &settings)?;
    log(LogLevel::Debug, "Import completed successfully");

    Ok(())
}

/// Download the `pack.toml` through the host, or read it from a folder the user granted the
/// plugin.
fn read_pack(source: &ImportSourceDto) -> crate::Result<PackwizPack> {
    let bytes = match source {
        ImportSourceDto::Url { url } => {
            http_get_bytes(url).context(format!("Failed to download pack from {url}"))?
        }
        ImportSourceDto::File { path } => {
            std::fs::read(path).map_err(|e| format!("Failed to read pack from {path}: {e}"))?
        }
    };

    Ok(PackwizPack::from_toml(&bytes)?)
}

fn create_instance(pack: &PackwizPack) -> crate::Result<String> {
    let (mod_loader, mod_loader_version) = match pack.versions.mod_loader()? {
        Some((loader, version)) => (mod_loader_dto(loader), Some(version.to_owned())),
        None => (ModLoaderDto::Vanilla, None),
    };

    let new_instance = NewInstanceDto {
        name: pack.name.clone(),
        game_version: pack.versions.minecraft.clone(),
        mod_loader,
        loader_version: mod_loader_version.map(LoaderVersionPreferenceDto::Exact),
        icon_path: None,
        skip_install_instance: None,
        pack_info: Some(PackInfoDto {
            provider_id: ProviderIdDto {
                plugin_id: pdk::plugin_id()?,
                capability_id: CAPABILITY_ID.to_owned(),
            },
            modpack_id: "packwiz".to_owned(),
            // Only a label to the launcher: empty for a pack that names no version.
            version_id: pack.version.clone().unwrap_or_default(),
        }),
    };
    log(
        LogLevel::Debug,
        format!("Creating instance: {new_instance:?}"),
    );

    let created = pdk::host::instance_create(new_instance)
        .inspect_err(|e| log(LogLevel::Error, e.to_string()))?;

    Ok(created.instance_id)
}

fn mod_loader_dto(loader: ModLoader) -> ModLoaderDto {
    match loader {
        ModLoader::Fabric => ModLoaderDto::Fabric,
        ModLoader::NeoForge => ModLoaderDto::NeoForge,
        ModLoader::Forge => ModLoaderDto::Forge,
        ModLoader::Quilt => ModLoaderDto::Quilt,
    }
}
