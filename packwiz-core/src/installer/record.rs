//! `packwiz.json`, where `packwiz-installer` records what it installed in an instance. It is how
//! a file is followed through an update that renames it.

use std::collections::{BTreeMap, HashSet};

use aether_core_plugin_api::v0::HostError;
use serde::Deserialize;

use crate::{
    Result, ResultExt, host::Host, pack::PackwizPack, parse, plugin_folder::plugin_folder,
};

const FILE_NAME: &str = "packwiz.json";

/// Where the record is, from the folder of the instance. Left to itself the installer puts it
/// right in that folder, which is closed to the plugin.
pub fn record_path(host: &dyn Host, instance_id: &str) -> Result<String> {
    Ok(format!("{}/{FILE_NAME}", plugin_folder(host, instance_id)?))
}

/// The entries of the pack's index and where the file of each one went.
///
/// An entry is the file itself, or the `.pw.toml` that says what to download. The name of a
/// downloaded file changes from version to version, its entry does not.
#[derive(Debug, Default, Deserialize)]
pub struct InstalledFiles {
    #[serde(rename = "cachedFiles", default)]
    files: BTreeMap<String, InstalledFile>,
    /// Of the `pack.toml` that was installed last. Absent before the first installation finished,
    /// and when the user went on past files that failed to download.
    #[serde(rename = "packFileHash")]
    pack_hash: Option<FileHash>,
    /// The record as it was read.
    #[serde(skip)]
    bytes: Vec<u8>,
}

#[derive(Debug, Deserialize)]
struct FileHash {
    #[serde(rename = "type")]
    algorithm: String,
    value: String,
}

#[derive(Debug, Deserialize)]
struct InstalledFile {
    /// Absent for a file that is not installed: of the other side, or optional and not chosen.
    #[serde(rename = "cachedLocation")]
    location: Option<String>,
}

impl InstalledFiles {
    /// Start the record of a new instance, which the installer fills in.
    ///
    /// An instance of a plugin that kept the record elsewhere is told by having none. This one has
    /// to have it also when its first installation does not finish.
    pub fn start(host: &dyn Host, instance_id: &str) -> Result<Self> {
        let bytes = b"{}".to_vec();
        host.write_instance_file(instance_id, &record_path(host, instance_id)?, bytes.clone())
            .context(format!("Failed to write {FILE_NAME}"))?;

        Self::from_json(bytes)
    }

    fn from_json(bytes: Vec<u8>) -> Result<Self> {
        let record: Self = parse::json(FILE_NAME, &bytes)?;

        Ok(Self { bytes, ..record })
    }

    /// Without the record the installer takes the update for the first installation, and leaves
    /// the old version of every mod beside the new one. So a missing record is an error, and it
    /// says what to do: the user can reach the old place of the record, the plugin cannot.
    pub fn load(host: &dyn Host, instance_id: &str) -> Result<Self> {
        let folder = plugin_folder(host, instance_id)?;

        match host.read_instance_file(instance_id, &format!("{folder}/{FILE_NAME}")) {
            Ok(bytes) => Self::from_json(bytes),
            Err(e) if matches!(e.0.host, Some(HostError::NotFound { .. })) => Err(format!(
                "This instance was installed by an older version of the plugin. Move \
                 `{FILE_NAME}` from the instance folder to `{folder}/` inside it, then update \
                 again. If there is no such file, the pack was never fully installed: import it \
                 again."
            )
            .into()),
            Err(e) => Err(e).context(format!("Failed to read {FILE_NAME}")),
        }
    }

    /// Whether the files are of this very `pack.toml`.
    pub fn is_of(&self, pack: &PackwizPack) -> bool {
        self.pack_hash.as_ref().is_some_and(|hash| {
            hash.algorithm == "sha256" && hash.value.eq_ignore_ascii_case(&pack.sha256)
        })
    }

    pub fn names_no_pack(&self) -> bool {
        self.pack_hash.is_none()
    }

    /// Whether the installer has written nothing between the two.
    pub fn is_unchanged_since(&self, before: &Self) -> bool {
        self.bytes == before.bytes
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
    use crate::host::fake::{FakeHost, INSTANCE, RECORD};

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
            ..InstalledFiles::default()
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
        host.put_in_instance(RECORD, INSTALLED);

        let installed = InstalledFiles::load(&host, INSTANCE).unwrap();

        assert_eq!(installed.entry_at(OLD), Some(LIB));
        assert_eq!(installed.location_of(LIB), Some(OLD));
        assert_eq!(installed.entry_at("config/a.txt"), Some("config/a.txt"));
        assert_eq!(installed.location_of("mods/server.pw.toml"), None);
    }

    #[test]
    fn should_know_of_no_files_in_a_new_instance() {
        let host = FakeHost::default();

        let started = InstalledFiles::start(&host, INSTANCE).unwrap();

        let installed = InstalledFiles::load(&host, INSTANCE).unwrap();
        assert!(installed.files.is_empty());
        assert!(installed.names_no_pack());
        assert!(installed.is_unchanged_since(&started));
    }

    #[test]
    fn should_tell_a_missing_record_from_a_broken_one() {
        let host = FakeHost::default();
        let error = || {
            InstalledFiles::load(&host, INSTANCE)
                .unwrap_err()
                .to_string()
        };

        // In one line: the launcher shows a line break as `\n`.
        let missing = error();
        assert!(missing.starts_with("This instance was installed by an older version"));
        assert!(!missing.contains('\n'), "{missing}");

        for broken in ["", "{\"cachedFiles\": 1}"] {
            host.put_in_instance(RECORD, broken);
            let broken = error();
            assert!(
                broken.starts_with("Failed to parse packwiz.json: "),
                "{broken}"
            );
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
