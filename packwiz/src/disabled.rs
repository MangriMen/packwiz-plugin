//! The contents the user disabled, across an update.
//!
//! The installer knows a file only by its enabled name: it takes a disabled one for a missing
//! one and downloads it anew. So the disabled contents are enabled for the time of the update
//! and disabled again after it, also under the new name a file may have got.

use std::collections::HashSet;

use aether_core_plugin_pdk::{
    self as pdk,
    api::v0::{ChangeContentsParamsDto, ContentFileDto, ReadInstanceFileParamsDto},
};
use packwiz_format::{InstalledFiles, download_location};

use crate::{
    ResultExt,
    host::{LogLevel, http_get_bytes, log},
};

pub struct DisabledContents<'a> {
    instance_id: &'a str,
    paths: Vec<String>,
    /// What was installed before the update: which entry of the pack each path belongs to.
    installed: InstalledFiles,
}

impl<'a> DisabledContents<'a> {
    /// Enable what is disabled in the instance. `None` when nothing is.
    pub fn enable(instance_id: &'a str) -> crate::Result<Option<Self>> {
        let paths: Vec<String> = list_contents(instance_id)?
            .into_iter()
            .filter(|content| content.disabled)
            .map(|content| content.content_path)
            .collect();

        if paths.is_empty() {
            return Ok(None);
        }

        let installed = installed_files(instance_id);

        if let Err(e) = pdk::host::enable_contents(params(instance_id, paths.clone())) {
            log(LogLevel::Error, e.to_string());
            // Some of them may be enabled by now.
            let _ = disable_contents(instance_id, paths);
            return Err(e).context("Failed to enable contents");
        }

        Ok(Some(Self {
            instance_id,
            paths,
            installed,
        }))
    }

    /// Disable them again, whatever the installer did.
    pub fn disable(self, pack_path: &str) -> crate::Result<()> {
        let installed = installed_files(self.instance_id);
        let present: Option<HashSet<String>> = list_contents(self.instance_id)
            .ok()
            .map(|contents| contents.into_iter().map(|c| c.content_path).collect());

        let mut paths = Vec::new();
        for path in self.paths {
            if let Some(entry) = self.installed.entry_at(&path) {
                let location = match (installed.location_of(entry), &present) {
                    (Some(location), _) if location != path => Some(location.to_owned()),
                    // The installer writes its record at the very end. When it did not get there,
                    // the record has the old name and the file may have the new one.
                    (Some(_), Some(present)) if entry != path && !present.contains(&path) => {
                        location_in_pack(pack_path, entry)
                            .filter(|location| present.contains(location))
                    }
                    _ => None,
                };
                paths.extend(location);

                // The pack gave the old name to another file, which was not disabled.
                if installed.entry_at(&path).is_some_and(|now| now != entry) {
                    continue;
                }
            }

            // The old name too, in case its file is still there: the host passes over a path
            // without one.
            paths.push(path);
        }

        disable_contents(self.instance_id, paths)
    }
}

fn params(instance_id: &str, paths: Vec<String>) -> ChangeContentsParamsDto {
    ChangeContentsParamsDto {
        instance_id: instance_id.to_owned(),
        paths,
    }
}

fn disable_contents(instance_id: &str, paths: Vec<String>) -> crate::Result<()> {
    pdk::host::disable_contents(params(instance_id, paths))
        .inspect_err(|e| log(LogLevel::Error, e.to_string()))
        .context("Failed to disable contents")
}

fn list_contents(instance_id: &str) -> crate::Result<Vec<ContentFileDto>> {
    let contents = pdk::host::list_content(instance_id)
        .inspect_err(|e| log(LogLevel::Error, e.to_string()))
        .context("Failed to list contents")?;

    Ok(contents.files.into_values().collect())
}

/// The installer's record. Without it a file that changed its name cannot be followed, which is
/// no reason to refuse the update.
fn installed_files(instance_id: &str) -> InstalledFiles {
    pdk::host::read_instance_file(ReadInstanceFileParamsDto {
        instance_id: instance_id.to_owned(),
        relative_path: "packwiz.json".to_owned(),
    })
    .and_then(|bytes| Ok(InstalledFiles::from_json(&bytes)?))
    .inspect_err(|e| {
        log(
            LogLevel::Warn,
            format!("Can't tell what the pack installed: {e}"),
        );
    })
    .unwrap_or_default()
}

/// Where the pack, as it is now, puts the file of `entry`.
fn location_in_pack(pack_path: &str, entry: &str) -> Option<String> {
    read_beside_pack(pack_path, entry)
        .and_then(|bytes| Ok(download_location(entry, &bytes)?))
        .inspect_err(|e| {
            log(
                LogLevel::Warn,
                format!("Can't tell the new name of {entry}: {e}"),
            );
        })
        .ok()
}

/// Read a file of the pack by its path from the folder of `pack.toml`.
fn read_beside_pack(pack_path: &str, relative_path: &str) -> crate::Result<Vec<u8>> {
    let is_url = pack_path.starts_with("http://") || pack_path.starts_with("https://");
    let pack_path = match pack_path.split_once('?') {
        Some((url, _)) if is_url => url,
        _ => pack_path,
    };
    let folder = pack_path.rsplit_once('/').map_or(".", |(folder, _)| folder);
    let path = format!("{folder}/{relative_path}");

    if is_url {
        http_get_bytes(&path)
    } else {
        Ok(std::fs::read(&path).map_err(|e| format!("Failed to read {path}: {e}"))?)
    }
}
