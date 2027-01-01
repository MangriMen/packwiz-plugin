use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{
    Result,
    host::{Host, LogLevel},
    parse,
};

const FILE_NAME: &str = "packwiz.json";

/// What `packwiz-installer` installed, from the `packwiz.json` it keeps in the instance: the
/// entries of the pack's index and where the file of each one went.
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
            .inspect_err(|e| {
                host.log(
                    LogLevel::Warn,
                    &format!("Can't tell what the pack installed: {e}"),
                );
            })
            .unwrap_or_default()
    }

    /// The entry whose file is at `path`.
    fn entry_at(&self, path: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|(_, file)| file.location.as_deref() == Some(path))
            .map(|(entry, _)| entry.as_str())
    }

    /// Where the file of `entry` is.
    fn location_of(&self, entry: &str) -> Option<&str> {
        self.files.get(entry)?.location.as_deref()
    }

    /// Where the file that was at `path` before an update may be after it. `self` is the record
    /// from before the update and `now` the one from after it.
    ///
    /// The old path is among them even when the file got a new one, in case the installer left
    /// the old file where it was. So some of the paths may have no file.
    ///
    /// `is_present` tells whether the instance has a file, `None` when that is not known.
    /// `location_in_pack` tells where the pack, as it is now, puts the file of an entry.
    pub fn paths_after_update(
        &self,
        path: &str,
        now: &Self,
        is_present: impl Fn(&str) -> Option<bool>,
        location_in_pack: impl FnOnce(&str) -> Option<String>,
    ) -> Vec<String> {
        let old = || path.to_owned();

        // Not a file of the pack.
        let Some(entry) = self.entry_at(path) else {
            return vec![old()];
        };
        // No longer in the pack under this entry, but maybe under another one.
        let Some(location) = now.location_of(entry) else {
            return vec![old()];
        };

        if location != path {
            // Another file may have got the old name.
            return if now.entry_at(path).is_some() {
                vec![location.to_owned()]
            } else {
                vec![location.to_owned(), old()]
            };
        }

        // The installer writes its record at the very end. When it did not get there, the record
        // has the old name and the file may have the new one.
        if entry != path
            && is_present(path) == Some(false)
            && let Some(location) =
                location_in_pack(entry).filter(|location| is_present(location) == Some(true))
        {
            return vec![location];
        }

        vec![old()]
    }
}

/// Where the file that the `.pw.toml` at `entry` describes goes: next to it.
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
            before.paths_after_update(OLD, &record(&[(LIB, NEW)]), |_| None, never),
            [NEW, OLD]
        );
        // Unless it belongs to another file now.
        let taken = record(&[(LIB, NEW), ("mods/other.pw.toml", OLD)]);
        assert_eq!(
            before.paths_after_update(OLD, &taken, |_| Some(true), never),
            [NEW]
        );
    }

    #[test]
    fn should_keep_the_path_of_a_file_that_was_not_renamed() {
        let before = record(&[(LIB, OLD)]);
        let same = |now: InstalledFiles, present| {
            before.paths_after_update(OLD, &now, |_| present, never) == [OLD]
        };

        assert!(same(record(&[(LIB, OLD)]), Some(true)));
        assert!(same(record(&[(LIB, OLD)]), None));
        // Dropped from the pack, or the record could not be read.
        assert!(same(record(&[]), Some(false)));
        // The same file under another entry.
        assert!(same(record(&[("mods/lib-new.pw.toml", OLD)]), Some(true)));
        assert!(same(record(&[(OLD, OLD)]), Some(true)));

        let users = record(&[]).paths_after_update(OLD, &before, |_| Some(true), never);
        assert_eq!(users, [OLD]);
        let shipped = record(&[(OLD, OLD)]);
        assert_eq!(
            shipped.paths_after_update(OLD, &shipped, |_| Some(false), never),
            [OLD]
        );
    }

    #[test]
    fn should_ask_the_pack_when_the_installer_did_not_finish() {
        let record = record(&[(LIB, OLD)]);
        let after = |present: &[&str], in_pack: Option<&str>| {
            record.paths_after_update(
                OLD,
                &record,
                |path| Some(present.contains(&path)),
                |entry| {
                    assert_eq!(entry, LIB);
                    in_pack.map(str::to_owned)
                },
            )
        };

        assert_eq!(after(&[NEW], Some(NEW)), [NEW]);
        // Not downloaded yet, or the pack could not be read.
        assert_eq!(after(&[], Some(NEW)), [OLD]);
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
