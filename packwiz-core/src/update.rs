//! Brings an instance up to date with its pack, and tells the launcher which game the pack is for.

use aether_core_plugin_api::v0::{HostError, InstanceGameDto, PackReportDto};

use crate::{
    Error, Result,
    host::Host,
    installer::{self, DisabledContents, InstalledFiles},
    pack::{PackLocation, PackwizPack},
    settings::PackwizSettings,
};

/// `current` is the game the instance runs, here and below.
pub fn update(
    host: &dyn Host,
    instance_id: &str,
    current: &InstanceGameDto,
) -> Result<PackReportDto> {
    let settings = PackwizSettings::load(host, instance_id)?;

    PackUpdate::prepare(host, instance_id, &settings)?.install(current)
}

/// `None` when the user does not want updates on a launch: what the pack is now says nothing of
/// the mods in the instance then.
pub fn update_before_launch(
    host: &dyn Host,
    instance_id: &str,
    current: &InstanceGameDto,
) -> Result<Option<PackReportDto>> {
    let settings = PackwizSettings::load(host, instance_id)?;
    if !settings.update_on_launch {
        return Ok(None);
    }

    let update = PackUpdate::prepare(host, instance_id, &settings)?;
    let game = update.pack.game()?;

    // Worlds cannot be taken back to an older Minecraft, so the move is the user's to start.
    if is_another_game(current, &game) {
        host.info(&format!(
            "Pack of instance {instance_id} has moved to another game, not updating on a launch"
        ));
        return Ok(Some(PackReportDto {
            waiting_game: Some(game),
            ..PackReportDto::default()
        }));
    }

    update.install(current).map(Some)
}

/// Another Minecraft or another loader: the mods of one do not run on the other. Those of another
/// version of the same loader are taken to.
fn is_another_game(current: &InstanceGameDto, game: &InstanceGameDto) -> bool {
    current.game_version != game.game_version || current.mod_loader != game.mod_loader
}

/// An update with everything it starts from.
pub struct PackUpdate<'a> {
    pub host: &'a dyn Host,
    pub instance_id: &'a str,
    pub location: PackLocation,
    pub pack: PackwizPack,
    pub installed: InstalledFiles,
}

impl<'a> PackUpdate<'a> {
    fn prepare(
        host: &'a dyn Host,
        instance_id: &'a str,
        settings: &PackwizSettings,
    ) -> Result<Self> {
        let installed = InstalledFiles::load(host, instance_id)?;
        let location = PackLocation::from_pack_path(&settings.pack_path);
        let pack = PackwizPack::read(host, &location)?;

        Ok(Self {
            host,
            instance_id,
            location,
            pack,
            installed,
        })
    }

    pub fn install(self, current: &InstanceGameDto) -> Result<PackReportDto> {
        let Self {
            host, instance_id, ..
        } = self;
        host.info(&format!("Updating pack in instance {instance_id}"));

        let changes_game = is_another_game(current, &self.pack.game()?);
        let command = installer::command(host, instance_id, self.location.as_str())?;

        let disabled = DisabledContents::enable(host, instance_id)?;
        let output = host.run_command(command);
        let ran = !matches!(
            &output,
            Err(Error(failure)) if matches!(failure.host, Some(HostError::CommandNotApproved { .. }))
        );
        let updated = output.and_then(|output| installer::succeeded(&output));

        // Empty when it cannot be read: a file that changed its name cannot be followed then.
        let after = InstalledFiles::load(host, instance_id)
            .inspect_err(|e| host.warn(&format!("Can't tell what the pack installed: {e}")))
            .unwrap_or_default();
        // Also after a failed update: what the user disabled must not come back on because of it.
        let restored = disabled.map_or(Ok(()), |contents| {
            contents.disable(&self.location, &self.installed, &after)
        });

        // The installer's failure is the one to report: the other one may only follow from it.
        if let (Err(_), Err(e)) = (&updated, &restored) {
            host.error(&e.to_string());
        }
        updated.and(restored).map_err(|e| {
            if ran && changes_game {
                e.with_files_changed()
            } else {
                e
            }
        })?;

        // The mods are new, and nobody knows for which game.
        let report = self.report(&after).map_err(Error::with_files_changed)?;
        host.info(&format!(
            "Pack in instance {instance_id} updated successfully!"
        ));

        Ok(report)
    }

    /// The installer reads `pack.toml` by itself, and may have got a newer one than the plugin.
    fn report(self, after: &InstalledFiles) -> Result<PackReportDto> {
        let pack = if after.is_of(&self.pack) {
            self.pack
        } else {
            PackwizPack::read(self.host, &self.location)?
        };

        Ok(PackReportDto {
            game: Some(pack.game()?),
            version_id: pack.version,
            waiting_game: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use aether_core_plugin_api::v0::{CommandRefusalDto, LoaderVersionPreferenceDto, ModLoaderDto};

    use super::*;
    use crate::host::fake::{FakeHost, INSTANCE, RECORD, SETTINGS, exit, host_error};

    const PACK_URL: &str = "https://a.b/pack.toml";
    const LIB: &str = "mods/lib-1.jar";
    const NEW_LIB: &str = "mods/lib-2.jar";
    const OTHER: &str = "mods/other.jar";

    fn record(lib: &str) -> String {
        format!(r#"{{"cachedFiles": {{"mods/lib.pw.toml": {{"cachedLocation": "{lib}"}}}}}}"#)
    }

    fn pack(version: &str, minecraft: &str, loader: &str) -> String {
        format!(
            r#"
name = "Test"
version = "{version}"

[index]
file = "index.toml"
hash-format = "sha256"
hash = "00"

[versions]
minecraft = "{minecraft}"
{loader}
"#
        )
    }

    /// What the instance runs.
    fn current() -> InstanceGameDto {
        InstanceGameDto {
            game_version: "1.20.1".to_owned(),
            mod_loader: ModLoaderDto::Fabric,
            loader_version: Some(LoaderVersionPreferenceDto::Exact("0.15.0".to_owned())),
        }
    }

    /// An instance with the pack installed, `lib` disabled and `other` not.
    fn installed() -> FakeHost {
        let host = FakeHost::default();
        host.put_on_web(PACK_URL, pack("1", "1.20.1", "fabric = \"0.15.0\""));
        host.put_in_instance(
            SETTINGS,
            format!("pack_path = \"{PACK_URL}\"\nupdate_on_launch = true"),
        );
        host.put_in_instance(RECORD, record(LIB));
        host.put_content(LIB, true);
        host.put_content(OTHER, false);
        host
    }

    /// What the installer does to `lib` when the pack renamed it.
    fn rename_lib(host: &FakeHost) {
        host.contents.borrow_mut().remove(LIB);
        host.put_content(NEW_LIB, false);
    }

    /// The user updates the pack.
    fn run(host: &FakeHost) -> Result<PackReportDto> {
        update(host, INSTANCE, &current())
    }

    fn launch(host: &FakeHost) -> Result<Option<PackReportDto>> {
        update_before_launch(host, INSTANCE, &current())
    }

    fn error<T: std::fmt::Debug>(result: Result<T>) -> String {
        result.unwrap_err().to_string()
    }

    fn files_changed<T: std::fmt::Debug>(result: Result<T>) -> bool {
        result.unwrap_err().0.files_changed
    }

    /// As words: the game has no `==`.
    fn words(game: Option<&InstanceGameDto>) -> String {
        let Some(game) = game else {
            return "none".to_owned();
        };
        let loader_version = match &game.loader_version {
            Some(LoaderVersionPreferenceDto::Exact(version)) => version,
            other => panic!("{other:?}"),
        };
        format!(
            "{} {:?} {loader_version}",
            game.game_version, game.mod_loader
        )
    }

    #[test]
    fn should_enable_the_disabled_contents_only_for_the_installer() {
        let mut host = installed();
        host.installer = Box::new(|host, _| {
            assert_eq!(host.disabled(), [""; 0]);
            Ok(exit(0))
        });

        run(&host).unwrap();

        assert_eq!(host.disabled(), [LIB]);
        assert_eq!(host.commands.borrow().len(), 1);
    }

    #[test]
    fn should_touch_no_content_when_nothing_is_disabled() {
        let host = installed();
        host.put_content(LIB, false);

        run(&host).unwrap();

        assert_eq!(host.disabled(), [""; 0]);
    }

    #[test]
    fn should_keep_a_renamed_file_disabled() {
        let mut host = installed();
        host.installer = Box::new(|host, _| {
            rename_lib(host);
            host.put_in_instance(RECORD, record(NEW_LIB));
            Ok(exit(0))
        });

        run(&host).unwrap();

        assert_eq!(host.disabled(), [NEW_LIB]);
    }

    #[test]
    fn should_keep_a_renamed_file_disabled_when_the_installer_did_not_finish() {
        let mut host = installed();
        host.put_on_web("https://a.b/mods/lib.pw.toml", "filename = \"lib-2.jar\"");
        host.installer = Box::new(|host, _| {
            rename_lib(host);
            Ok(exit(1))
        });

        assert!(error(run(&host)).contains("exited with code 1"));
        assert_eq!(host.disabled(), [NEW_LIB]);
    }

    #[test]
    fn should_disable_again_when_the_installer_was_not_allowed_to_run() {
        let mut host = installed();
        host.installer = Box::new(|_, _| Err("refused".into()));

        assert_eq!(error(run(&host)), "refused");
        assert_eq!(host.disabled(), [LIB]);
    }

    #[test]
    fn should_disable_again_when_enabling_failed_halfway() {
        let mut host = installed();
        host.put_content(OTHER, true);
        host.enable_at_most = Some(1);

        let error = error(run(&host));

        assert!(error.starts_with("Failed to enable contents: "), "{error}");
        assert_eq!(host.disabled(), [LIB, OTHER]);
        assert!(host.commands.borrow().is_empty());
    }

    #[test]
    fn should_report_the_installer_before_the_contents() {
        let mut host = installed();
        host.disable_fails = true;
        let disable = error(run(&host));
        assert!(
            disable.starts_with("Failed to disable contents: "),
            "{disable}"
        );
        // The launcher logs what is returned.
        assert!(host.errors.borrow().is_empty());

        host.put_content(LIB, true);
        host.installer = Box::new(|_, _| Ok(exit(1)));
        let installer = error(run(&host));
        assert!(installer.contains("exited with code 1"), "{installer}");
        assert_eq!(host.errors.take(), [disable]);
    }

    #[test]
    fn should_log_what_stayed_enabled_after_a_failed_enabling() {
        let mut host = installed();
        host.enable_at_most = Some(0);
        host.disable_fails = true;

        let error = error(run(&host));

        assert!(error.starts_with("Failed to enable contents: "), "{error}");
        assert_eq!(
            host.errors.take(),
            ["Failed to disable contents: a file is in use"]
        );
    }

    #[test]
    fn should_update_before_a_launch_only_when_asked_to() {
        let host = installed();
        assert!(launch(&host).unwrap().is_some());
        assert_eq!(host.commands.borrow().len(), 1);

        host.put_in_instance(
            SETTINGS,
            format!("pack_path = \"{PACK_URL}\"\nupdate_on_launch = false"),
        );
        assert!(launch(&host).unwrap().is_none());
        assert_eq!(host.commands.borrow().len(), 1);
    }

    #[test]
    fn should_not_run_the_installer_without_settings() {
        let host = FakeHost::default();

        assert!(run(&host).is_err());
        assert!(launch(&host).is_err());
        assert!(host.commands.borrow().is_empty());
    }

    #[test]
    fn should_explain_how_to_move_the_record_of_an_old_instance() {
        let host = installed();
        host.files.borrow_mut().remove(RECORD);

        for failure in [run(&host).unwrap_err(), launch(&host).unwrap_err()] {
            let message = failure.to_string();
            assert!(
                message.contains("to `.metadata/plugins/packwiz-under-test/` inside it"),
                "{message}"
            );
            assert!(!failure.0.files_changed);
        }
        assert!(host.commands.borrow().is_empty());

        host.put_in_instance(RECORD, record(LIB));
        run(&host).unwrap();
        assert_eq!(host.commands.borrow().len(), 1);
    }

    #[test]
    fn should_report_the_game_and_the_version_of_the_pack() {
        let host = installed();
        host.put_on_web(PACK_URL, pack("2", "1.20.1", "fabric = \"0.16.0\""));

        for report in [run(&host).unwrap(), launch(&host).unwrap().unwrap()] {
            assert_eq!(report.version_id.as_deref(), Some("2"));
            assert_eq!(words(report.game.as_ref()), "1.20.1 Fabric 0.16.0");
            assert!(report.waiting_game.is_none());
        }
    }

    #[test]
    fn should_move_to_another_game_only_when_the_user_updates() {
        for (minecraft, loader, game) in [
            ("1.21.1", "fabric = \"0.15.0\"", "1.21.1 Fabric 0.15.0"),
            ("1.20.1", "quilt = \"0.15.0\"", "1.20.1 Quilt 0.15.0"),
        ] {
            let host = installed();
            host.put_on_web(PACK_URL, pack("2", minecraft, loader));

            let report = launch(&host).unwrap().unwrap();
            assert_eq!(words(report.waiting_game.as_ref()), game);
            assert!(report.game.is_none());
            assert!(report.version_id.is_none());
            assert!(host.commands.borrow().is_empty());

            let report = run(&host).unwrap();
            assert_eq!(words(report.game.as_ref()), game);
            assert!(report.waiting_game.is_none());
            assert_eq!(host.commands.borrow().len(), 1);
        }
    }

    #[test]
    fn should_report_the_pack_the_installer_read() {
        let old = PackwizPack::read(&installed(), &PackLocation::Url(PACK_URL.to_owned())).unwrap();
        let record_of_old = format!(
            r#"{{"packFileHash": {{"type": "sha256", "value": "{}"}}}}"#,
            old.sha256
        );

        // The pack moved on after the installer was done: what it says now is not installed.
        let mut host = installed();
        host.installer = Box::new(move |host, _| {
            host.put_in_instance(RECORD, &record_of_old);
            host.put_on_web(PACK_URL, pack("2", "1.21.1", "fabric = \"0.16.0\""));
            Ok(exit(0))
        });
        let report = run(&host).unwrap();
        assert_eq!(report.version_id.as_deref(), Some("1"));
        assert_eq!(words(report.game.as_ref()), "1.20.1 Fabric 0.15.0");

        // It moved on before the installer read it.
        let mut host = installed();
        host.installer = Box::new(|host, _| {
            host.put_in_instance(
                RECORD,
                r#"{"packFileHash": {"type": "sha256", "value": "00"}}"#,
            );
            host.put_on_web(PACK_URL, pack("2", "1.21.1", "fabric = \"0.16.0\""));
            Ok(exit(0))
        });
        let report = run(&host).unwrap();
        assert_eq!(report.version_id.as_deref(), Some("2"));
        assert_eq!(words(report.game.as_ref()), "1.21.1 Fabric 0.16.0");
    }

    #[test]
    fn should_say_that_files_changed_when_an_update_to_another_game_broke_off() {
        let refused = || {
            host_error(HostError::CommandNotApproved {
                reason: CommandRefusalDto::Denied,
                message: "denied".to_owned(),
            })
        };
        let moved = || {
            let host = installed();
            host.put_on_web(PACK_URL, pack("2", "1.21.1", "fabric = \"0.16.0\""));
            host
        };

        let mut host = moved();
        host.installer = Box::new(|_, _| Ok(exit(1)));
        assert!(files_changed(run(&host)));

        let mut host = moved();
        host.disable_fails = true;
        assert!(files_changed(run(&host)));

        // The installer did not start.
        let mut host = moved();
        host.installer = Box::new(move |_, _| Err(refused()));
        assert!(!files_changed(run(&host)));

        // The game stays: the instance can be played with what is there.
        let mut host = installed();
        host.installer = Box::new(|_, _| Ok(exit(1)));
        assert!(!files_changed(run(&host)));
    }

    #[test]
    fn should_say_that_files_changed_when_the_game_of_the_new_mods_is_not_known() {
        let mut host = installed();
        host.installer = Box::new(|host, _| {
            host.web.borrow_mut().remove(PACK_URL);
            Ok(exit(0))
        });

        assert!(files_changed(run(&host)));
    }

    #[test]
    fn should_not_run_the_installer_for_a_pack_it_cannot_tell_the_game_of() {
        for pack in [
            "not a pack".to_owned(),
            pack("2", "1.20.1", "liteloader = \"1\""),
        ] {
            let host = installed();
            host.put_on_web(PACK_URL, pack);

            assert!(!files_changed(run(&host)));
            assert!(!files_changed(launch(&host)));
            assert!(host.commands.borrow().is_empty());
        }
    }
}
