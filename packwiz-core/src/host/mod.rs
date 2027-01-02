//! The port to the launcher.

#[cfg(test)]
pub mod fake;

use aether_core_plugin_api::v0::{CommandDto, NewInstanceDto, OutputDto};

use crate::Result;

pub use aether_core_plugin_api::v0::LogLevelDto as LogLevel;

/// Everything the plugin asks of the world outside it. The plugin crate implements it with the
/// launcher's host functions, the tests with a launcher of their own.
///
/// Instance files and contents are named by their paths from the folder of the instance.
pub trait Host {
    /// An error that is returned needs no message here: the launcher logs it.
    ///
    /// A message that could not be logged is dropped: there is nowhere else to report it.
    fn log(&self, level: LogLevel, message: &str);

    fn debug(&self, message: &str) {
        self.log(LogLevel::Debug, message);
    }

    fn info(&self, message: &str) {
        self.log(LogLevel::Info, message);
    }

    fn warn(&self, message: &str) {
        self.log(LogLevel::Warn, message);
    }

    fn error(&self, message: &str) {
        self.log(LogLevel::Error, message);
    }

    /// The id the launcher knows this plugin by.
    fn plugin_id(&self) -> Result<String>;

    fn http_get(&self, url: &str) -> Result<HttpAnswer>;

    /// The same for each of the URLs, side by side. At most 1000 of them.
    fn http_get_many(&self, urls: &[String]) -> Result<Vec<Result<HttpAnswer>>>;

    /// What was kept under the name, if it is still there.
    fn read_cache(&self, name: &str) -> Option<Vec<u8>>;

    /// Keep the bytes in the plugin's cache, for all instances. The user may empty it.
    fn write_cache(&self, name: &str, bytes: &[u8]) -> Result<()>;

    /// A file from a folder the user granted the plugin, by its plugin-side path.
    fn read_granted_file(&self, path: &str) -> Result<Vec<u8>>;

    /// Download the file into the plugin's cache, unless it is there, and return its plugin-side
    /// path. A file with another digest is refused.
    fn download_to_cache(&self, url: &str, sha256: &str) -> Result<String>;

    /// Create an instance and return its id.
    fn create_instance(&self, instance: NewInstanceDto) -> Result<String>;

    /// The plugin-side path of the instance.
    fn instance_dir(&self, instance_id: &str) -> Result<String>;

    /// The plugin-side path of this plugin's own folder in the instance.
    fn instance_plugin_dir(&self, instance_id: &str) -> Result<String>;

    fn read_instance_file(&self, instance_id: &str, path: &str) -> Result<Vec<u8>>;

    /// Also creates the folders on the way to the file.
    fn write_instance_file(&self, instance_id: &str, path: &str, bytes: Vec<u8>) -> Result<()>;

    fn list_contents(&self, instance_id: &str) -> Result<Vec<Content>>;

    fn enable_contents(&self, instance_id: &str, paths: Vec<String>) -> Result<()>;

    /// Paths that have no file are passed over.
    fn disable_contents(&self, instance_id: &str, paths: Vec<String>) -> Result<()>;

    /// The path of the Java of the major `version` the launcher has.
    fn get_java(&self, version: u32) -> Result<String>;

    /// Install the Java of the major `version` and return its path.
    fn install_java(&self, version: u32) -> Result<String>;

    /// Run the command and wait for it. Any exit code is an answer.
    fn run_command(&self, command: CommandDto) -> Result<OutputDto>;
}

/// Any status is an answer, a 404 too.
pub struct HttpAnswer {
    pub status: u16,
    pub body: Vec<u8>,
}

/// A mod or another content file of an instance.
pub struct Content {
    /// The same whether the file is enabled or not.
    pub path: String,
    pub disabled: bool,
}
