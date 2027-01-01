//! The contents the user disabled, across an update.
//!
//! The installer knows a file only by its enabled name: it takes a disabled one for a missing
//! one and downloads it anew. So the disabled contents are enabled for the time of the update
//! and disabled again after it, also under the new name a file may have got.

use std::collections::HashSet;

use crate::{
    Result, ResultExt,
    host::{Content, Host, LogLevel},
    pack::PackLocation,
};

use super::record::{InstalledFiles, download_location};

pub struct DisabledContents<'a> {
    host: &'a dyn Host,
    instance_id: &'a str,
    paths: Vec<String>,
    /// What was installed before the update: which entry of the pack each path belongs to.
    installed: InstalledFiles,
}

impl<'a> DisabledContents<'a> {
    /// Enable what is disabled in the instance. `None` when nothing is.
    pub fn enable(host: &'a dyn Host, instance_id: &'a str) -> Result<Option<Self>> {
        let paths: Vec<String> = list_contents(host, instance_id)?
            .into_iter()
            .filter(|content| content.disabled)
            .map(|content| content.path)
            .collect();

        if paths.is_empty() {
            return Ok(None);
        }

        let installed = InstalledFiles::load(host, instance_id);

        if let Err(e) = host.enable_contents(instance_id, paths.clone()) {
            host.log(LogLevel::Error, &e.to_string());
            // Some of them may be enabled by now.
            let _ = disable_contents(host, instance_id, paths);
            return Err(e).context("Failed to enable contents");
        }

        Ok(Some(Self {
            host,
            instance_id,
            paths,
            installed,
        }))
    }

    /// Disable them again, whatever the installer did.
    pub fn disable(self, pack_path: &str) -> Result<()> {
        let pack = PackLocation::from_pack_path(pack_path);
        let installed = InstalledFiles::load(self.host, self.instance_id);
        let present: Option<HashSet<String>> = list_contents(self.host, self.instance_id)
            .ok()
            .map(|contents| contents.into_iter().map(|c| c.path).collect());
        let is_present = |path: &str| present.as_ref().map(|present| present.contains(path));

        let paths = self
            .paths
            .iter()
            .flat_map(|path| {
                self.installed
                    .paths_after_update(path, &installed, is_present, |entry| {
                        location_in_pack(self.host, &pack, entry)
                    })
            })
            .collect();

        disable_contents(self.host, self.instance_id, paths)
    }
}

fn disable_contents(host: &dyn Host, instance_id: &str, paths: Vec<String>) -> Result<()> {
    host.disable_contents(instance_id, paths)
        .inspect_err(|e| host.log(LogLevel::Error, &e.to_string()))
        .context("Failed to disable contents")
}

fn list_contents(host: &dyn Host, instance_id: &str) -> Result<Vec<Content>> {
    host.list_contents(instance_id)
        .inspect_err(|e| host.log(LogLevel::Error, &e.to_string()))
        .context("Failed to list contents")
}

/// Where the pack, as it is now, puts the file of `entry`.
fn location_in_pack(host: &dyn Host, pack: &PackLocation, entry: &str) -> Option<String> {
    pack.beside(entry)
        .read(host)
        .and_then(|bytes| download_location(entry, &bytes))
        .inspect_err(|e| {
            host.log(
                LogLevel::Warn,
                &format!("Can't tell the new name of {entry}: {e}"),
            );
        })
        .ok()
}
