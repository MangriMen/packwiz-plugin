use std::path::PathBuf;

use crate::{
    ResultExt,
    features::host::{LogLevel, download_to_cache_sha256, log},
};

use super::constants::*;

/// Where the jars the plugin runs are, in the plugin's `/cache`.
pub struct Redistributables {
    pub installer: PathBuf,
    pub bootstrap: PathBuf,
}

/// Have the host fetch the pinned jar into the cache (a no-op when it is already there) and
/// return its path.
fn ensure_redistributable(redistributable: &Redistributable) -> crate::Result<PathBuf> {
    log(
        LogLevel::Debug,
        format!(
            "Ensure redistributable {} ({})",
            redistributable.name, redistributable.url
        ),
    );

    download_to_cache_sha256(redistributable.url, redistributable.sha256).context(format!(
        "Failed to download redistributable {}",
        redistributable.name
    ))
}

pub fn ensure_download_all_redistributable() -> crate::Result<Redistributables> {
    Ok(Redistributables {
        installer: ensure_redistributable(&PACKWIZ_INSTALLER)?,
        bootstrap: ensure_redistributable(&PACKWIZ_INSTALLER_BOOTSTRAP)?,
    })
}
