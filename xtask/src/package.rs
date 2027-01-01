//! The plugin's files, in a folder and zipped.

use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::{host_functions, manifest::PluginManifest, workspace::Workspace};

/// Build the plugin and write its files to the bundle folder, which is returned.
pub fn bundle(workspace: &Workspace) -> Result<PathBuf> {
    Ok(write_bundle(workspace)?.0)
}

/// Bundle the plugin and zip it. Returns the path of the archive.
pub fn package(workspace: &Workspace) -> Result<PathBuf> {
    let (bundle_dir, files) = write_bundle(workspace)?;

    let package_dir = workspace.release_dir().join("package");
    create_dir(&package_dir)?;

    let path = package_dir
        .join(&workspace.plugin.name)
        .with_extension("zip");
    zip_files(&bundle_dir, &files, &path)
        .with_context(|| format!("can't write {}", path.display()))?;

    Ok(path)
}

/// The bundle folder and the names of the files written to it.
fn write_bundle(workspace: &Workspace) -> Result<(PathBuf, Vec<String>)> {
    let manifest = PluginManifest::new(&workspace.plugin)?;
    let wasm = workspace.build()?;

    let dir = workspace.release_dir().join("bundle");
    create_dir(&dir)?;

    let wasm_name = format!("{}.wasm", workspace.plugin.name);
    copy(&wasm, &dir.join(&wasm_name))?;
    // Checked on the copy that ships, against the list that goes into the manifest.
    host_functions::check(&dir.join(&wasm_name), &manifest.api.host_functions)?;

    let path = dir.join("manifest.json");
    fs::write(&path, serde_json::to_string_pretty(&manifest)?)
        .with_context(|| format!("can't write {}", path.display()))?;

    let mut files = vec![wasm_name, "manifest.json".to_owned()];
    for (name, required) in [("capabilities.json", true), ("icon.png", false)] {
        let source = workspace.plugin_dir().join(name);
        if required || source.exists() {
            copy(&source, &dir.join(name))?;
            files.push(name.to_owned());
        }
    }

    Ok((dir, files))
}

fn zip_files(dir: &Path, files: &[String], path: &Path) -> Result<()> {
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut zip = ZipWriter::new(File::create(path)?);

    for file in files {
        zip.start_file(file, options)?;
        zip.write_all(&fs::read(dir.join(file))?)?;
    }
    zip.finish()?;

    Ok(())
}

fn create_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).with_context(|| format!("can't create {}", path.display()))
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::copy(from, to)
        .with_context(|| format!("can't copy {} to {}", from.display(), to.display()))?;
    Ok(())
}
