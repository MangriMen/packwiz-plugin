//! `packwiz.json`, where `packwiz-installer` records what it installed in an instance. It is how
//! a file is followed through an update that renames it, and how the installer is told which
//! optional files the user wants: without its window it asks nobody and takes them all, unless it
//! finds each one in the record.

use std::collections::{BTreeMap, HashSet};

use aether_core_plugin_api::v0::HostError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    Result, ResultExt,
    host::Host,
    pack::{FileHash, IndexFile, PackIndex, PackwizPack},
    parse,
    plugin_folder::plugin_folder,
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
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InstalledFiles {
    #[serde(rename = "cachedFiles", default)]
    files: BTreeMap<String, InstalledFile>,
    /// Of the `pack.toml` that was installed last. Absent before the first installation finished.
    #[serde(rename = "packFileHash", skip_serializing_if = "Option::is_none")]
    pack_hash: Option<FileHash>,
    #[serde(rename = "indexFileHash", skip_serializing_if = "Option::is_none")]
    index_hash: Option<FileHash>,
    /// What only the installer reads; it goes back as it was.
    #[serde(flatten)]
    rest: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstalledFile {
    /// Of the entry as it was installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    hash: Option<FileHash>,
    /// Absent for a file that is not installed: of the other side, or optional and not chosen.
    #[serde(rename = "cachedLocation", skip_serializing_if = "Option::is_none")]
    location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_optional: Option<bool>,
    /// Whether the optional file is taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    option_value: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    only_other_side: Option<bool>,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

impl InstalledFiles {
    /// Start the record of a new instance, which the installer fills in.
    ///
    /// An instance of a plugin that kept the record elsewhere is told by having none. This one has
    /// to have it also when its first installation does not finish.
    pub fn start(host: &dyn Host, instance_id: &str) -> Result<Self> {
        let record = Self::default();
        record.save(host, instance_id)?;
        Ok(record)
    }

    pub fn save(&self, host: &dyn Host, instance_id: &str) -> Result<()> {
        let context = || format!("Failed to write {FILE_NAME}");
        let bytes = serde_json::to_vec(self).map_err(|e| format!("{}: {e}", context()))?;

        host.write_instance_file(instance_id, &record_path(host, instance_id)?, bytes)
            .context(context())
    }

    /// Without the record the installer takes the update for the first installation, and leaves
    /// the old version of every mod beside the new one. So a missing record is an error, and it
    /// says what to do: the user can reach the old place of the record, the plugin cannot.
    pub fn load(host: &dyn Host, instance_id: &str) -> Result<Self> {
        let folder = plugin_folder(host, instance_id)?;

        match host.read_instance_file(instance_id, &format!("{folder}/{FILE_NAME}")) {
            Ok(bytes) => parse::json(FILE_NAME, &bytes),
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
        self.pack_hash
            .as_ref()
            .is_some_and(|hash| hash.is(&pack.hash))
    }

    /// The optional files the instance has had to choose, and whether each one is taken.
    pub fn choices(&self) -> BTreeMap<String, bool> {
        self.files
            .iter()
            // The installer notes those of a server too, and takes them all there.
            .filter(|(_, file)| {
                file.is_optional == Some(true) && file.only_other_side != Some(true)
            })
            .map(|(entry, file)| (entry.clone(), file.option_value.unwrap_or(true)))
            .collect()
    }

    /// Whether this very version of the file is installed, and is not optional.
    pub fn has_required(&self, file: &IndexFile) -> bool {
        self.files.get(&file.path).is_some_and(|installed| {
            installed.is_optional != Some(true)
                && installed
                    .hash
                    .as_ref()
                    .is_some_and(|hash| hash.is(&file.hash))
        })
    }

    /// Make the installer take the optional `file`, or leave it out and delete it if it is there.
    pub fn choose(&mut self, file: &IndexFile, take: bool) {
        let entry = self.files.entry(file.path.clone()).or_default();

        entry.is_optional = Some(true);
        entry.only_other_side = None;
        if !take {
            // Otherwise the installer looks it up on CurseForge, and when it is one of those that
            // only the user can download, it stops until they do.
            entry.hash = Some(file.hash.clone());
        }
        self.set_choice(&file.path, take);
    }

    /// Put `choices` back over what the installer made of them. An optional file that is not among
    /// them was taken without anybody's choice, and is new again.
    pub fn restore_choices(&mut self, choices: &BTreeMap<String, bool>) {
        for id in self.choices().into_keys() {
            if let Some(&take) = choices.get(&id) {
                self.set_choice(&id, take);
            } else if let Some(file) = self.files.get_mut(&id) {
                *file = InstalledFile {
                    location: file.location.take(),
                    ..InstalledFile::default()
                };
                self.forget_pack();
            }
        }
    }

    /// Make the installer go through every file again. In a pack that did not change it only looks
    /// for missing ones.
    fn forget_pack(&mut self) {
        self.pack_hash = None;
        self.index_hash = None;
    }

    fn set_choice(&mut self, id: &str, take: bool) {
        let Some(file) = self.files.get_mut(id) else {
            return;
        };

        file.option_value = Some(take);
        let has_to_be_deleted = !take && file.location.is_some();
        if has_to_be_deleted {
            self.forget_pack();
        }
    }

    /// Note that a run that did not finish had already put the file of `entry` at `location`. The
    /// installer deletes only what is in the record, so the file would stay beside its next
    /// version, or when the user does not want it. `present` are the contents after that run.
    pub fn note_left(&mut self, entry: &str, location: &str, present: &HashSet<String>) {
        let file = self.files.entry(entry.to_owned()).or_default();

        let has_old_file = file
            .location
            .as_ref()
            .is_some_and(|old| present.contains(old));
        if !has_old_file {
            file.location = Some(location.to_owned());
            // It is not the version in the record, which the pack may yet go back to.
            file.hash = None;
            self.forget_pack();
        }
    }

    /// Forget the files that are neither installed nor in the pack any more. The installer keeps
    /// them, and with a chosen one among them it takes every update for an unfinished one.
    pub fn forget_dropped(&mut self, index: &PackIndex) {
        let in_pack: HashSet<&str> = index.files.iter().map(|file| file.path.as_str()).collect();

        self.files
            .retain(|entry, file| file.location.is_some() || in_pack.contains(entry.as_str()));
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

#[cfg(test)]
mod tests {
    use serde_json::json;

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
                    let file = InstalledFile {
                        location: Some(location.to_owned()),
                        ..InstalledFile::default()
                    };
                    (entry.to_owned(), file)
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

        assert!(started.files.is_empty());
        assert_eq!(InstalledFiles::load(&host, INSTANCE).unwrap(), started);
    }

    fn index_file(path: &str, hash: &str) -> IndexFile {
        IndexFile {
            path: path.to_owned(),
            hash: FileHash {
                format: "sha256".to_owned(),
                value: hash.to_owned(),
            },
            is_metafile: true,
            alias: None,
        }
    }

    fn json(record: &InstalledFiles) -> Value {
        serde_json::to_value(record).unwrap()
    }

    fn from_json(record: Value) -> InstalledFiles {
        serde_json::from_value(record).unwrap()
    }

    #[test]
    fn should_give_back_all_the_installer_wrote() {
        let record: Value = serde_json::from_str(INSTALLED).unwrap();

        assert_eq!(json(&from_json(record.clone())), record);
    }

    #[test]
    fn should_know_what_was_chosen() {
        let record = from_json(json!({ "cachedFiles": {
            "on": { "isOptional": true, "optionValue": true },
            "off": { "isOptional": true, "optionValue": false },
            "server": { "isOptional": true, "optionValue": true, "onlyOtherSide": true },
            "required": { "optionValue": true },
        }}));

        let choices: Vec<_> = record.choices().into_iter().collect();

        assert_eq!(
            choices,
            [("off".to_owned(), false), ("on".to_owned(), true)]
        );
    }

    #[test]
    fn should_tell_a_required_file_by_its_hash() {
        let hash = json!({ "type": "sha256", "value": "0A" });
        let record = from_json(json!({ "cachedFiles": {
            "lib": { "hash": hash },
            "map": { "hash": hash, "isOptional": true },
            "server": { "onlyOtherSide": true },
        }}));
        let has = |path: &str, hash: &str| record.has_required(&index_file(path, hash));

        assert!(has("lib", "0a"));
        assert!(!has("lib", "0b"));
        assert!(!has("map", "0a"));
        assert!(!has("server", "0a"));
        assert!(!has("new", "0a"));
    }

    #[test]
    fn should_write_a_choice_as_the_installer_reads_it() {
        let hash = |value: &str| json!({ "type": "sha256", "value": value });
        let mut record = from_json(json!({
            "packFileHash": hash("01"),
            "indexFileHash": hash("02"),
            "cachedFiles": {
                "was-required": { "hash": hash("03"), "cachedLocation": "a.jar", "linkedFileHash": 1 },
                "was-server": { "isOptional": true, "optionValue": true, "onlyOtherSide": true },
            }
        }));

        record.choose(&index_file("new", "04"), true);
        record.choose(&index_file("new-off", "05"), false);
        record.choose(&index_file("was-server", "06"), true);
        assert_eq!(
            json(&record),
            json!({
                "packFileHash": hash("01"),
                "indexFileHash": hash("02"),
                "cachedFiles": {
                    "new": { "isOptional": true, "optionValue": true },
                    "new-off": { "isOptional": true, "optionValue": false, "hash": hash("05") },
                    "was-server": { "isOptional": true, "optionValue": true },
                    "was-required": { "hash": hash("03"), "cachedLocation": "a.jar", "linkedFileHash": 1 },
                }
            })
        );

        // An installed file to delete.
        record.choose(&index_file("was-required", "03"), false);
        let record = json(&record);
        assert!(record.get("packFileHash").is_none());
        assert!(record.get("indexFileHash").is_none());
        assert_eq!(
            record["cachedFiles"]["was-required"],
            json!({
                "isOptional": true,
                "optionValue": false,
                "hash": hash("03"),
                "cachedLocation": "a.jar",
                "linkedFileHash": 1
            })
        );
    }

    #[test]
    fn should_forget_only_what_is_neither_installed_nor_in_the_pack() {
        let mut files = record(&[("installed", "a.jar")]);
        files.choose(&index_file("in-pack", "00"), true);
        files.choose(&index_file("dropped", "00"), true);

        files.forget_dropped(&PackIndex {
            files: vec![index_file("in-pack", "00")],
        });

        let left: Vec<_> = files.files.into_keys().collect();
        assert_eq!(left, ["in-pack", "installed"]);
    }

    #[test]
    fn should_note_a_file_left_by_a_run_that_did_not_finish() {
        let noted = |in_instance: &[&str]| {
            let mut files = record(&[(LIB, OLD)]);
            files.note_left(LIB, NEW, &present(in_instance));
            files.location_of(LIB).unwrap().to_owned()
        };
        assert_eq!(noted(&[NEW]), NEW);
        // Only one of the two can be noted, and the old one is the installer's for certain.
        assert_eq!(noted(&[OLD, NEW]), OLD);

        let mut files = record(&[]);
        files.note_left(LIB, NEW, &present(&[NEW]));
        assert_eq!(files.location_of(LIB), Some(NEW));
        assert!(files.choices().is_empty());

        // The pack may go back to the version in the record, and that is not the one left.
        let hash = index_file(LIB, "00").hash;
        let mut files = record(&[(LIB, OLD)]);
        files.pack_hash = Some(hash.clone());
        files.files.get_mut(LIB).unwrap().hash = Some(hash);
        files.note_left(LIB, NEW, &present(&[NEW]));
        assert!(!files.has_required(&index_file(LIB, "00")));
        assert_eq!(files.pack_hash, None);
    }

    #[test]
    fn should_make_a_file_new_again_that_nobody_chose() {
        let hash = json!({ "type": "sha256", "value": "00" });
        let taken = json!({
            "hash": hash, "isOptional": true, "optionValue": true, "cachedLocation": "a.jar"
        });
        let mut record = from_json(json!({
            "packFileHash": hash,
            "indexFileHash": hash,
            "cachedFiles": { "asked": taken, "new": taken }
        }));

        record.restore_choices(&BTreeMap::from([("asked".to_owned(), true)]));

        assert_eq!(
            json(&record),
            json!({ "cachedFiles": { "asked": taken, "new": { "cachedLocation": "a.jar" } } })
        );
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
}
