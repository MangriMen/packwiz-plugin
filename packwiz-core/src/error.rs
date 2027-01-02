use std::fmt;

use aether_core_plugin_api::v0::{ManualDownloadDto, PluginFailureDto};

/// What the launcher is told of a failure: a message, and the host's own error when one is
/// behind it. That one goes back unchanged, so a refused command or host reaches the user as
/// such.
#[derive(Debug)]
pub struct Error(pub PluginFailureDto);

pub type Result<T> = std::result::Result<T, Error>;

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self(PluginFailureDto {
            message,
            host: None,
            files_changed: false,
            manual_downloads: Vec::new(),
        })
    }
}

impl Error {
    /// The pack needs these files, and only the user can download them.
    pub fn manual_downloads(files: Vec<ManualDownloadDto>) -> Self {
        Self(PluginFailureDto {
            message: "Some files of the pack have to be downloaded by hand: their authors do not \
                      let programs do it"
                .to_owned(),
            host: None,
            files_changed: false,
            manual_downloads: files,
        })
    }

    /// The same error of an update that may have left the instance with files that cannot be
    /// played with the game it runs. The launcher does not start it until an update succeeds.
    pub fn with_files_changed(self) -> Self {
        Self(PluginFailureDto {
            files_changed: true,
            ..self.0
        })
    }
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.message)
    }
}

pub trait ResultExt<T> {
    /// The error, if any, with what the plugin was doing put in front of its message.
    fn context(self, context: impl fmt::Display) -> Result<T>;
}

impl<T> ResultExt<T> for Result<T> {
    fn context(self, context: impl fmt::Display) -> Result<T> {
        self.map_err(|Error(failure)| {
            Error(PluginFailureDto {
                message: format!("{context}: {}", failure.message),
                ..failure
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use aether_core_plugin_api::v0::HostError;

    use super::*;

    #[test]
    fn should_keep_the_host_error_under_a_context() {
        let host = HostError::NotFound {
            message: "no instance".to_owned(),
        };
        let result: Result<()> = Err(Error(PluginFailureDto {
            message: host.to_string(),
            host: Some(host.clone()),
            files_changed: false,
            manual_downloads: Vec::new(),
        }));

        let Error(failure) = result.context("reading").context("updating").unwrap_err();

        assert_eq!(failure.message, format!("updating: reading: {host}"));
        assert_eq!(failure.host, Some(host));
    }
}
