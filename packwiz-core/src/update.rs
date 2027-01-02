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
            "Pack of instance {instance_id} is for another game, not updating on a launch"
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
pub fn is_another_game(current: &InstanceGameDto, game: &InstanceGameDto) -> bool {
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
        let ran = !output.as_ref().is_err_and(was_refused);
        let updated = output.and_then(|output| installer::succeeded(&output));

        let after = InstalledFiles::load(host, instance_id);
        // Also after a failed update: what the user disabled must not come back on because of it.
        let restored = disabled.map_or(Ok(()), |contents| {
            // Without the record a file that changed its name cannot be followed.
            let unknown = InstalledFiles::default();
            let after = after.as_ref().unwrap_or(&unknown);
            contents.disable(&self.location, &self.installed, after)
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

        // Without an answer nobody knows which game the files are for now.
        after
            .and_then(|after| self.report(&after, changes_game))
            .map_err(Error::with_files_changed)
    }

    /// What the instance has after the installer, which reads `pack.toml` by itself and may have
    /// got another one than the plugin.
    fn report(self, after: &InstalledFiles, changes_game: bool) -> Result<PackReportDto> {
        let Self {
            host, instance_id, ..
        } = self;

        let pack = if after.is_of(&self.pack) {
            self.pack
        } else if after.is_unchanged_since(&self.installed) {
            // The user can skip the update in the installer's window, which is a success to it.
            if changes_game {
                return Err("The update of the pack to another game was not finished".into());
            }
            host.warn(&format!(
                "Update of the pack in instance {instance_id} was skipped"
            ));
            return Ok(PackReportDto::default());
        } else {
            let pack = PackwizPack::read(host, &self.location)?;
            // A record that names no pack leaves both reads possible: fine while they agree.
            let is_known = if after.names_no_pack() {
                !is_another_game(&self.pack.game()?, &pack.game()?)
            } else {
                after.is_of(&pack)
            };
            if !is_known {
                return Err("The pack changed while it was being installed".into());
            }
            pack
        };

        host.info(&format!(
            "Pack in instance {instance_id} updated successfully!"
        ));
        Ok(PackReportDto {
            game: Some(pack.game()?),
            // Empty for a pack that names no version, as on an import: `None` keeps the old label.
            version_id: Some(pack.version.unwrap_or_default()),
            waiting_game: None,
        })
    }
}

/// Whether the host refused to start the command. Its other errors may come after the start.
fn was_refused(Error(failure): &Error) -> bool {
    matches!(
        failure.host,
        Some(
            HostError::CommandNotApproved { .. }
                | HostError::AccessDenied { .. }
                | HostError::InvalidArgument { .. }
                | HostError::NotFound { .. }
        )
    )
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

    /// Where the files of the pack are, as the record tells it.
    fn files(lib: &str) -> String {
        format!(r#"{{"mods/lib.pw.toml": {{"cachedLocation": "{lib}"}}}}"#)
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
        let host = FakeHost {
            installer: Box::new(|host, _| {
                host.record_pack(PACK_URL, &files(LIB));
                Ok(exit(0))
            }),
            ..FakeHost::default()
        };
        host.put_on_web(PACK_URL, pack("1", "1.20.1", "fabric = \"0.15.0\""));
        host.put_in_instance(
            SETTINGS,
            format!("pack_path = \"{PACK_URL}\"\nupdate_on_launch = true"),
        );
        host.record_pack(PACK_URL, &files(LIB));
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
            host.record_pack(PACK_URL, &files(NEW_LIB));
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

        host.record_pack(PACK_URL, &files(LIB));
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
        let newer = || pack("2", "1.21.1", "fabric = \"0.16.0\"");

        // The pack moved on after the installer was done: what it says now is not installed.
        let mut host = installed();
        host.installer = Box::new(move |host, _| {
            host.record_pack(PACK_URL, &files(NEW_LIB));
            host.put_on_web(PACK_URL, newer());
            Ok(exit(0))
        });
        let report = run(&host).unwrap();
        assert_eq!(report.version_id.as_deref(), Some("1"));
        assert_eq!(words(report.game.as_ref()), "1.20.1 Fabric 0.15.0");

        // It moved on before the installer read it.
        let mut host = installed();
        host.installer = Box::new(move |host, _| {
            host.put_on_web(PACK_URL, newer());
            host.record_pack(PACK_URL, &files(NEW_LIB));
            Ok(exit(0))
        });
        let report = run(&host).unwrap();
        assert_eq!(report.version_id.as_deref(), Some("2"));
        assert_eq!(words(report.game.as_ref()), "1.21.1 Fabric 0.16.0");

        // Some files failed to download, and the user went on without them.
        let mut host = installed();
        host.put_on_web(PACK_URL, newer());
        host.installer = Box::new(|host, _| {
            host.put_in_instance(RECORD, r#"{"cachedFiles": {}}"#);
            Ok(exit(0))
        });
        let report = run(&host).unwrap();
        assert_eq!(words(report.game.as_ref()), "1.21.1 Fabric 0.16.0");
    }

    /// As after an update that did all but disable again what the user had disabled.
    #[test]
    fn should_report_the_pack_that_is_installed_already() {
        let mut host = installed();
        host.put_on_web(PACK_URL, pack("2", "1.21.1", "fabric = \"0.16.0\""));
        host.record_pack(PACK_URL, &files(LIB));
        host.installer = Box::new(|_, _| Ok(exit(0)));

        let report = run(&host).unwrap();

        assert_eq!(words(report.game.as_ref()), "1.21.1 Fabric 0.16.0");
    }

    #[test]
    fn should_report_nothing_when_the_user_skipped_the_update() {
        let skipping = |pack: String| {
            let mut host = installed();
            host.put_on_web(PACK_URL, pack);
            host.installer = Box::new(|_, _| Ok(exit(0)));
            host
        };

        let report = run(&skipping(pack("2", "1.20.1", "fabric = \"0.16.0\""))).unwrap();
        assert!(report.game.is_none());
        assert!(report.version_id.is_none());

        // The old files may be partly gone.
        let host = skipping(pack("2", "1.21.1", "fabric = \"0.16.0\""));
        assert!(files_changed(run(&host)));
    }

    #[test]
    fn should_clear_the_label_when_the_pack_names_no_version() {
        let host = installed();
        host.put_on_web(
            PACK_URL,
            pack("2", "1.20.1", "fabric = \"0.15.0\"").replace("version = \"2\"", ""),
        );

        assert_eq!(run(&host).unwrap().version_id.as_deref(), Some(""));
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
            host.put_in_instance(RECORD, "{}");
            host.web.borrow_mut().remove(PACK_URL);
            Ok(exit(0))
        });
        assert!(files_changed(run(&host)));

        // Some files failed to download, and the pack moved on: the mods are of either game.
        let mut host = installed();
        host.installer = Box::new(|host, _| {
            host.put_in_instance(RECORD, "{}");
            host.put_on_web(PACK_URL, pack("2", "1.21.1", "fabric = \"0.16.0\""));
            Ok(exit(0))
        });
        assert!(files_changed(run(&host)));

        // Of neither the pack before the installer nor the one after it.
        let mut host = installed();
        host.installer = Box::new(|host, _| {
            host.put_in_instance(
                RECORD,
                r#"{"packFileHash": {"type": "sha256", "value": "00"}}"#,
            );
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
