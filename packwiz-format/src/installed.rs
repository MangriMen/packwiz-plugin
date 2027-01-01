use std::collections::BTreeMap;

use serde::Deserialize;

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
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(bytes).map_err(|e| format!("Failed to parse packwiz.json: {e}"))
    }

    /// The entry whose file is at `location`.
    pub fn entry_at(&self, location: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|(_, file)| file.location.as_deref() == Some(location))
            .map(|(entry, _)| entry.as_str())
    }

    /// Where the file of `entry` is.
    pub fn location_of(&self, entry: &str) -> Option<&str> {
        self.files.get(entry)?.location.as_deref()
    }
}

/// Where the file that the `.pw.toml` at `entry` describes goes: next to it.
pub fn download_location(entry: &str, metafile: &[u8]) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Metafile {
        filename: String,
    }

    let Metafile { filename } =
        toml::from_slice(metafile).map_err(|e| format!("Failed to parse {entry}: {e}"))?;

    Ok(match entry.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{filename}"),
        None => filename,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn should_find_the_entry_of_a_file_and_the_file_of_an_entry() {
        let installed = InstalledFiles::from_json(INSTALLED.as_bytes()).unwrap();

        assert_eq!(
            installed.entry_at("mods/lib-1.jar"),
            Some("mods/lib.pw.toml")
        );
        assert_eq!(installed.entry_at("config/a.txt"), Some("config/a.txt"));
        assert_eq!(installed.entry_at("mods/of-the-user.jar"), None);

        assert_eq!(
            installed.location_of("mods/lib.pw.toml"),
            Some("mods/lib-1.jar")
        );
        assert_eq!(installed.location_of("mods/server.pw.toml"), None);
        assert_eq!(installed.location_of("mods/gone.pw.toml"), None);
    }

    #[test]
    fn should_read_a_record_without_files_and_refuse_a_broken_one() {
        let empty = InstalledFiles::from_json(b"{}").unwrap();
        assert_eq!(empty.entry_at("mods/lib-1.jar"), None);

        assert!(InstalledFiles::from_json(b"").is_err());
    }

    #[test]
    fn should_place_the_download_next_to_its_metafile() {
        let metafile = b"name = \"Lib\"\nfilename = \"lib-2.jar\"\nside = \"both\"\n";

        assert_eq!(
            download_location("mods/lib.pw.toml", metafile),
            Ok("mods/lib-2.jar".to_owned())
        );
        assert_eq!(
            download_location("lib.pw.toml", metafile),
            Ok("lib-2.jar".to_owned())
        );
        assert!(download_location("mods/lib.pw.toml", b"name = \"Lib\"").is_err());
    }
}
