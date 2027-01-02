//! A launcher for the tests: one instance, kept in memory.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    fmt::Write,
};

use aether_core_plugin_api::v0::{
    CommandDto, HostError, HttpErrorDto, HttpResponseDto, NewInstanceDto, OutputDto,
    PluginFailureDto,
};

use crate::{
    Error, Result,
    host::{Content, Host, LogLevel},
    pack::{FileHash, PackLocation, PackwizPack},
};

pub const PACK_URL: &str = "https://a.b/pack.toml";

pub const INSTANCE: &str = "one";
/// Not the id the plugin has in its own manifest: it has to ask.
pub const PLUGIN: &str = "packwiz-under-test";
/// Where the plugin keeps its settings in the instance.
pub const SETTINGS: &str = ".metadata/plugins/packwiz-under-test/packwiz.toml";
/// Where the installer keeps its record.
pub const RECORD: &str = ".metadata/plugins/packwiz-under-test/packwiz.json";

type Files = RefCell<BTreeMap<String, Vec<u8>>>;
type Installer = dyn Fn(&FakeHost, &CommandDto) -> Result<OutputDto>;
type Failure = dyn Fn(&str, usize) -> Option<Error>;

/// As packwiz-installer v0.5.14 prints it on stderr, with fewer stack frames.
pub const MANUAL_STDERR: &str = "\
java.lang.Exception: This mod is excluded from the CurseForge API and must be downloaded manually.
Please go to https://www.curseforge.com/minecraft/mc-mods/map/files/42 and save this file to D:\\a\\mods\\map.jar
\tat link.infra.packwiz.installer.metadata.curseforge.CurseForgeSourcerKt.resolveCfMetadata(CurseForgeSourcer.kt:151)
java.lang.Exception: This mod is excluded from the CurseForge API and must be downloaded manually.
Please go to https://www.curseforge.com/minecraft/shaders/light/files/43 and save this file to D:\\a\\shaderpacks\\light.zip
\tat link.infra.packwiz.installer.metadata.curseforge.CurseForgeSourcerKt.resolveCfMetadata(CurseForgeSourcer.kt:151)
";

pub struct FakeHost {
    pub web: Files,
    pub cache: Files,
    /// The URLs that were asked for.
    pub requests: RefCell<Vec<String>>,
    /// How the request of a URL fails, by how many times it was sent.
    pub fails: Box<Failure>,
    pub disk: Files,
    /// The files of the instance, by their paths in it.
    pub files: Files,
    /// The contents of the instance: whether each one is disabled.
    pub contents: RefCell<BTreeMap<String, bool>>,
    pub created: RefCell<Vec<NewInstanceDto>>,
    pub commands: RefCell<Vec<CommandDto>>,
    /// The messages logged as errors.
    pub errors: RefCell<Vec<String>>,
    /// What a command does and answers. By default it takes what the record tells it to, and
    /// writes there which pack it installed.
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
            cache: Files::default(),
            requests: RefCell::default(),
            fails: Box::new(|_, _| None),
            disk: Files::default(),
            files: Files::default(),
            contents: RefCell::default(),
            created: RefCell::default(),
            commands: RefCell::default(),
            errors: RefCell::default(),
            installer: Box::new(|host, command| {
                host.finish(command.args.last().unwrap());
                Ok(exit(0))
            }),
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

pub struct FakePack {
    pub version: &'static str,
    pub minecraft: &'static str,
    /// The line of `[versions]` with the loader.
    pub loader: &'static str,
    /// The metafiles by their paths.
    pub files: Vec<(&'static str, String)>,
}

impl Default for FakePack {
    fn default() -> Self {
        Self {
            version: "1",
            minecraft: "1.20.1",
            loader: "fabric = \"0.15.0\"",
            files: Vec::new(),
        }
    }
}

impl FakePack {
    fn index(&self) -> String {
        let mut index = "hash-format = \"sha256\"\n".to_owned();
        for (path, metafile) in &self.files {
            let hash = FileHash::sha256(metafile.as_bytes()).value;
            write!(
                index,
                "[[files]]\nfile = \"{path}\"\nhash = \"{hash}\"\nmetafile = true\n"
            )
            .unwrap();
        }
        index
    }

    pub fn toml(&self) -> String {
        let hash = FileHash::sha256(self.index().as_bytes()).value;
        let Self {
            version,
            minecraft,
            loader,
            ..
        } = self;
        format!(
            r#"
name = "Test"
version = "{version}"

[index]
file = "index.toml"
hash-format = "sha256"
hash = "{hash}"

[versions]
minecraft = "{minecraft}"
{loader}
"#
        )
    }
}

pub fn required(name: &str, filename: &str) -> String {
    format!("name = \"{name}\"\nfilename = \"{filename}\"\n")
}

pub fn optional(name: &str, filename: &str, default: bool) -> String {
    format!(
        "{}[option]\noptional = true\ndefault = {default}\ndescription = \"About {name}\"\n",
        required(name, filename)
    )
}

impl FakeHost {
    /// With the settings of a pack at [`PACK_URL`] in the instance.
    pub fn with_instance() -> Self {
        let host = Self::default();
        host.put_in_instance(
            SETTINGS,
            format!("pack_path = \"{PACK_URL}\"\nupdate_on_launch = true"),
        );
        host
    }

    /// Put the pack at [`PACK_URL`] in place of the one that is there.
    pub fn publish(&self, pack: &FakePack) {
        self.put_on_web(PACK_URL, pack.toml());
        self.put_on_web("https://a.b/index.toml", pack.index());
        for (path, metafile) in &pack.files {
            self.put_on_web(&format!("https://a.b/{path}"), metafile);
        }
    }

    /// What the installer does at the end: write into the record the pack it installed.
    pub fn finish(&self, pack_path: &str) {
        let location = PackLocation::from_pack_path(pack_path);
        let pack = PackwizPack::read(self, &location).unwrap();

        let mut record = self.record();
        record["packFileHash"] = serde_json::to_value(pack.hash).unwrap();
        self.put_in_instance(RECORD, record.to_string());
    }

    pub fn record(&self) -> serde_json::Value {
        serde_json::from_slice(&get(&self.files, RECORD).unwrap()).unwrap()
    }

    fn answer(&self, url: &str) -> Result<HttpResponseDto> {
        let times = {
            let mut requests = self.requests.borrow_mut();
            requests.push(url.to_owned());
            requests.iter().filter(|&sent| sent == url).count()
        };
        if let Some(error) = (self.fails)(url, times) {
            return Err(error);
        }

        let (status, body) = match get(&self.web, url) {
            Ok(body) => (200, body),
            Err(_) => (404, b"Not found".to_vec()),
        };
        Ok(HttpResponseDto {
            status,
            headers: HashMap::new(),
            body,
        })
    }

    pub fn put_on_web(&self, url: &str, body: impl AsRef<[u8]>) {
        put(&self.web, url, body);
    }

    pub fn put_on_disk(&self, path: &str, bytes: impl AsRef<[u8]>) {
        put(&self.disk, path, bytes);
    }

    pub fn put_in_instance(&self, path: &str, bytes: impl AsRef<[u8]>) {
        put(&self.files, path, bytes);
    }

    /// The record of the pack at [`PACK_URL`] with these files.
    pub fn record_pack(&self, files: &str) {
        self.put_in_instance(RECORD, format!(r#"{{"cachedFiles": {files}}}"#));
        self.finish(PACK_URL);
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
        manual_downloads: Vec::new(),
    })
}

pub fn network_error() -> Error {
    host_error(HostError::Http {
        message: "the connection broke".to_owned(),
        error: HttpErrorDto::Network {
            reason: "broken".to_owned(),
        },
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

    fn http_get(&self, url: &str) -> Result<HttpResponseDto> {
        self.answer(url)
    }

    fn http_get_many(&self, urls: &[String]) -> Result<Vec<Result<HttpResponseDto>>> {
        assert!((1..=1000).contains(&urls.len()));
        Ok(urls.iter().map(|url| self.answer(url)).collect())
    }

    fn read_cache(&self, name: &str) -> Option<Vec<u8>> {
        get(&self.cache, name).ok()
    }

    fn write_cache(&self, name: &str, bytes: &[u8]) -> Result<()> {
        put(&self.cache, name, bytes);
        Ok(())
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
