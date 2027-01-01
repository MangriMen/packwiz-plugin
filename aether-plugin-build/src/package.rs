//! The plugin's files, in a folder and zipped.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::{manifest, wasm::Interface, workspace::Workspace};

struct Bundle {
    dir: PathBuf,
    /// The names of the files written to `dir`.
    files: Vec<String>,
    plugin_id: String,
}

/// Build the plugin and write its files to the bundle folder, which is returned.
pub fn bundle(workspace: &Workspace, id: Option<String>) -> Result<PathBuf> {
    Ok(write_bundle(workspace, id)?.dir)
}

/// Bundle the plugin and zip it. Returns the path of the archive.
pub fn package(workspace: &Workspace, id: Option<String>) -> Result<PathBuf> {
    let bundle = write_bundle(workspace, id)?;

    let package_dir = workspace.package_dir();
    create_dir(&package_dir)?;

    let path = package_dir.join(format!("{}.zip", bundle.plugin_id));
    zip_files(&bundle, &path).with_context(|| format!("can't write {}", path.display()))?;

    Ok(path)
}

fn write_bundle(workspace: &Workspace, id: Option<String>) -> Result<Bundle> {
    let wasm_name = format!("{}.wasm", workspace.plugin.name);
    let manifest = manifest::new(&workspace.plugin, &wasm_name, id)?;
    let capabilities = workspace.plugin_dir().join("capabilities.json");
    let icon = workspace.plugin_dir().join("icon.png");

    let wasm = workspace.build()?;
    let interface = Interface::read(&wasm)?;
    interface.check_host_functions(manifest.api.host_functions.as_deref().unwrap_or_default())?;

    let has_capabilities = capabilities.exists();
    if has_capabilities {
        let parsed = fs::read(&capabilities)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| Ok(serde_json::from_slice(&bytes)?))
            .with_context(|| format!("can't read {}", capabilities.display()))?;
        interface.check_handlers(&parsed)?;
    }

    // Nothing of an earlier bundle may stay in it.
    let dir = workspace.bundle_dir();
    remove_dir(&dir)?;
    create_dir(&dir)?;

    copy(&wasm, &dir.join(&wasm_name))?;
    let path = dir.join("manifest.json");
    fs::write(&path, serde_json::to_string_pretty(&manifest)?)
        .with_context(|| format!("can't write {}", path.display()))?;
    let mut files = vec![wasm_name, "manifest.json".to_owned()];

    if has_capabilities {
        copy(&capabilities, &dir.join("capabilities.json"))?;
        files.push("capabilities.json".to_owned());
    }
    if icon.exists() {
        copy(&icon, &dir.join("icon.png"))?;
        files.push("icon.png".to_owned());
    }

    Ok(Bundle {
        dir,
        files,
        plugin_id: manifest.metadata.id,
    })
}

fn zip_files(bundle: &Bundle, path: &Path) -> Result<()> {
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut zip = ZipWriter::new(File::create(path)?);

    for file in &bundle.files {
        zip.start_file(file, options)?;
        zip.write_all(&fs::read(bundle.dir.join(file))?)?;
    }
    zip.finish()?;

    Ok(())
}

/// Delete what the release build of the plugin left. The other packages may share the folder.
pub fn clean(workspace: &Workspace) -> Result<()> {
    workspace.clean()?;
    remove_dir(&workspace.bundle_dir())?;
    remove_dir(&workspace.package_dir())
}

fn remove_dir(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("can't delete {}", path.display()))
        }
        _ => Ok(()),
    }
}

fn create_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).with_context(|| format!("can't create {}", path.display()))
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::copy(from, to)
        .with_context(|| format!("can't copy {} to {}", from.display(), to.display()))?;
    Ok(())
}
