//! Brings an instance up to date with its pack.

use crate::{
    Result,
    host::Host,
    installer::{self, DisabledContents},
    settings::PackwizSettings,
};

pub fn update(host: &dyn Host, instance_id: &str) -> Result<()> {
    update_with(
        host,
        instance_id,
        &PackwizSettings::load(host, instance_id)?,
    )
}

pub fn update_before_launch(host: &dyn Host, instance_id: &str) -> Result<()> {
    let settings = PackwizSettings::load(host, instance_id)?;

    if settings.update_on_launch {
        update_with(host, instance_id, &settings)?;
    }

    Ok(())
}

pub fn update_with(host: &dyn Host, instance_id: &str, settings: &PackwizSettings) -> Result<()> {
    host.info(&format!("Updating pack in instance {instance_id}"));

    let command = installer::command(host, instance_id, &settings.pack_path)?;

    let disabled = DisabledContents::enable(host, instance_id)?;
    let updated = host
        .run_command(command)
        .and_then(|output| installer::succeeded(&output));
    // Also after a failed update: what the user disabled must not come back on because of it.
    let restored = disabled.map_or(Ok(()), |contents| contents.disable(&settings.pack_path));

    // The installer's failure is the one to report: the other one may only follow from it.
    if let (Err(_), Err(e)) = (&updated, &restored) {
        host.error(&e.to_string());
    }
    updated.and(restored)?;

    host.info(&format!(
        "Pack in instance {instance_id} updated successfully!"
    ));

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::{FakeHost, INSTANCE, SETTINGS, exit};

    const LIB: &str = "mods/lib-1.jar";
    const NEW_LIB: &str = "mods/lib-2.jar";
    const OTHER: &str = "mods/other.jar";
    const RECORD: &str = "packwiz.json";

    fn record(lib: &str) -> String {
        format!(r#"{{"cachedFiles": {{"mods/lib.pw.toml": {{"cachedLocation": "{lib}"}}}}}}"#)
    }

    /// An instance with the pack installed, `lib` disabled and `other` not.
    fn installed() -> FakeHost {
        let host = FakeHost::default();
        host.put_in_instance(
            SETTINGS,
            "pack_path = \"https://a.b/pack.toml\"\nupdate_on_launch = true",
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

    fn error(result: Result<()>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn should_enable_the_disabled_contents_only_for_the_installer() {
        let mut host = installed();
        host.installer = Box::new(|host, _| {
            assert_eq!(host.disabled(), [""; 0]);
            Ok(exit(0))
        });

        update(&host, INSTANCE).unwrap();

        assert_eq!(host.disabled(), [LIB]);
        assert_eq!(host.commands.borrow().len(), 1);
    }

    #[test]
    fn should_touch_no_content_when_nothing_is_disabled() {
        let host = installed();
        host.put_content(LIB, false);

        update(&host, INSTANCE).unwrap();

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

        update(&host, INSTANCE).unwrap();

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

        assert!(error(update(&host, INSTANCE)).contains("exited with code 1"));
        assert_eq!(host.disabled(), [NEW_LIB]);
    }

    #[test]
    fn should_disable_again_when_the_installer_was_not_allowed_to_run() {
        let mut host = installed();
        host.installer = Box::new(|_, _| Err("refused".into()));

        assert_eq!(error(update(&host, INSTANCE)), "refused");
        assert_eq!(host.disabled(), [LIB]);
    }

    #[test]
    fn should_disable_again_when_enabling_failed_halfway() {
        let mut host = installed();
        host.put_content(OTHER, true);
        host.enable_at_most = Some(1);

        let error = error(update(&host, INSTANCE));

        assert!(error.starts_with("Failed to enable contents: "), "{error}");
        assert_eq!(host.disabled(), [LIB, OTHER]);
        assert!(host.commands.borrow().is_empty());
    }

    #[test]
    fn should_report_the_installer_before_the_contents() {
        let mut host = installed();
        host.disable_fails = true;
        let disable = error(update(&host, INSTANCE));
        assert!(
            disable.starts_with("Failed to disable contents: "),
            "{disable}"
        );
        // The launcher logs what is returned.
        assert!(host.errors.borrow().is_empty());

        host.put_content(LIB, true);
        host.installer = Box::new(|_, _| Ok(exit(1)));
        let installer = error(update(&host, INSTANCE));
        assert!(installer.contains("exited with code 1"), "{installer}");
        assert_eq!(host.errors.take(), [disable]);
    }

    #[test]
    fn should_log_what_stayed_enabled_after_a_failed_enabling() {
        let mut host = installed();
        host.enable_at_most = Some(0);
        host.disable_fails = true;

        let error = error(update(&host, INSTANCE));

        assert!(error.starts_with("Failed to enable contents: "), "{error}");
        assert_eq!(
            host.errors.take(),
            ["Failed to disable contents: a file is in use"]
        );
    }

    #[test]
    fn should_update_before_a_launch_only_when_asked_to() {
        let host = installed();
        update_before_launch(&host, INSTANCE).unwrap();
        assert_eq!(host.commands.borrow().len(), 1);

        host.put_in_instance(
            SETTINGS,
            "pack_path = \"https://a.b/pack.toml\"\nupdate_on_launch = false",
        );
        update_before_launch(&host, INSTANCE).unwrap();
        assert_eq!(host.commands.borrow().len(), 1);
    }

    #[test]
    fn should_not_run_the_installer_without_settings() {
        let host = FakeHost::default();

        assert!(update(&host, INSTANCE).is_err());
        assert!(update_before_launch(&host, INSTANCE).is_err());
        assert!(host.commands.borrow().is_empty());
    }
}
