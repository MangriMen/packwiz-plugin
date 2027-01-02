//! The launcher, as the plugin's [`Host`]: every host function the plugin calls is called from
//! here. They are the `host_functions` of `Cargo.toml`.

use std::collections::HashMap;

use aether_core_plugin_pdk::{
    self as pdk,
    api::v0::{
        ChangeContentsParamsDto, CommandDto, DownloadToCacheParamsDto, FileHashDto, HttpRequestDto,
        NewInstanceDto, OutputDto, PluginFailureDto, ReadInstanceFileParamsDto,
        WriteInstanceFileParamsDto,
    },
    host,
};
use packwiz_core::{Content, Error, Host, LogLevel, Result};

pub struct Launcher;

impl Host for Launcher {
    fn log(&self, level: LogLevel, message: &str) {
        let _ = host::log(level, message);
    }

    fn plugin_id(&self) -> Result<String> {
        pdk::plugin_id().map_err(error)
    }

    fn http_get(&self, url: &str) -> Result<(u16, Vec<u8>)> {
        host::http_get(HttpRequestDto {
            url: url.to_owned(),
            headers: HashMap::new(),
        })
        .map(|response| (response.status, response.body))
        .map_err(error)
    }

    /// The launcher mounts the folders the user granted, so these are read directly.
    fn read_granted_file(&self, path: &str) -> Result<Vec<u8>> {
        std::fs::read(path).map_err(|e| e.to_string().into())
    }

    fn download_to_cache(&self, url: &str, sha256: &str) -> Result<String> {
        host::download_to_cache(DownloadToCacheParamsDto {
            url: url.to_owned(),
            hash: FileHashDto::sha256(sha256),
        })
        .map(|cached| cached.path)
        .map_err(error)
    }

    fn create_instance(&self, instance: NewInstanceDto) -> Result<String> {
        host::instance_create(instance)
            .map(|created| created.instance_id)
            .map_err(error)
    }

    fn instance_dir(&self, instance_id: &str) -> Result<String> {
        host::instance_get_dir(instance_id)
            .map(|dir| dir.path)
            .map_err(error)
    }

    fn instance_plugin_dir(&self, instance_id: &str) -> Result<String> {
        host::instance_plugin_get_dir(instance_id)
            .map(|dir| dir.path)
            .map_err(error)
    }

    fn read_instance_file(&self, instance_id: &str, path: &str) -> Result<Vec<u8>> {
        host::read_instance_file(ReadInstanceFileParamsDto {
            instance_id: instance_id.to_owned(),
            relative_path: path.to_owned(),
        })
        .map_err(error)
    }

    fn write_instance_file(&self, instance_id: &str, path: &str, bytes: Vec<u8>) -> Result<()> {
        host::write_instance_file(WriteInstanceFileParamsDto {
            instance_id: instance_id.to_owned(),
            relative_path: path.to_owned(),
            bytes,
        })
        .map_err(error)
    }

    fn list_contents(&self, instance_id: &str) -> Result<Vec<Content>> {
        let contents = host::list_content(instance_id).map_err(error)?;

        Ok(contents
            .files
            .into_values()
            .map(|file| Content {
                path: file.content_path,
                disabled: file.disabled,
            })
            .collect())
    }

    fn enable_contents(&self, instance_id: &str, paths: Vec<String>) -> Result<()> {
        host::enable_contents(contents(instance_id, paths)).map_err(error)
    }

    fn disable_contents(&self, instance_id: &str, paths: Vec<String>) -> Result<()> {
        host::disable_contents(contents(instance_id, paths)).map_err(error)
    }

    fn get_java(&self, version: u32) -> Result<String> {
        host::get_java(version).map(|java| java.path).map_err(error)
    }

    fn install_java(&self, version: u32) -> Result<String> {
        host::install_java(version)
            .map(|java| java.path)
            .map_err(error)
    }

    fn run_command(&self, command: CommandDto) -> Result<OutputDto> {
        host::run_command(command).map_err(error)
    }
}

fn contents(instance_id: &str, paths: Vec<String>) -> ChangeContentsParamsDto {
    ChangeContentsParamsDto {
        instance_id: instance_id.to_owned(),
        paths,
    }
}

fn error(error: pdk::Error) -> Error {
    Error(PluginFailureDto {
        message: error.to_string(),
        host: error.host_error().cloned(),
        files_changed: false,
    })
}

/// The error in the form the launcher reads back.
pub fn failure(Error(failure): Error) -> extism_pdk::Error {
    extism_pdk::Error::msg(failure.encode())
}
