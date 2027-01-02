//! Files of CurseForge whose authors let no program download them. The installer stops at them
//! until they are in place.

use aether_core_plugin_api::v0::{ManualDownloadDto, OutputDto};

use crate::{
    Result,
    host::Host,
    pack::{Metafile, PackIndex, PackLocation, PackwizPack},
};

use super::output::curseforge_pages;

/// The files the installer needs from the user. None when it failed for another reason, or when
/// the pack cannot be read to tell where they go. `index` is that of `pack`, if it was read.
pub fn manual_downloads(
    host: &dyn Host,
    location: &PackLocation,
    pack: &PackwizPack,
    index: Option<&PackIndex>,
    output: &OutputDto,
) -> Vec<ManualDownloadDto> {
    let pages = curseforge_pages(output);
    if pages.is_empty() {
        return Vec::new();
    }

    let files = match index {
        Some(index) => find_files(host, location, index, &pages),
        None => PackIndex::read(host, location, pack)
            .and_then(|index| find_files(host, location, &index, &pages)),
    };
    files
        .inspect_err(|e| host.warn(&format!("Can't tell where the files of CurseForge go: {e}")))
        .unwrap_or_default()
}

/// The installer prints a path too, but on this computer, which the plugin knows nothing of.
fn find_files(
    host: &dyn Host,
    location: &PackLocation,
    index: &PackIndex,
    pages: &[(u64, String)],
) -> Result<Vec<ManualDownloadDto>> {
    let files = Metafile::read_all(host, location, index.metafiles().collect())?;

    Ok(files
        .into_iter()
        .filter_map(|(file, metafile)| {
            let id = metafile.curseforge_file()?;
            let (_, url) = pages.iter().find(|(page_id, _)| *page_id == id)?;
            Some(ManualDownloadDto {
                path: file.target(&metafile),
                name: metafile.name,
                url: url.clone(),
            })
        })
        .collect())
}
