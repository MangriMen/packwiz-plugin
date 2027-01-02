//! Creates an instance from a `pack.toml` and installs the pack into it.

use aether_core_plugin_api::v0::{
    InstanceGameDto, NewInstanceDto, PackInfoDto, PluginImportInstanceDto, ProviderIdDto,
};

use crate::{
    Result,
    host::{Host, LogLevel},
    installer::InstalledFiles,
    pack::{PackLocation, PackwizPack},
    settings::PackwizSettings,
    update::{PackUpdate, is_another_game},
};

/// The importer and the updater in `capabilities.json`.
const CAPABILITY_ID: &str = "packwiz";

pub fn import(host: &dyn Host, params: &PluginImportInstanceDto) -> Result<()> {
    if params.importer_id != CAPABILITY_ID {
        return Err(format!("Unsupported importer: {}", params.importer_id).into());
    }

    let location = PackLocation::from(&params.source);
    let pack = PackwizPack::read(host, &location)?;
    host.debug(&format!("Pack loaded: {}", pack.name));
    host.log(LogLevel::Trace, &format!("Pack: {pack:?}"));

    let game = pack.game()?;
    let instance_id = create_instance(host, &pack, game.clone())?;
    host.debug(&format!("Instance created: {instance_id}"));

    // Before the settings: an instance with them and without the record is taken for an old one.
    let installed = InstalledFiles::start(host, &instance_id)?;

    let settings = PackwizSettings {
        pack_path: location.as_str().to_owned(),
        update_on_launch: true,
    };
    settings.save(host, &instance_id)?;
    host.debug(&format!("Pack settings saved: {settings:?}"));

    let report = PackUpdate {
        host,
        instance_id: &instance_id,
        location,
        pack,
        installed,
    }
    .install(&game)?;

    // An importer cannot tell the launcher of a new game, as an updater does.
    if report
        .game
        .is_some_and(|installed| is_another_game(&game, &installed))
    {
        return Err(
            "The pack moved to another game while it was being installed. Update the instance."
                .into(),
        );
    }
    host.debug("Import completed successfully");

    Ok(())
}

fn create_instance(host: &dyn Host, pack: &PackwizPack, game: InstanceGameDto) -> Result<String> {
    let new_instance = NewInstanceDto {
        name: pack.name.clone(),
        game_version: game.game_version,
        mod_loader: game.mod_loader,
        loader_version: game.loader_version,
        icon_path: None,
        skip_install_instance: None,
        pack_info: Some(PackInfoDto {
            provider_id: ProviderIdDto {
                plugin_id: host.plugin_id()?,
                capability_id: CAPABILITY_ID.to_owned(),
            },
            modpack_id: "packwiz".to_owned(),
            // Only a label to the launcher: empty for a pack that names no version.
            version_id: pack.version.clone().unwrap_or_default(),
        }),
    };
    host.debug(&format!("Creating instance: {new_instance:?}"));

    host.create_instance(new_instance)
}

#[cfg(test)]
mod tests {
    use aether_core_plugin_api::v0::{ImportSourceDto, LoaderVersionPreferenceDto, ModLoaderDto};

    use super::*;
    use crate::{
        host::fake::{FakeHost, INSTANCE, PLUGIN, exit},
        update::update,
    };

    const URL: &str = "https://a.b/pack.toml";
    const FILE: &str = "/mnt/d/Мои паки/pack.toml";

    const PACK: &str = r#"
name = "Test"
version = "1.2.3"

[index]
file = "index.toml"
hash-format = "sha256"
hash = "00"

[versions]
minecraft = "1.20.4"
neoforge = "20.4.237"
"#;

    fn params(source: ImportSourceDto) -> PluginImportInstanceDto {
        PluginImportInstanceDto {
            importer_id: "packwiz".to_owned(),
            source,
        }
    }

    fn url() -> PluginImportInstanceDto {
        params(ImportSourceDto::Url {
            url: URL.to_owned(),
        })
    }

    #[test]
    fn should_create_the_instance_of_the_pack() {
        let host = FakeHost::default();
        host.put_on_web(URL, PACK);

        import(&host, &url()).unwrap();

        let created = host.created.borrow();
        let [instance] = &created[..] else {
            panic!("{created:?}")
        };
        assert_eq!(instance.name, "Test");
        assert_eq!(instance.game_version, "1.20.4");
        assert_eq!(instance.mod_loader, ModLoaderDto::NeoForge);
        assert!(matches!(
            &instance.loader_version,
            Some(LoaderVersionPreferenceDto::Exact(version)) if version == "20.4.237"
        ));
        let pack_info = instance.pack_info.as_ref().unwrap();
        assert_eq!(pack_info.version_id, "1.2.3");
        assert_eq!(pack_info.provider_id.plugin_id, PLUGIN);
        assert_eq!(pack_info.provider_id.capability_id, "packwiz");
    }

    #[test]
    fn should_save_the_source_and_give_it_to_the_installer() {
        let file = params(ImportSourceDto::File {
            path: FILE.to_owned(),
        });

        for (params, source) in [(url(), URL), (file, FILE)] {
            let host = FakeHost::default();
            host.put_on_web(URL, PACK);
            host.put_on_disk(FILE, PACK);

            import(&host, &params).unwrap();

            assert_eq!(
                PackwizSettings::load(&host, INSTANCE).unwrap(),
                PackwizSettings {
                    pack_path: source.to_owned(),
                    update_on_launch: true
                }
            );
            let commands = host.commands.borrow();
            assert_eq!(commands.len(), 1);
            assert_eq!(commands[0].args.last().unwrap(), source);
        }
    }

    #[test]
    fn should_let_the_user_finish_the_installation_when_the_installer_failed() {
        let mut host = FakeHost::default();
        host.put_on_web(URL, PACK);
        host.installer = Box::new(|_, _| Ok(exit(1)));
        assert!(import(&host, &url()).is_err());

        host.installer = Box::new(|_, _| Ok(exit(0)));
        let game = PackwizPack::read(&host, &PackLocation::Url(URL.to_owned()))
            .and_then(|pack| pack.game())
            .unwrap();
        assert!(update(&host, INSTANCE, &game).is_ok());
    }

    #[test]
    fn should_fail_when_the_pack_moved_to_another_game_meanwhile() {
        let mut host = FakeHost::default();
        host.put_on_web(URL, PACK);
        host.installer = Box::new(|host, _| {
            host.put_on_web(URL, PACK.replace("1.20.4", "1.21.1"));
            host.record_pack(URL, "{}");
            Ok(exit(0))
        });

        let error = import(&host, &url()).unwrap_err().to_string();

        assert!(error.contains("moved to another game"), "{error}");
    }

    #[test]
    fn should_create_nothing_when_the_pack_is_refused() {
        let other_importer = PluginImportInstanceDto {
            importer_id: "other".to_owned(),
            ..url()
        };

        for (params, pack, message) in [
            (
                other_importer,
                PACK.to_owned(),
                "Unsupported importer: other",
            ),
            (
                url(),
                PACK.replace("neoforge", "liteloader"),
                "Unsupported mod loader: liteloader 20.4.237",
            ),
            (
                url(),
                PACK.replace("name = \"Test\"", ""),
                "missing field `name`",
            ),
        ] {
            let host = FakeHost::default();
            host.put_on_web(URL, pack);

            let error = import(&host, &params).unwrap_err().to_string();

            assert!(error.contains(message), "{error}");
            assert!(host.created.borrow().is_empty());
        }
    }
}
