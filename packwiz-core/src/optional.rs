//! The files of a pack the user may leave out.

use std::collections::BTreeMap;

use aether_core_plugin_api::v0::{
    ListOptionalFilesParamsDto, OptionalPackFileDto, OptionalPackFilesDto,
};

use crate::{
    Result,
    host::Host,
    import::check_importer,
    installer::InstalledFiles,
    pack::{IndexFile, Metafile, PackIndex, PackLocation, PackwizPack},
    settings::PackwizSettings,
};

/// What the launcher asks the user about, before it imports or updates a pack.
pub fn list_optional_files(
    host: &dyn Host,
    params: &ListOptionalFilesParamsDto,
) -> Result<OptionalPackFilesDto> {
    let (location, installed) = match params {
        ListOptionalFilesParamsDto::Source {
            importer_id,
            source,
        } => {
            check_importer(importer_id)?;
            (PackLocation::from(source), InstalledFiles::default())
        }
        ListOptionalFilesParamsDto::Instance { instance_id } => {
            let settings = PackwizSettings::load(host, instance_id)?;
            (
                PackLocation::from_pack_path(&settings.pack_path),
                InstalledFiles::load(host, instance_id)?,
            )
        }
    };

    let pack = PackwizPack::read(host, &location)?;
    let optional = OptionalFiles::read(host, &location, &pack, &installed)?;
    let choices = installed.choices();

    Ok(OptionalPackFilesDto {
        game: Some(pack.game()?),
        files: optional
            .files
            .into_iter()
            .map(|file| {
                let selected = choices.get(file.id()).copied();
                OptionalPackFileDto {
                    id: file.id().to_owned(),
                    name: file.name,
                    description: file.description,
                    default_enabled: file.default,
                    selected,
                    is_new: selected.is_none(),
                }
            })
            .collect(),
    })
}

pub struct OptionalFiles {
    pub index: PackIndex,
    pub files: Vec<OptionalFile>,
    /// Where each file whose metafile was read goes in the instance, by its entry in the index.
    /// The required ones are here too: an update may bring any of them.
    pub targets: Vec<(String, String)>,
}

pub struct OptionalFile {
    pub file: IndexFile,
    name: String,
    description: Option<String>,
    /// Whether the pack takes it unless the user changes that.
    pub default: bool,
}

impl OptionalFile {
    /// Its metafile keeps the name from version to version, and the installer's record has the
    /// file under it.
    pub fn id(&self) -> &str {
        &self.file.path
    }
}

impl OptionalFiles {
    /// Only its metafile says whether a file is optional, so all of them are read, except those of
    /// the files `installed` has as required ones.
    pub fn read(
        host: &dyn Host,
        location: &PackLocation,
        pack: &PackwizPack,
        installed: &InstalledFiles,
    ) -> Result<Self> {
        let index = PackIndex::read(host, location, pack)?;
        let unknown = index
            .metafiles()
            .filter(|file| !installed.has_required(file))
            .collect();

        let metafiles = Metafile::read_all(host, location, unknown)?;
        let targets = metafiles
            .iter()
            .map(|(file, metafile)| (file.path.clone(), file.target(metafile)))
            .collect();

        let files = metafiles
            .into_iter()
            .filter_map(|(file, metafile)| {
                let option = metafile.choice()?;
                Some(OptionalFile {
                    description: option.description.clone(),
                    default: option.default,
                    file: file.clone(),
                    name: metafile.name,
                })
            })
            .collect();

        Ok(Self {
            index,
            files,
            targets,
        })
    }

    /// How many of them are not among `choices`.
    pub fn count_undecided(&self, choices: &BTreeMap<String, bool>) -> usize {
        self.files
            .iter()
            .filter(|file| !choices.contains_key(file.id()))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use aether_core_plugin_api::v0::ImportSourceDto;

    use super::*;
    use crate::host::fake::{FakeHost, FakePack, INSTANCE, PACK_URL, optional, required};

    fn of_source(importer_id: &str) -> ListOptionalFilesParamsDto {
        ListOptionalFilesParamsDto::Source {
            importer_id: importer_id.to_owned(),
            source: ImportSourceDto::Url {
                url: PACK_URL.to_owned(),
            },
        }
    }

    fn of_instance() -> ListOptionalFilesParamsDto {
        ListOptionalFilesParamsDto::Instance {
            instance_id: INSTANCE.to_owned(),
        }
    }

    fn pack() -> FakePack {
        FakePack {
            files: vec![
                ("mods/lib.pw.toml", required("Lib", "lib.jar")),
                ("mods/map.pw.toml", optional("Map", "map.jar", true)),
                ("mods/light.pw.toml", optional("Light", "light.jar", false)),
            ],
            ..FakePack::default()
        }
    }

    /// Each file with its `defaultEnabled`, `selected` and `isNew`.
    fn listed(
        host: &FakeHost,
        params: &ListOptionalFilesParamsDto,
    ) -> Vec<(String, bool, Option<bool>, bool)> {
        list_optional_files(host, params)
            .unwrap()
            .files
            .into_iter()
            .map(|file| (file.id, file.default_enabled, file.selected, file.is_new))
            .collect()
    }

    #[test]
    fn should_list_what_a_pack_leaves_to_the_user() {
        let host = FakeHost::default();
        host.publish(&pack());

        let answer = list_optional_files(&host, &of_source("packwiz")).unwrap();

        assert_eq!(answer.game.unwrap().game_version, "1.20.1");
        assert_eq!(
            answer.files,
            [
                OptionalPackFileDto {
                    id: "mods/map.pw.toml".to_owned(),
                    name: "Map".to_owned(),
                    description: Some("About Map".to_owned()),
                    default_enabled: true,
                    selected: None,
                    is_new: true,
                },
                OptionalPackFileDto {
                    id: "mods/light.pw.toml".to_owned(),
                    name: "Light".to_owned(),
                    description: Some("About Light".to_owned()),
                    default_enabled: false,
                    selected: None,
                    is_new: true,
                }
            ]
        );

        assert!(list_optional_files(&host, &of_source("other")).is_err());
    }

    #[test]
    fn should_tell_what_was_chosen_in_the_instance() {
        let host = FakeHost::with_instance();
        host.publish(&pack());
        host.record_pack(r#"{"mods/map.pw.toml": {"isOptional": true, "optionValue": false}}"#);

        assert_eq!(
            listed(&host, &of_instance()),
            [
                ("mods/map.pw.toml".to_owned(), true, Some(false), false),
                ("mods/light.pw.toml".to_owned(), false, None, true),
            ]
        );
    }

    #[test]
    fn should_not_read_what_the_record_tells() {
        let host = FakeHost::with_instance();
        let pack = pack();
        host.publish(&pack);
        let lib = crate::pack::FileHash::sha256(pack.files[0].1.as_bytes()).value;
        host.record_pack(&format!(
            r#"{{"mods/lib.pw.toml": {{"hash": {{"type": "sha256", "value": "{lib}"}}}}}}"#
        ));

        assert_eq!(listed(&host, &of_instance()).len(), 2);

        let requests = host.requests.take();
        assert!(
            !requests.iter().any(|url| url.ends_with("lib.pw.toml")),
            "{requests:?}"
        );
    }
}
