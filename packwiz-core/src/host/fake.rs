//! A launcher for the tests: one instance, kept in memory.

use std::{cell::RefCell, collections::BTreeMap};

use aether_core_plugin_api::v0::{
    CommandDto, HostError, NewInstanceDto, OutputDto, PluginFailureDto,
};

use crate::{
    Error, Result,
    host::{Content, Host, LogLevel},
    pack::{PackLocation, PackwizPack},
};

pub const INSTANCE: &str = "one";
/// Not the id the plugin has in its own manifest: it has to ask.
pub const PLUGIN: &str = "packwiz-under-test";
/// Where the plugin keeps its settings in the instance.
pub const SETTINGS: &str = ".metadata/plugins/packwiz-under-test/packwiz.toml";
/// Where the installer keeps its record.
pub const RECORD: &str = ".metadata/plugins/packwiz-under-test/packwiz.json";

type Files = RefCell<BTreeMap<String, Vec<u8>>>;
type Installer = dyn Fn(&FakeHost, &CommandDto) -> Result<OutputDto>;

pub struct FakeHost {
    pub web: Files,
    pub disk: Files,
    /// The files of the instance, by their paths in it.
    pub files: Files,
    /// The contents of the instance: whether each one is disabled.
    pub contents: RefCell<BTreeMap<String, bool>>,
    pub created: RefCell<Vec<NewInstanceDto>>,
    pub commands: RefCell<Vec<CommandDto>>,
    /// The messages logged as errors.
    pub errors: RefCell<Vec<String>>,
    /// What a command does and answers. By default it does nothing and succeeds, as the installer
    /// does when the user skips the update.
    pub installer: Box<Installer>,
    pub plugin_dir: String,
    pub has_java: bool,
    /// `enable_contents` fails after this many.
    pub enable_at_most: Option<usize>,
    pub disable_fails: bool,
}

impl Default for FakeHost {
    fn default() -> Self {
        Self {
            web: Files::default(),
            disk: Files::default(),
            files: Files::default(),
            contents: RefCell::default(),
            created: RefCell::default(),
            commands: RefCell::default(),
            errors: RefCell::default(),
            installer: Box::new(|_, _| Ok(exit(0))),
            plugin_dir: format!("/instances/{INSTANCE}/.metadata/plugins/{PLUGIN}"),
            has_java: true,
            enable_at_most: None,
            disable_fails: false,
        }
    }
}

/// The answer of a program that printed nothing.
pub fn exit(code: i32) -> OutputDto {
    OutputDto {
        exit_code: Some(code),
        stdout: Vec::new(),
        stderr: Vec::new(),
        stdout_truncated: false,
        stderr_truncated: false,
    }
}

impl FakeHost {
    pub fn put_on_web(&self, url: &str, body: impl AsRef<[u8]>) {
        put(&self.web, url, body);
    }

    pub fn put_on_disk(&self, path: &str, bytes: impl AsRef<[u8]>) {
        put(&self.disk, path, bytes);
    }

    pub fn put_in_instance(&self, path: &str, bytes: impl AsRef<[u8]>) {
        put(&self.files, path, bytes);
    }

    /// What the installer writes when it is done: the pack at `url` and where its files are.
    pub fn record_pack(&self, url: &str, files: &str) {
        let pack = PackwizPack::read(self, &PackLocation::Url(url.to_owned())).unwrap();
        let hash = format!(r#"{{"type": "sha256", "value": "{}"}}"#, pack.sha256);
        self.put_in_instance(
            RECORD,
            format!(r#"{{"packFileHash": {hash}, "cachedFiles": {files}}}"#),
        );
    }

    pub fn put_content(&self, path: &str, disabled: bool) {
        self.contents.borrow_mut().insert(path.to_owned(), disabled);
    }

    pub fn disabled(&self) -> Vec<String> {
        let contents = self.contents.borrow();
        let disabled = contents.iter().filter(|(_, disabled)| **disabled);
        disabled.map(|(path, _)| path.clone()).collect()
    }
}

fn put(files: &Files, path: &str, bytes: impl AsRef<[u8]>) {
    files
        .borrow_mut()
        .insert(path.to_owned(), bytes.as_ref().to_vec());
}

fn get(files: &Files, path: &str) -> Result<Vec<u8>> {
    let files = files.borrow();
    files.get(path).cloned().ok_or_else(|| {
        host_error(HostError::NotFound {
            message: format!("there is no {path}"),
        })
    })
}

/// The error of a host function, as the plugin crate passes it on.
pub fn host_error(error: HostError) -> Error {
    Error(PluginFailureDto {
        message: error.to_string(),
        host: Some(error),
        files_changed: false,
    })
}

/// For a change of nothing the launcher would take its lock in vain.
fn check_change(instance_id: &str, paths: &[String]) {
    assert_eq!(instance_id, INSTANCE);
    assert!(!paths.is_empty());
}

impl Host for FakeHost {
    fn log(&self, level: LogLevel, message: &str) {
        if level == LogLevel::Error {
            self.errors.borrow_mut().push(message.to_owned());
        }
    }

    fn plugin_id(&self) -> Result<String> {
        Ok(PLUGIN.to_owned())
    }

    fn http_get(&self, url: &str) -> Result<(u16, Vec<u8>)> {
        Ok(get(&self.web, url).map_or((404, b"Not found".to_vec()), |body| (200, body)))
    }

    fn read_granted_file(&self, path: &str) -> Result<Vec<u8>> {
        get(&self.disk, path)
    }

    fn download_to_cache(&self, _url: &str, sha256: &str) -> Result<String> {
        Ok(format!("/cache/{sha256}"))
    }

    fn create_instance(&self, instance: NewInstanceDto) -> Result<String> {
        self.created.borrow_mut().push(instance);
        Ok(INSTANCE.to_owned())
    }

    fn instance_dir(&self, instance_id: &str) -> Result<String> {
        Ok(format!("/instances/{instance_id}"))
    }

    fn instance_plugin_dir(&self, instance_id: &str) -> Result<String> {
        assert_eq!(instance_id, INSTANCE);
        Ok(self.plugin_dir.clone())
    }

    fn read_instance_file(&self, instance_id: &str, path: &str) -> Result<Vec<u8>> {
        assert_eq!(instance_id, INSTANCE);
        get(&self.files, path)
    }

    fn write_instance_file(&self, instance_id: &str, path: &str, bytes: Vec<u8>) -> Result<()> {
        assert_eq!(instance_id, INSTANCE);
        self.put_in_instance(path, bytes);
        Ok(())
    }

    fn list_contents(&self, instance_id: &str) -> Result<Vec<Content>> {
        assert_eq!(instance_id, INSTANCE);
        let contents = self.contents.borrow();
        Ok(contents
            .iter()
            .map(|(path, &disabled)| Content {
                path: path.clone(),
                disabled,
            })
            .collect())
    }

    fn enable_contents(&self, instance_id: &str, paths: Vec<String>) -> Result<()> {
        check_change(instance_id, &paths);
        for (i, path) in paths.iter().enumerate() {
            if self.enable_at_most == Some(i) {
                return Err(format!("{path} is in use").into());
            }
            self.put_content(path, false);
        }
        Ok(())
    }

    fn disable_contents(&self, instance_id: &str, paths: Vec<String>) -> Result<()> {
        check_change(instance_id, &paths);
        if self.disable_fails {
            return Err("a file is in use".into());
        }
        for path in paths {
            if let Some(disabled) = self.contents.borrow_mut().get_mut(&path) {
                *disabled = true;
            }
        }
        Ok(())
    }

    fn get_java(&self, version: u32) -> Result<String> {
        if self.has_java {
            Ok(format!("/java/{version}"))
        } else {
            Err("no such Java".into())
        }
    }

    fn install_java(&self, version: u32) -> Result<String> {
        Ok(format!("/installed-java/{version}"))
    }

    fn run_command(&self, command: CommandDto) -> Result<OutputDto> {
        let output = (self.installer)(self, &command);
        self.commands.borrow_mut().push(command);
        output
    }
}
