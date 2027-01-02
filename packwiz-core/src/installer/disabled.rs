//! The contents the user disabled, across an update.
//!
//! The installer knows a file only by its enabled name: it takes a disabled one for a missing
//! one and downloads it anew. So the disabled contents are enabled for the time of the update
//! and disabled again after it, also under the new name a file may have got.

use std::collections::HashSet;

use crate::{
    Result, ResultExt,
    host::{Content, Host},
    pack::{Metafile, PackLocation},
};

use super::record::InstalledFiles;

pub struct DisabledContents<'a> {
    host: &'a dyn Host,
    instance_id: &'a str,
    paths: Vec<String>,
}

impl<'a> DisabledContents<'a> {
    /// `contents` are those of the instance. `None` when nothing is disabled.
    pub fn enable(
        host: &'a dyn Host,
        instance_id: &'a str,
        contents: &[Content],
    ) -> Result<Option<Self>> {
        let paths: Vec<String> = contents
            .iter()
            .filter(|content| content.disabled)
            .map(|content| content.path.clone())
            .collect();

        if paths.is_empty() {
            return Ok(None);
        }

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
        }))
    }

    /// `before` and `after` are the installer's records from the two sides of the update, which
    /// give a file's old name and its new one.
    pub fn disable(
        self,
        pack: &PackLocation,
        before: &InstalledFiles,
        after: &InstalledFiles,
    ) -> Result<()> {
        // Without the list the contents are disabled under the names that are known.
        let present = present_contents(self.host, self.instance_id);

        let paths = self
            .paths
            .iter()
            .flat_map(|path| {
                before.paths_after_update(path, after, &present, |entry| {
                    location_in_pack(self.host, pack, entry)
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

/// The paths of the contents the instance has. None when they cannot be listed.
pub fn present_contents(host: &dyn Host, instance_id: &str) -> HashSet<String> {
    list_contents(host, instance_id)
        .inspect_err(|e| host.warn(&e.to_string()))
        .unwrap_or_default()
        .into_iter()
        .map(|content| content.path)
        .collect()
}

pub fn list_contents(host: &dyn Host, instance_id: &str) -> Result<Vec<Content>> {
    host.list_contents(instance_id)
        .context("Failed to list contents")
}

fn location_in_pack(host: &dyn Host, pack: &PackLocation, entry: &str) -> Option<String> {
    pack.beside(entry)
        .read(host)
        .and_then(|bytes| Metafile::from_toml(entry, &bytes))
        .map(|metafile| metafile.target(entry))
        .inspect_err(|e| host.warn(&format!("Can't tell the new name of {entry}: {e}")))
        .ok()
}
