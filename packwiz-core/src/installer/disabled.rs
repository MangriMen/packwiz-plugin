//! The contents the user disabled, across an update.
//!
//! The installer knows a file only by its enabled name: it takes a disabled one for a missing
//! one and downloads it anew. So the disabled contents are enabled for the time of the update
//! and disabled again after it, also under the new name a file may have got.

use std::collections::HashSet;

use crate::{
    Result, ResultExt,
    host::{Content, Host},
    pack::PackLocation,
};

use super::record::{InstalledFiles, download_location};

pub struct DisabledContents<'a> {
    host: &'a dyn Host,
    instance_id: &'a str,
    paths: Vec<String>,
    /// From before the update: the installer overwrites its record, and with it the old names.
    installed: InstalledFiles,
}

impl<'a> DisabledContents<'a> {
    /// `None` when nothing is disabled.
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
            // Some of them may be enabled by now.
            if let Err(e) = disable_contents(host, instance_id, paths) {
                host.error(&e.to_string());
            }
            return Err(e).context("Failed to enable contents");
        }

        Ok(Some(Self {
            host,
            instance_id,
            paths,
            installed,
        }))
    }

    pub fn disable(self, pack_path: &str) -> Result<()> {
        let pack = PackLocation::from_pack_path(pack_path);
        let installed = InstalledFiles::load(self.host, self.instance_id);
        // Without the list the contents are disabled under the names that are known.
        let present: HashSet<String> = list_contents(self.host, self.instance_id)
            .inspect_err(|e| self.host.warn(&e.to_string()))
            .unwrap_or_default()
            .into_iter()
            .map(|content| content.path)
            .collect();

        let paths = self
            .paths
            .iter()
            .flat_map(|path| {
                self.installed
                    .paths_after_update(path, &installed, &present, |entry| {
                        location_in_pack(self.host, &pack, entry)
                    })
            })
            .collect();

        disable_contents(self.host, self.instance_id, paths)
    }
}

fn disable_contents(host: &dyn Host, instance_id: &str, paths: Vec<String>) -> Result<()> {
    host.disable_contents(instance_id, paths)
        .context("Failed to disable contents")
}

fn list_contents(host: &dyn Host, instance_id: &str) -> Result<Vec<Content>> {
    host.list_contents(instance_id)
        .context("Failed to list contents")
}

fn location_in_pack(host: &dyn Host, pack: &PackLocation, entry: &str) -> Option<String> {
    pack.beside(entry)
        .read(host)
        .and_then(|bytes| download_location(entry, &bytes))
        .inspect_err(|e| host.warn(&format!("Can't tell the new name of {entry}: {e}")))
        .ok()
}
