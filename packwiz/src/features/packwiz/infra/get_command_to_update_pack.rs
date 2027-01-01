use std::{path::Path, process::Command};

use packwiz_format::PackwizSettings;

use crate::features::{
    host::{LogLevel, log},
    instance, java,
};

use super::Redistributables;

/// The installer's jar is named with `--bootstrap-main-jar`, or the bootstrap would look for it
/// in the working directory, which is the instance.
pub fn get_command_to_update_pack(
    instance_id: &str,
    settings: &PackwizSettings,
    redistributables: &Redistributables,
) -> crate::Result<Command> {
    const JAVA_VERSION: u32 = 8;
    log(LogLevel::Debug, "Try to get java path".to_string());

    let java = match java::get_java(JAVA_VERSION) {
        Ok(java) => java,
        Err(_) => java::install_java(JAVA_VERSION)?,
    };

    log(LogLevel::Debug, format!("Java path: {}", java.path));

    let instance_folder = instance::instance_get_dir(instance_id)?;
    let instance_folder = Path::new(&instance_folder);

    let mut cmd = Command::new(&java.path);
    cmd.current_dir(format!("#{}", instance_folder.to_string_lossy()))
        .arg("-jar")
        .arg(format!("#{}", redistributables.bootstrap.to_string_lossy()))
        .arg("--bootstrap-no-update")
        .arg("--bootstrap-main-jar")
        .arg(format!("#{}", redistributables.installer.to_string_lossy()))
        .arg(settings.pack_path.clone());
    Ok(cmd)
}
