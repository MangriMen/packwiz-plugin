//! `packwiz.json`, where `packwiz-installer` records what it installed in an instance. It is how
//! a file is followed through an update that renames it.

use std::collections::{BTreeMap, HashSet};

use serde::Deserialize;

use crate::{Result, host::Host, parse};

const FILE_NAME: &str = "packwiz.json";

/// The entries of the pack's index and where the file of each one went.
///
/// An entry is the file itself, or the `.pw.toml` that says what to download. The name of a
/// downloaded file changes from version to version, its entry does not.
#[derive(Debug, Default, Deserialize)]
pub struct InstalledFiles {
    #[serde(rename = "cachedFiles", default)]
    files: BTreeMap<String, InstalledFile>,
}

#[derive(Debug, Deserialize)]
struct InstalledFile {
    /// Absent for a file that is not installed: of the other side, or optional and not chosen.
    #[serde(rename = "cachedLocation")]
    location: Option<String>,
}

impl InstalledFiles {
    /// Empty when there is no record or it cannot be read: a file that changed its name cannot be
    /// followed then, which is no reason to refuse the update.
    pub fn load(host: &dyn Host, instance_id: &str) -> Self {
        host.read_instance_file(instance_id, FILE_NAME)
            .and_then(|bytes| parse::json(FILE_NAME, &bytes))
            .inspect_err(|e| host.warn(&format!("Can't tell what the pack installed: {e}")))
            .unwrap_or_default()
    }

    fn entry_at(&self, path: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|(_, file)| file.location.as_deref() == Some(path))
            .map(|(entry, _)| entry.as_str())
    }

    fn location_of(&self, entry: &str) -> Option<&str> {
        self.files.get(entry)?.location.as_deref()
    }

    /// Where the file that was at `path` before an update may be after it. `self` is the record
    /// from before the update and `now` the one from after it, `present` are the contents the
    /// instance has now, and `location_in_pack` tells where the pack puts the file of an entry.
    ///
    /// The old path is among them even when the file got a new one, in case the installer left
    /// the old file where it was. So some of the paths may have no file.
    pub fn paths_after_update(
        &self,
        path: &str,
        now: &Self,
        present: &HashSet<String>,
        location_in_pack: impl FnOnce(&str) -> Option<String>,
    ) -> Vec<String> {
        let old = path.to_owned();

        let Some(entry) = self.entry_at(path) else {
            return vec![old];
        };
        // An entry that is gone may have left its file to another one.
        let Some(location) = now.location_of(entry) else {
            return vec![old];
        };

        if location != path {
            let new = location.to_owned();
            let old_name_is_taken = now.entry_at(path).is_some();
            return if old_name_is_taken {
                vec![new]
            } else {
                vec![new, old]
            };
        }

        // The installer writes its record at the very end. When it did not get there, the record
        // has the old name and the file may have the new one. With nothing in `present` no name
        // can be confirmed, so the pack is not asked in vain.
        let is_download = entry != path;
        if is_download
            && !present.is_empty()
            && !present.contains(path)
            && let Some(new) = location_in_pack(entry).filter(|new| present.contains(new))
        {
            return vec![new];
        }

        vec![old]
    }
}

/// packwiz puts a download next to the `.pw.toml` that describes it, here the one at `entry`.
pub fn download_location(entry: &str, metafile: &[u8]) -> Result<String> {
    #[derive(Deserialize)]
    struct Metafile {
        filename: String,
    }

    let Metafile { filename } = parse::toml(entry, metafile)?;

    Ok(match entry.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{filename}"),
        None => filename,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::{FakeHost, INSTANCE};

    // As packwiz-installer v0.5.14 writes it.
    const INSTALLED: &str = r#"{
        "packFileHash": {"type": "sha256", "value": "00"},
        "cachedFiles": {
            "mods/lib.pw.toml": {
                "hash": {"type": "sha256", "value": "00"},
                "linkedFileHash": {"type": "sha256", "value": "00"},
                "cachedLocation": "mods/lib-1.jar",
                "optionValue": true
            },
            "mods/server.pw.toml": {"optionValue": true, "onlyOtherSide": true},
            "config/a.txt": {"cachedLocation": "config/a.txt", "optionValue": true}
        },
        "cachedSide": "client"
    }"#;

    fn record(files: &[(&str, &str)]) -> InstalledFiles {
        InstalledFiles {
            files: files
                .iter()
                .map(|&(entry, location)| {
                    let location = Some(location.to_owned());
                    (entry.to_owned(), InstalledFile { location })
                })
                .collect(),
        }
    }

    fn present(paths: &[&str]) -> HashSet<String> {
        paths.iter().map(|&path| path.to_owned()).collect()
    }

    /// For the cases that have no business with the pack.
    fn never(entry: &str) -> Option<String> {
        panic!("{entry} is looked up in the pack")
    }

    const LIB: &str = "mods/lib.pw.toml";
    const OLD: &str = "mods/lib-1.jar";
    const NEW: &str = "mods/lib-2.jar";

    #[test]
    fn should_read_the_record_of_the_installer() {
        let host = FakeHost::default();
        host.put_in_instance(FILE_NAME, INSTALLED);

        let installed = InstalledFiles::load(&host, INSTANCE);

        assert_eq!(installed.entry_at(OLD), Some(LIB));
        assert_eq!(installed.location_of(LIB), Some(OLD));
        assert_eq!(installed.entry_at("config/a.txt"), Some("config/a.txt"));
        assert_eq!(installed.location_of("mods/server.pw.toml"), None);
    }

    #[test]
    fn should_know_of_no_files_without_a_record() {
        let host = FakeHost::default();
        assert!(InstalledFiles::load(&host, INSTANCE).files.is_empty());

        for record in ["{}", "", "{\"cachedFiles\": 1}"] {
            host.put_in_instance(FILE_NAME, record);
            assert!(InstalledFiles::load(&host, INSTANCE).files.is_empty());
        }
    }

    #[test]
    fn should_follow_a_file_to_its_new_name() {
        let before = record(&[(LIB, OLD)]);

        // The old name stays on the list: the installer may have left the file there.
        assert_eq!(
            before.paths_after_update(OLD, &record(&[(LIB, NEW)]), &present(&[]), never),
            [NEW, OLD]
        );
        // Unless it belongs to another file now.
        let taken = record(&[(LIB, NEW), ("mods/other.pw.toml", OLD)]);
        assert_eq!(
            before.paths_after_update(OLD, &taken, &present(&[OLD, NEW]), never),
            [NEW]
        );
    }

    #[test]
    fn should_keep_the_path_of_a_file_that_was_not_renamed() {
        let before = record(&[(LIB, OLD)]);
        let same = |now: InstalledFiles, in_instance: &[&str]| {
            before.paths_after_update(OLD, &now, &present(in_instance), never) == [OLD]
        };

        assert!(same(record(&[(LIB, OLD)]), &[OLD]));
        // The contents could not be listed.
        assert!(same(record(&[(LIB, OLD)]), &[]));
        // Dropped from the pack, or the record could not be read.
        assert!(same(record(&[]), &[]));
        // The same file under another entry.
        assert!(same(record(&[("mods/lib-new.pw.toml", OLD)]), &[OLD]));
        assert!(same(record(&[(OLD, OLD)]), &[OLD]));

        let users = record(&[]).paths_after_update(OLD, &before, &present(&[OLD]), never);
        assert_eq!(users, [OLD]);
        let shipped = record(&[(OLD, OLD)]);
        assert_eq!(
            shipped.paths_after_update(OLD, &shipped, &present(&[]), never),
            [OLD]
        );
    }

    #[test]
    fn should_ask_the_pack_when_the_installer_did_not_finish() {
        let record = record(&[(LIB, OLD)]);
        let after = |in_instance: &[&str], in_pack: Option<&str>| {
            record.paths_after_update(OLD, &record, &present(in_instance), |entry| {
                assert_eq!(entry, LIB);
                in_pack.map(str::to_owned)
            })
        };

        assert_eq!(after(&[NEW], Some(NEW)), [NEW]);
        // Not downloaded yet.
        assert_eq!(after(&["mods/other.jar"], Some(NEW)), [OLD]);
        // The pack could not be read.
        assert_eq!(after(&[NEW], None), [OLD]);
    }

    #[test]
    fn should_place_the_download_next_to_its_metafile() {
        let metafile = b"name = \"Lib\"\nfilename = \"lib-2.jar\"\nside = \"both\"\n";

        assert_eq!(
            download_location("mods/lib.pw.toml", metafile).unwrap(),
            "mods/lib-2.jar"
        );
        assert_eq!(
            download_location("lib.pw.toml", metafile).unwrap(),
            "lib-2.jar"
        );
        assert!(download_location("mods/lib.pw.toml", b"name = \"Lib\"").is_err());
    }
}
