//! Brings an instance up to date with its pack, and tells the launcher which game the pack is for.

use std::collections::{BTreeMap, HashMap, HashSet};

use aether_core_plugin_api::v0::{
    HostError, InstanceGameDto, OutputDto, PackReportDto, UpdateInstanceParamsDto,
};

use crate::{
    Error, Result,
    host::{Content, Host},
    installer::{self, DisabledContents, InstalledFiles},
    optional::OptionalFiles,
    pack::{PackLocation, PackwizPack},
    settings::PackwizSettings,
};

pub fn update(host: &dyn Host, params: &UpdateInstanceParamsDto) -> Result<PackReportDto> {
    let instance_id = &params.instance_id;
    let settings = PackwizSettings::load(host, instance_id)?;

    PackUpdate::read(host, instance_id, &settings)?
        .choose(params.optional_files.as_ref())?
        .install(&params.game)
}

/// `current` is the game the instance runs, here and below.
///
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

    let update = PackUpdate::read(host, instance_id, &settings)?;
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

    update.choose(None)?.install(current).map(Some)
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
    /// Which optional files the user wants, by their ids. One that is not here is new, and is
    /// taken or not as the pack has it.
    pub choices: BTreeMap<String, bool>,
    /// The optional files of `pack`. `None` while there is nothing to change in the record.
    pub optional: Option<OptionalFiles>,
}

impl<'a> PackUpdate<'a> {
    fn read(host: &'a dyn Host, instance_id: &'a str, settings: &PackwizSettings) -> Result<Self> {
        let installed = InstalledFiles::load(host, instance_id)?;
        let location = PackLocation::from_pack_path(&settings.pack_path);
        let pack = PackwizPack::read(host, &location)?;

        Ok(Self {
            host,
            instance_id,
            location,
            pack,
            choices: installed.choices(),
            installed,
            optional: None,
        })
    }

    /// `asked` is what the user chose just now, if they were asked.
    fn choose(mut self, asked: Option<&HashMap<String, bool>>) -> Result<Self> {
        // The record already has every optional file of the pack it was written for.
        if asked.is_some() || !self.installed.is_of(&self.pack) {
            self.read_optional()?;
        }

        let asked = asked.into_iter().flatten();
        self.choices
            .extend(asked.map(|(id, &take)| (id.clone(), take)));
        Ok(self)
    }

    fn read_optional(&mut self) -> Result<()> {
        let optional = OptionalFiles::read(self.host, &self.location, &self.pack, &self.installed)?;
        self.optional = Some(optional);
        Ok(())
    }

    pub fn install(mut self, current: &InstanceGameDto) -> Result<PackReportDto> {
        let instance_id = self.instance_id;
        self.host
            .info(&format!("Updating pack in instance {instance_id}"));

        let changes_game = is_another_game(current, &self.pack.game()?);
        self.run_installer(changes_game)?;

        // The installer reads `pack.toml` by itself, and may have got a newer one.
        if !self.installed.is_of(&self.pack) {
            // Until that is settled nobody knows which game the files are for.
            self.catch_up().map_err(Error::with_files_changed)?;
        }

        self.host.info(&format!(
            "Pack in instance {instance_id} updated successfully!"
        ));
        let undecided = self
            .optional
            .map_or(0, |optional| optional.count_undecided(&self.choices));
        Ok(PackReportDto {
            game: Some(self.pack.game()?),
            // Empty for a pack that names no version, as on an import: `None` keeps the old label.
            version_id: Some(self.pack.version.unwrap_or_default()),
            waiting_game: None,
            optional_to_choose: u32::try_from(undecided).unwrap_or(u32::MAX),
        })
    }

    /// The record the installer left. When it got another pack than the plugin, and that one
    /// brought a new optional file, it did not find the file in the record and took them all.
    /// That must not pass for the choice of the user, whatever fails after this.
    fn load_installed(&self) -> Result<InstalledFiles> {
        let left = InstalledFiles::load(self.host, self.instance_id)?;
        if left.is_of(&self.pack) {
            return Ok(left);
        }

        let mut record = left.clone();
        record.restore_choices(&self.choices);
        if record != left {
            record.save(self.host, self.instance_id)?;
        }
        Ok(record)
    }

    /// Make up for a pack that changed between the plugin and the installer.
    fn catch_up(&mut self) -> Result<()> {
        self.pack = PackwizPack::read(self.host, &self.location)?;
        self.read_optional()?;

        let is_done =
            self.installed.is_of(&self.pack) && self.record_to_install() == self.installed;
        if !is_done {
            self.run_installer(true)?;
        }

        if self.installed.is_of(&self.pack) {
            Ok(())
        } else {
            Err("The pack changed while it was being installed. Update it again.".into())
        }
    }

    /// The record that tells the installer what to take.
    fn record_to_install(&self) -> InstalledFiles {
        let mut record = self.installed.clone();

        if let Some(optional) = &self.optional {
            record.forget_dropped(&optional.index);
            for file in &optional.files {
                let take = self.choices.get(file.id()).copied();
                record.choose(&file.file, take.unwrap_or(file.default));
            }
        }
        record
    }

    /// The record after an installer that did not finish: it writes its own at the very end.
    /// `before` are the contents the instance had before that run.
    fn record_of_failure(&self, before: &[Content]) -> InstalledFiles {
        let mut record = self.installed.clone();
        let Some(optional) = &self.optional else {
            return record;
        };

        // A file that was there before may be the user's own, and one in the record is deleted
        // when the pack drops it.
        let before: HashSet<&str> = before.iter().map(|content| content.path.as_str()).collect();
        let present = installer::present_contents(self.host, self.instance_id);
        for (entry, target) in &optional.targets {
            if present.contains(target) && !before.contains(target.as_str()) {
                record.note_left(entry, target, &present);
            }
        }

        for file in &optional.files {
            // The user was not told of the other ones, so they stay new.
            if let Some(&take) = self.choices.get(file.id()) {
                record.choose(&file.file, take);
            }
        }
        record
    }

    /// Run the installer once. After it `installed` is what it left.
    fn run_installer(&mut self, changes_game: bool) -> Result<()> {
        let (host, instance_id) = (self.host, self.instance_id);
        let command = installer::command(host, instance_id, self.location.as_str())?;

        let before = installer::list_contents(host, instance_id)?;
        let disabled = DisabledContents::enable(host, instance_id, &before)?;
        let record = self.record_to_install();
        let saved = if record == self.installed {
            Ok(())
        } else {
            record.save(host, instance_id)
        };
        let mut ran = false;
        let output = saved.and_then(|()| {
            let output = host.run_command(command);
            ran = !output.as_ref().is_err_and(was_refused);
            output
        });
        let updated = output.and_then(|output| self.check(&output));

        if updated.is_err() {
            let left = self.record_of_failure(&before);
            if left != record
                && let Err(e) = left.save(host, instance_id)
            {
                host.error(&e.to_string());
            }
        }

        let after = self.load_installed();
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

        // Without the record nobody knows which game the files are for now.
        self.installed = after.map_err(Error::with_files_changed)?;
        Ok(())
    }

    fn check(&self, output: &OutputDto) -> Result<()> {
        installer::succeeded(output).map_err(|e| {
            self.host.warn(&format!(
                "packwiz-installer printed:\n{}",
                installer::printed(output)
            ));

            let index = self.optional.as_ref().map(|optional| &optional.index);
            let files =
                installer::manual_downloads(self.host, &self.location, &self.pack, index, output);
            if files.is_empty() {
                e
            } else {
                Error::manual_downloads(files)
            }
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
    use aether_core_plugin_api::v0::{
        CommandRefusalDto, LoaderVersionPreferenceDto, ManualDownloadDto, ModLoaderDto,
    };
    use serde_json::{Value, json};

    use super::*;
    use crate::{
        host::fake::{
            FakeHost, FakePack, INSTANCE, MANUAL_STDERR, PACK_URL, RECORD, SETTINGS, exit,
            host_error, network_error, optional, required,
        },
        pack::FileHash,
    };

    const LIB: &str = "mods/lib-1.jar";
    const NEW_LIB: &str = "mods/lib-2.jar";
    const OTHER: &str = "mods/other.jar";

    /// Where the files of the pack are, as the record tells it.
    fn files(lib: &str) -> String {
        format!(r#"{{"mods/lib.pw.toml": {{"cachedLocation": "{lib}"}}}}"#)
    }

    fn pack(version: &'static str, minecraft: &'static str, loader: &'static str) -> FakePack {
        FakePack {
            version,
            minecraft,
            loader,
            files: Vec::new(),
        }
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
                host.record_pack(&files(LIB));
                Ok(exit(0))
            }),
            ..FakeHost::with_instance()
        };
        host.publish(&pack("1", "1.20.1", "fabric = \"0.15.0\""));
        host.record_pack(&files(LIB));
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
        run_with(host, None)
    }

    /// The user updates the pack after they were asked what to take.
    fn run_with(host: &FakeHost, choice: Option<&[(&str, bool)]>) -> Result<PackReportDto> {
        let choice = choice.map(|files| {
            files
                .iter()
                .map(|&(id, take)| (id.to_owned(), take))
                .collect()
        });
        update(
            host,
            &UpdateInstanceParamsDto {
                instance_id: INSTANCE.to_owned(),
                game: current(),
                optional_files: choice,
            },
        )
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
            host.record_pack(&files(NEW_LIB));
            Ok(exit(0))
        });

        run(&host).unwrap();

        assert_eq!(host.disabled(), [NEW_LIB]);
    }

    #[test]
    fn should_keep_a_renamed_file_disabled_when_the_installer_did_not_finish() {
        let mut host = installed();
        host.put_on_web("https://a.b/mods/lib.pw.toml", required("Lib", "lib-2.jar"));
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

        host.record_pack(&files(LIB));
        run(&host).unwrap();
        assert_eq!(host.commands.borrow().len(), 1);
    }

    #[test]
    fn should_report_the_game_and_the_version_of_the_pack() {
        let host = installed();
        host.publish(&pack("2", "1.20.1", "fabric = \"0.16.0\""));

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
            host.publish(&pack("2", minecraft, loader));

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
            host.record_pack(&files(NEW_LIB));
            host.publish(&newer());
            Ok(exit(0))
        });
        let report = run(&host).unwrap();
        assert_eq!(report.version_id.as_deref(), Some("1"));
        assert_eq!(words(report.game.as_ref()), "1.20.1 Fabric 0.15.0");

        // It moved on before the installer read it.
        let mut host = installed();
        host.installer = Box::new(move |host, _| {
            host.publish(&newer());
            host.record_pack(&files(NEW_LIB));
            Ok(exit(0))
        });
        let report = run(&host).unwrap();
        assert_eq!(report.version_id.as_deref(), Some("2"));
        assert_eq!(words(report.game.as_ref()), "1.21.1 Fabric 0.16.0");
        assert_eq!(host.commands.borrow().len(), 1);
    }

    /// As after an update that did all but disable again what the user had disabled.
    #[test]
    fn should_report_the_pack_that_is_installed_already() {
        let mut host = installed();
        host.publish(&pack("2", "1.21.1", "fabric = \"0.16.0\""));
        host.record_pack(&files(LIB));
        host.installer = Box::new(|_, _| Ok(exit(0)));

        let report = run(&host).unwrap();

        assert_eq!(words(report.game.as_ref()), "1.21.1 Fabric 0.16.0");
    }

    #[test]
    fn should_clear_the_label_when_the_pack_names_no_version() {
        let host = installed();
        let pack = pack("2", "1.20.1", "fabric = \"0.15.0\"").toml();
        host.put_on_web(PACK_URL, pack.replace("version = \"2\"", ""));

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
            host.publish(&pack("2", "1.21.1", "fabric = \"0.16.0\""));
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

        // Of neither the pack before the installer nor the one after it, twice.
        let mut host = installed();
        host.installer = Box::new(|host, _| {
            host.put_in_instance(
                RECORD,
                r#"{"packFileHash": {"type": "sha256", "value": "00"}}"#,
            );
            Ok(exit(0))
        });
        assert!(files_changed(run(&host)));
        assert_eq!(host.commands.borrow().len(), 2);
    }

    #[test]
    fn should_not_run_the_installer_for_a_pack_it_cannot_tell_the_game_of() {
        for pack in [
            "not a pack".to_owned(),
            pack("2", "1.20.1", "liteloader = \"1\"").toml(),
        ] {
            let host = installed();
            host.put_on_web(PACK_URL, pack);

            assert!(!files_changed(run(&host)));
            assert!(!files_changed(launch(&host)));
            assert!(host.commands.borrow().is_empty());
        }
    }

    const MAP: &str = "mods/map.pw.toml";
    const LIGHT: &str = "mods/light.pw.toml";

    /// A pack with two optional files: one it takes by default and one it does not.
    fn with_options(version: &'static str) -> FakePack {
        FakePack {
            version,
            files: vec![
                (MAP, optional("Map", "map.jar", true)),
                (LIGHT, optional("Light", "light.jar", false)),
            ],
            ..FakePack::default()
        }
    }

    /// An instance the pack of [`with_options`] has just come to.
    fn before_options() -> FakeHost {
        let host = FakeHost::with_instance();
        host.publish(&FakePack::default());
        host.record_pack("{}");
        host.publish(&with_options("2"));
        host
    }

    /// Whether the record tells the installer to take the file, `null` when it does not tell.
    fn taken(host: &FakeHost, id: &str) -> Value {
        let file = &host.record()["cachedFiles"][id];
        if file["isOptional"] == true {
            file["optionValue"].clone()
        } else {
            Value::Null
        }
    }

    #[test]
    fn should_tell_the_installer_what_the_user_chose() {
        let mut host = before_options();
        host.installer = Box::new(|host, _| {
            assert_eq!(taken(host, MAP), false);
            assert_eq!(taken(host, LIGHT), true);
            host.finish(PACK_URL);
            Ok(exit(0))
        });

        let report = run_with(&host, Some(&[(MAP, false), (LIGHT, true), ("gone", true)])).unwrap();

        assert_eq!(report.optional_to_choose, 0);
        assert_eq!(host.commands.borrow().len(), 1);
        assert!(host.record()["cachedFiles"].get("gone").is_none());
    }

    #[test]
    fn should_take_new_files_as_the_pack_has_them_on_a_launch() {
        let host = before_options();

        let report = launch(&host).unwrap().unwrap();
        assert_eq!(report.optional_to_choose, 2);
        assert_eq!(taken(&host, MAP), true);
        assert_eq!(taken(&host, LIGHT), false);

        // The next version brings nothing to choose.
        host.publish(&with_options("3"));
        assert_eq!(launch(&host).unwrap().unwrap().optional_to_choose, 0);
    }

    #[test]
    fn should_keep_the_choice_in_the_next_versions() {
        let host = before_options();
        run_with(&host, Some(&[(MAP, false), (LIGHT, true)])).unwrap();

        host.publish(&with_options("3"));
        run(&host).unwrap();

        assert_eq!(taken(&host, MAP), false);
        assert_eq!(taken(&host, LIGHT), true);
    }

    #[test]
    fn should_make_the_installer_delete_a_file_that_is_not_wanted_any_more() {
        let mut host = before_options();
        host.record_pack(&format!(
            r#"{{"{MAP}": {{"isOptional": true, "optionValue": true, "cachedLocation": "mods/map.jar"}},
                 "{LIGHT}": {{"isOptional": true, "optionValue": false}}}}"#
        ));
        host.installer = Box::new(|host, _| {
            // With the hash the installer takes the pack for an installed one, and does nothing.
            assert_eq!(host.record()["packFileHash"], Value::Null);
            host.finish(PACK_URL);
            Ok(exit(0))
        });

        run_with(&host, Some(&[(MAP, false)])).unwrap();

        assert_eq!(taken(&host, MAP), false);
    }

    #[test]
    fn should_read_only_the_pack_file_when_it_did_not_change() {
        let host = before_options();
        run(&host).unwrap();
        host.requests.take();

        launch(&host).unwrap();

        let requests = host.requests.take();
        assert!(requests.iter().all(|url| url == PACK_URL), "{requests:?}");
    }

    #[test]
    fn should_not_run_the_installer_when_a_file_of_the_pack_cannot_be_read() {
        let mut host = before_options();
        let before = host.record();
        host.fails = Box::new(|url, _| url.ends_with(LIGHT).then(network_error));

        assert!(!files_changed(run(&host)));
        assert!(launch(&host).is_err());

        assert!(host.commands.borrow().is_empty());
        assert_eq!(host.record(), before);
    }

    #[test]
    fn should_ask_again_after_a_failed_launch_but_not_after_a_choice() {
        let mut host = before_options();
        host.installer = Box::new(|_, _| Ok(exit(1)));

        launch(&host).unwrap_err();
        assert_eq!(taken(&host, MAP), Value::Null);
        assert_eq!(taken(&host, LIGHT), Value::Null);

        run_with(&host, Some(&[(MAP, false)])).unwrap_err();
        assert_eq!(taken(&host, MAP), false);
        assert_eq!(taken(&host, LIGHT), Value::Null);
    }

    #[test]
    fn should_note_the_files_that_a_failed_run_left() {
        const OWN: &str = "mods/own.pw.toml";
        let location =
            |host: &FakeHost, id: &str| host.record()["cachedFiles"][id]["cachedLocation"].clone();

        let mut host = before_options();
        host.record_pack(&files(LIB));
        host.put_content(LIB, false);
        // The user has a file by the name of one of the pack.
        host.put_content("mods/own.jar", false);
        host.publish(&FakePack {
            version: "2",
            files: vec![
                ("mods/lib.pw.toml", required("Lib", "lib-2.jar")),
                (MAP, optional("Map", "map.jar", true)),
                (OWN, optional("Own", "own.jar", false)),
            ],
            ..FakePack::default()
        });
        host.installer = Box::new(|host, _| {
            rename_lib(host);
            host.put_content("mods/map.jar", false);
            Ok(exit(1))
        });

        launch(&host).unwrap_err();

        assert_eq!(location(&host, "mods/lib.pw.toml"), NEW_LIB);
        assert_eq!(location(&host, MAP), "mods/map.jar");
        assert_eq!(location(&host, OWN), Value::Null);
    }

    #[test]
    fn should_put_the_choice_back_when_the_pack_changed_before_the_installer() {
        // Without the new file in the record the installer takes all of them.
        fn take_all(host: &FakeHost) {
            let entry = json!({"isOptional": true, "optionValue": true, "cachedLocation": "a"});
            let all = json!({ MAP: entry, LIGHT: entry });
            host.record_pack(&all.to_string());
        }

        let only_map = || FakePack {
            files: vec![(MAP, optional("Map", "map.jar", true))],
            ..FakePack::default()
        };
        let declined = |host: &FakeHost| {
            host.publish(&only_map());
            host.record_pack(&json!({MAP: {"isOptional": true, "optionValue": false}}).to_string());
        };

        let mut host = FakeHost::with_instance();
        declined(&host);
        host.installer = Box::new(|host, _| {
            if host.commands.borrow().is_empty() {
                host.publish(&with_options("2"));
                take_all(host);
            } else {
                assert_eq!(host.record()["packFileHash"], Value::Null);
                host.finish(PACK_URL);
            }
            Ok(exit(0))
        });
        let report = launch(&host).unwrap().unwrap();
        assert_eq!(host.commands.borrow().len(), 2);
        assert_eq!(report.version_id.as_deref(), Some("2"));
        assert_eq!(report.optional_to_choose, 1);
        assert_eq!(taken(&host, MAP), false);
        assert_eq!(taken(&host, LIGHT), false);

        // When that fails, the choice is not lost, and what nobody chose does not become one.
        let unreachable: fn(&FakeHost) = |host| {
            host.web.borrow_mut().remove(PACK_URL);
        };
        for (then, changes_twice) in [(unreachable, false), (|_| {}, false), (|_| {}, true)] {
            let mut host = FakeHost::with_instance();
            declined(&host);
            host.installer = Box::new(move |host, _| {
                if host.commands.borrow().is_empty() {
                    host.publish(&with_options("2"));
                    take_all(host);
                    then(host);
                    Ok(exit(0))
                } else if changes_twice {
                    host.publish(&with_options("3"));
                    take_all(host);
                    Ok(exit(0))
                } else {
                    Err(host_error(HostError::CommandNotApproved {
                        reason: CommandRefusalDto::Denied,
                        message: "denied".to_owned(),
                    }))
                }
            });
            assert!(files_changed(launch(&host)));
            assert_eq!(taken(&host, MAP), false);
            assert_eq!(taken(&host, LIGHT), Value::Null);

            host.publish(&with_options("2"));
            host.installer = FakeHost::default().installer;
            assert_eq!(launch(&host).unwrap().unwrap().optional_to_choose, 1);
            assert_eq!(taken(&host, LIGHT), false);
        }
    }

    #[test]
    fn should_name_the_files_only_the_user_can_download() {
        let curseforge = |metafile: String, id: u32| {
            format!("{metafile}[update.curseforge]\nfile-id = {id}\nproject-id = 1\n")
        };
        let lib = required("Lib", "lib.jar");
        let lib_hash = FileHash::sha256(lib.as_bytes()).value;

        let mut host = before_options();
        host.publish(&FakePack {
            version: "2",
            files: vec![
                ("mods/lib.pw.toml", lib),
                (MAP, curseforge(optional("Map", "map.jar", true), 42)),
                (
                    "shaderpacks/light.pw.toml",
                    curseforge(required("Light", "light.zip"), 43),
                ),
                (
                    "mods/other.pw.toml",
                    curseforge(required("Other", "o.jar"), 44),
                ),
            ],
            ..FakePack::default()
        });
        host.record_pack(&format!(
            r#"{{"mods/lib.pw.toml": {{"hash": {{"type": "sha256", "value": "{lib_hash}"}}}}}}"#
        ));
        let needs_the_user = || OutputDto {
            stderr: MANUAL_STDERR.as_bytes().to_vec(),
            ..exit(1)
        };
        host.installer = Box::new(move |_, _| Ok(needs_the_user()));
        let file = |name: &str, page: &str, path: &str| ManualDownloadDto {
            name: name.to_owned(),
            url: format!("https://www.curseforge.com/minecraft/{page}"),
            path: path.to_owned(),
        };

        let Error(failure) = run(&host).unwrap_err();

        assert_eq!(
            failure.manual_downloads,
            [
                file("Map", "mc-mods/map/files/42", "mods/map.jar"),
                file("Light", "shaders/light/files/43", "shaderpacks/light.zip"),
            ]
        );
        assert!(!failure.files_changed);

        // Without the pack there is no telling where they go, but the pages are in the message.
        host.cache.take();
        host.installer = Box::new(move |host, _| {
            host.web.take();
            Ok(needs_the_user())
        });
        let Error(failure) = run(&host).unwrap_err();
        assert!(failure.manual_downloads.is_empty());
        assert!(failure.message.contains("/map/files/42"), "{failure:?}");
    }
}
