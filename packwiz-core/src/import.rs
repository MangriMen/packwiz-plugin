//! Creates an instance from a `pack.toml` and installs the pack into it.

use aether_core_plugin_api::v0::{
    InstanceGameDto, NewInstanceDto, PackInfoDto, PluginImportInstanceDto, ProviderIdDto,
};

use crate::{
    Result,
    host::{Host, LogLevel},
    installer::InstalledFiles,
    optional::OptionalFiles,
    pack::{PackLocation, PackwizPack},
    settings::PackwizSettings,
    update::{PackUpdate, is_another_game},
};

/// The importer and the updater in `capabilities.json`.
const CAPABILITY_ID: &str = "packwiz";

pub fn check_importer(importer_id: &str) -> Result<()> {
    if importer_id == CAPABILITY_ID {
        Ok(())
    } else {
        Err(format!("Unsupported importer: {importer_id}").into())
    }
}

pub fn import(host: &dyn Host, params: &PluginImportInstanceDto) -> Result<()> {
    check_importer(&params.importer_id)?;

    let location = PackLocation::from(&params.source);
    let pack = PackwizPack::read(host, &location)?;
    host.debug(&format!("Pack loaded: {}", pack.name));
    host.log(LogLevel::Trace, &format!("Pack: {pack:?}"));

    let game = pack.game()?;
    // Before there is an instance, which would stay behind when the pack cannot be read.
    let optional = OptionalFiles::read(host, &location, &pack, &InstalledFiles::default())?;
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

    let choices = params.optional_files.clone().unwrap_or_default();
    let report = PackUpdate {
        host,
        instance_id: &instance_id,
        location,
        pack,
        installed,
        choices: choices.into_iter().collect(),
        optional: Some(optional),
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
    use aether_core_plugin_api::v0::{
        ImportSourceDto, LoaderVersionPreferenceDto, ModLoaderDto, UpdateInstanceParamsDto,
    };

    use super::*;
    use crate::{
        host::fake::{
            FakeHost, FakePack, INSTANCE, PACK_URL, PLUGIN, RECORD, exit, network_error, optional,
        },
        update::update,
    };

    const FILE: &str = "/mnt/d/Мои паки/pack.toml";

    fn pack() -> FakePack {
        FakePack {
            version: "1.2.3",
            minecraft: "1.20.4",
            loader: "neoforge = \"20.4.237\"",
            files: vec![
                ("mods/map.pw.toml", optional("Map", "map.jar", true)),
                ("mods/light.pw.toml", optional("Light", "light.jar", true)),
            ],
        }
    }

    fn params(source: ImportSourceDto) -> PluginImportInstanceDto {
        PluginImportInstanceDto {
            importer_id: "packwiz".to_owned(),
            source,
            optional_files: None,
        }
    }

    fn url() -> PluginImportInstanceDto {
        params(ImportSourceDto::Url {
            url: PACK_URL.to_owned(),
        })
    }

    #[test]
    fn should_create_the_instance_of_the_pack() {
        let host = FakeHost::default();
        host.publish(&pack());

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

        for (params, source) in [(url(), PACK_URL), (file, FILE)] {
            let host = FakeHost::default();
            host.publish(&pack());
            for (url, body) in host.web.borrow().iter() {
                let path = url.replace("https://a.b", "/mnt/d/Мои паки");
                host.put_on_disk(&path, body);
            }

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
    fn should_give_the_choice_of_the_user_to_the_installer() {
        let mut host = FakeHost::default();
        host.publish(&pack());
        host.installer = Box::new(|host, _| {
            let files = &host.record()["cachedFiles"];
            assert_eq!(files["mods/map.pw.toml"]["optionValue"], false);
            assert_eq!(files["mods/light.pw.toml"]["optionValue"], true);
            host.finish(PACK_URL);
            Ok(exit(0))
        });
        let chosen = [("mods/map.pw.toml".to_owned(), false)];

        import(
            &host,
            &PluginImportInstanceDto {
                optional_files: Some(chosen.into()),
                ..url()
            },
        )
        .unwrap();

        assert_eq!(host.commands.borrow().len(), 1);
    }

    #[test]
    fn should_let_the_user_finish_the_installation_when_the_installer_failed() {
        let mut host = FakeHost::default();
        host.publish(&pack());
        host.installer = Box::new(|_, _| Ok(exit(1)));
        assert!(import(&host, &url()).is_err());

        host.installer = FakeHost::default().installer;
        let game = PackwizPack::read(&host, &PackLocation::from_pack_path(PACK_URL))
            .and_then(|pack| pack.game())
            .unwrap();
        let params = UpdateInstanceParamsDto {
            instance_id: INSTANCE.to_owned(),
            game,
            optional_files: None,
        };
        assert!(update(&host, &params).is_ok());
    }

    #[test]
    fn should_fail_when_the_pack_moved_to_another_game_meanwhile() {
        let mut host = FakeHost::default();
        host.publish(&pack());
        host.installer = Box::new(|host, _| {
            host.publish(&FakePack {
                minecraft: "1.21.1",
                ..pack()
            });
            host.finish(PACK_URL);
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
        let pack = pack().toml();

        for (params, pack, message) in [
            (other_importer, pack.clone(), "Unsupported importer: other"),
            (
                url(),
                pack.replace("neoforge", "liteloader"),
                "Unsupported mod loader: liteloader 20.4.237",
            ),
            (
                url(),
                pack.replace("name = \"Test\"", ""),
                "missing field `name`",
            ),
        ] {
            let host = FakeHost::default();
            host.put_on_web(PACK_URL, pack);

            let error = import(&host, &params).unwrap_err().to_string();

            assert!(error.contains(message), "{error}");
            assert!(host.created.borrow().is_empty());
        }
    }

    #[test]
    fn should_create_nothing_when_a_file_of_the_pack_cannot_be_read() {
        let mut host = FakeHost::default();
        host.publish(&pack());
        host.fails = Box::new(|url, _| url.ends_with("light.pw.toml").then(network_error));

        let error = import(&host, &url()).unwrap_err().to_string();

        assert!(error.contains("light.pw.toml"), "{error}");
        assert!(host.created.borrow().is_empty());
        assert!(!host.files.borrow().contains_key(RECORD));
    }
}
