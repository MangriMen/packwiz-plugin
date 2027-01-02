//! The index of a pack: every file it has.

use serde::Deserialize;

use crate::{Result, host::Host, parse};

use super::{FileHash, PackLocation, PackwizPack, path::resolve};

pub struct PackIndex {
    pub files: Vec<IndexFile>,
}

#[derive(Clone)]
pub struct IndexFile {
    /// From the folder of the pack, as all paths here.
    pub path: String,
    pub hash: FileHash,
    /// Whether it is a `.pw.toml`, which says what to download, and not the file itself.
    pub is_metafile: bool,
    /// Where its file goes, when the pack does not leave that to the file.
    pub alias: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawIndex {
    hash_format: String,
    #[serde(default)]
    files: Vec<RawFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct RawFile {
    file: String,
    hash: String,
    hash_format: Option<String>,
    alias: Option<String>,
    #[serde(default)]
    metafile: bool,
}

impl PackIndex {
    pub fn read(host: &dyn Host, location: &PackLocation, pack: &PackwizPack) -> Result<Self> {
        let path = resolve("", &pack.index.file);
        let bytes = location.beside(&path).read(host)?;

        // The installer stops at it as well, but only after the user was asked to let it run.
        if !pack.index.hash().admits(&bytes) {
            return Err(format!(
                "{path} does not match pack.toml. The pack may have changed just now: try again in \
                 a few minutes. If that does not help, its author has to run `packwiz refresh`."
            )
            .into());
        }

        Self::from_toml(&path, &bytes)
    }

    fn from_toml(path: &str, bytes: &[u8]) -> Result<Self> {
        let index: RawIndex = parse::toml(path, bytes)?;

        let files = index
            .files
            .into_iter()
            .map(|file| IndexFile {
                path: resolve(path, &file.file),
                hash: FileHash {
                    format: file
                        .hash_format
                        .unwrap_or_else(|| index.hash_format.clone()),
                    value: file.hash,
                },
                is_metafile: file.metafile,
                alias: file.alias.map(|alias| resolve(path, &alias)),
            })
            .collect();

        Ok(Self { files })
    }

    pub fn metafiles(&self) -> impl Iterator<Item = &IndexFile> {
        self.files.iter().filter(|file| file.is_metafile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_an_index_packwiz_wrote() {
        let index = PackIndex::from_toml(
            "sub/index.toml",
            br#"
hash-format = "sha256"

[[files]]
file = "config/a.txt"
hash = "00"
hash-format = "md5"
alias = "config/b.txt"

[[files]]
file = "mods/lib.pw.toml"
hash = "01"
metafile = true
"#,
        )
        .unwrap();

        let [config, lib] = &index.files[..] else {
            panic!("{}", index.files.len())
        };
        assert_eq!(config.path, "sub/config/a.txt");
        assert_eq!(config.alias.as_deref(), Some("sub/config/b.txt"));
        assert_eq!(config.hash.format, "md5");
        assert_eq!(lib.path, "sub/mods/lib.pw.toml");
        assert_eq!(lib.hash.format, "sha256");
        assert_eq!(lib.hash.value, "01");
        assert!(lib.alias.is_none());

        let metafiles: Vec<_> = index.metafiles().map(|file| file.path.as_str()).collect();
        assert_eq!(metafiles, [lib.path.as_str()]);

        let empty = PackIndex::from_toml("index.toml", b"hash-format = \"sha256\"").unwrap();
        assert!(empty.files.is_empty());
    }
}
