//! A `.pw.toml`: what to download for one file of the pack.

use serde::Deserialize;

use crate::{Result, host::Host, parse};

use super::{IndexFile, PackLocation, fetch::fetch, path::resolve};

#[derive(Debug, Deserialize)]
pub struct Metafile {
    pub name: String,
    filename: String,
    side: Option<String>,
    option: Option<FileOption>,
    #[serde(default)]
    update: UpdateSources,
}

#[derive(Debug, Deserialize)]
pub struct FileOption {
    #[serde(default)]
    optional: bool,
    pub description: Option<String>,
    /// Whether the pack takes the file unless the user changes that.
    #[serde(default)]
    pub default: bool,
}

#[derive(Debug, Default, Deserialize)]
struct UpdateSources {
    curseforge: Option<CurseForge>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct CurseForge {
    file_id: u64,
}

impl Metafile {
    /// `path` is where the metafile itself is in the pack.
    pub fn from_toml(path: &str, bytes: &[u8]) -> Result<Self> {
        parse::toml(path, bytes)
    }

    /// Each of `files` with its metafile. One that cannot be read fails them all.
    pub fn read_all<'f>(
        host: &dyn Host,
        location: &PackLocation,
        files: Vec<&'f IndexFile>,
    ) -> Result<Vec<(&'f IndexFile, Self)>> {
        let contents = fetch(host, location, &files)?;

        files
            .into_iter()
            .zip(contents)
            .map(|(file, bytes)| Ok((file, Self::from_toml(&file.path, &bytes)?)))
            .collect()
    }

    /// What the user is asked of the file, `None` when they have no choice: it is required, or it
    /// is not for a client.
    pub fn choice(&self) -> Option<&FileOption> {
        let is_for_client = self
            .side
            .as_ref()
            .is_none_or(|side| !side.eq_ignore_ascii_case("server"));

        self.option
            .as_ref()
            .filter(|option| option.optional && is_for_client)
    }

    /// Where the download goes: next to the metafile at `path`.
    pub fn target(&self, path: &str) -> String {
        resolve(path, &self.filename)
    }

    /// The id of the file on CurseForge, when it is from there.
    pub fn curseforge_file(&self) -> Option<u64> {
        self.update.curseforge.as_ref().map(|file| file.file_id)
    }
}

impl IndexFile {
    /// Where the file goes in the instance. `metafile` is the one it is.
    pub fn target(&self, metafile: &Metafile) -> String {
        self.alias
            .clone()
            .unwrap_or_else(|| metafile.target(&self.path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB: &str = "name = \"Lib\"\nfilename = \"lib-2.jar\"\n";

    fn metafile(rest: &str) -> Metafile {
        Metafile::from_toml("mods/lib.pw.toml", format!("{LIB}{rest}").as_bytes()).unwrap()
    }

    #[test]
    fn should_place_the_download_next_to_its_metafile() {
        assert_eq!(metafile("").target("mods/lib.pw.toml"), "mods/lib-2.jar");
        assert_eq!(metafile("").target("lib.pw.toml"), "lib-2.jar");
        assert!(Metafile::from_toml("mods/lib.pw.toml", b"name = \"Lib\"").is_err());
    }

    #[test]
    fn should_offer_a_choice_only_of_what_a_client_may_leave_out() {
        let optional = "[option]\noptional = true\ndefault = true\ndescription = \"A map\"";

        for side in ["", "side = \"both\"\n", "side = \"client\"\n"] {
            let metafile = metafile(&format!("{side}{optional}"));
            let option = metafile.choice().unwrap();
            assert!(option.default);
            assert_eq!(option.description.as_deref(), Some("A map"));
        }

        assert!(metafile("").choice().is_none());
        assert!(metafile("[option]\noptional = false").choice().is_none());
        let server = metafile(&format!("side = \"server\"\n{optional}"));
        assert!(server.choice().is_none());

        let bare = metafile("[option]\noptional = true");
        assert!(!bare.choice().unwrap().default);
    }

    #[test]
    fn should_know_the_file_on_curseforge() {
        let curseforge = "[update.curseforge]\nfile-id = 42\nproject-id = 7";
        assert_eq!(metafile(curseforge).curseforge_file(), Some(42));

        let modrinth = "[update.modrinth]\nmod-id = \"a\"\nversion = \"b\"";
        assert_eq!(metafile(modrinth).curseforge_file(), None);
    }
}
