use aether_core_plugin_pdk::{
    self as pdk,
    api::v0::{
        LoaderVersionPreferenceDto, ModLoaderDto, NewInstanceDto, PackInfoDto, ProviderIdDto,
    },
};
use packwiz_format::{ModLoader, PackwizPack, PackwizSettings};

use crate::features::{
    host::{LogLevel, log},
    instance::instance_create,
};

pub fn create_instance_from_pack(pack: &PackwizPack, pack_path: &str) -> crate::Result<String> {
    let plugin_id = pdk::plugin_id()?;

    let (mod_loader, mod_loader_version) = match pack.versions.mod_loader()? {
        Some((loader, version)) => (mod_loader_dto(loader), Some(version.to_owned())),
        None => (ModLoaderDto::Vanilla, None),
    };

    log(
        LogLevel::Debug,
        format!(
            "Creating instance with mod_loader: {:?} version: {:?}",
            mod_loader, mod_loader_version
        ),
    );

    let new_instance = NewInstanceDto {
        name: pack.name.to_owned(),
        game_version: pack.versions.minecraft.to_owned(),
        mod_loader,
        loader_version: mod_loader_version.map(LoaderVersionPreferenceDto::Exact),
        icon_path: None,
        skip_install_instance: None,
        pack_info: Some(PackInfoDto {
            provider_id: ProviderIdDto {
                plugin_id,
                capability_id: "packwiz".to_owned(),
            },
            modpack_id: "packwiz".to_owned(),
            // Only a label to the launcher: empty for a pack that names no version.
            version_id: pack.version.clone().unwrap_or_default(),
        }),
    };

    log(LogLevel::Trace, format!("New instance: {:?}", new_instance));

    let instance_id = instance_create(new_instance).inspect_err(|e| {
        log(LogLevel::Error, format!("{e}"));
    })?;

    let pack_settings = PackwizSettings {
        pack_path: pack_path.to_string(),
        update_on_launch: true,
    };
    crate::api::settings::save_to_instance(&instance_id, &pack_settings)?;
    log(
        LogLevel::Debug,
        format!("Pack settings saved: {:?}", pack_settings),
    );

    Ok(instance_id)
}

fn mod_loader_dto(loader: ModLoader) -> ModLoaderDto {
    match loader {
        ModLoader::Fabric => ModLoaderDto::Fabric,
        ModLoader::NeoForge => ModLoaderDto::NeoForge,
        ModLoader::Forge => ModLoaderDto::Forge,
        ModLoader::Quilt => ModLoaderDto::Quilt,
    }
}
