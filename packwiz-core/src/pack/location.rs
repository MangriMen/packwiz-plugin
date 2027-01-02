//! Where the files of a pack are read from.

use aether_core_plugin_api::v0::{HttpResponseDto, ImportSourceDto};

use crate::{Result, ResultExt, host::Host};

/// Where a file of the pack is: on the web, or in a folder the user granted the plugin.
#[derive(Debug, PartialEq, Eq)]
pub enum PackLocation {
    Url(String),
    /// The plugin-side path.
    File(String),
}

impl PackLocation {
    /// From the `pack_path` of the settings, which is [`PackLocation::as_str`] of the import.
    pub fn from_pack_path(path: &str) -> Self {
        // A URL the user typed is kept as typed, `HTTPS://` too.
        let is_url = path.split_once("://").is_some_and(|(scheme, _)| {
            ["http", "https"]
                .iter()
                .any(|known| scheme.eq_ignore_ascii_case(known))
        });

        if is_url {
            Self::Url(path.to_owned())
        } else {
            Self::File(path.to_owned())
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Url(location) | Self::File(location) => location,
        }
    }

    /// The file at `relative_path` from the folder this one is in.
    pub fn beside(&self, relative_path: &str) -> Self {
        let in_folder_of = |path: &str, relative_path: &str| {
            let folder = path.rsplit_once('/').map_or(".", |(folder, _)| folder);
            format!("{folder}/{relative_path}")
        };

        match self {
            Self::Url(url) => {
                // The query belongs to this file, not to its folder, and may have a `/` in it.
                let url = url.split_once('?').map_or(url.as_str(), |(url, _)| url);
                // The name of a file may have what means something else in a URL.
                let relative_path = relative_path
                    .replace('%', "%25")
                    .replace('?', "%3F")
                    .replace('#', "%23");
                Self::Url(in_folder_of(url, &relative_path))
            }
            Self::File(path) => Self::File(in_folder_of(path, relative_path)),
        }
    }

    pub fn read(&self, host: &dyn Host) -> Result<Vec<u8>> {
        match self {
            Self::Url(url) => host
                .http_get(url)
                .context(format!("Failed to download {url}"))
                .and_then(|answer| successful(url, answer)),
            Self::File(path) => host
                .read_granted_file(path)
                .context(format!("Failed to read {path}")),
        }
    }
}

/// The body of an answer from `url`. A 404 page must never be parsed as a file of the pack.
pub fn successful(url: &str, response: HttpResponseDto) -> Result<Vec<u8>> {
    let HttpResponseDto { status, body, .. } = response;
    if (200..300).contains(&status) {
        Ok(body)
    } else {
        Err(format!("Failed to download {url}: it responded with HTTP {status}").into())
    }
}

impl From<&ImportSourceDto> for PackLocation {
    fn from(source: &ImportSourceDto) -> Self {
        match source {
            ImportSourceDto::Url { url } => Self::Url(url.clone()),
            // The launcher asks for the folder of the pack, and a path may also be typed.
            ImportSourceDto::File { path } if !path.ends_with(".toml") => {
                Self::File(format!("{}/pack.toml", path.trim_end_matches('/')))
            }
            ImportSourceDto::File { path } => Self::File(path.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::FakeHost;

    #[test]
    fn should_find_the_file_beside_the_pack() {
        for (pack, beside) in [
            ("https://a.b/c/pack.toml", "https://a.b/c/mods/x.pw.toml"),
            (
                "https://a.b/c/pack.toml?token=d/e",
                "https://a.b/c/mods/x.pw.toml",
            ),
            (
                "/mnt/d/Мой пак?/pack.toml",
                "/mnt/d/Мой пак?/mods/x.pw.toml",
            ),
            ("pack.toml", "./mods/x.pw.toml"),
        ] {
            let location = PackLocation::from_pack_path(pack);

            assert_eq!(location.as_str(), pack);
            assert_eq!(location.beside("mods/x.pw.toml").as_str(), beside);
        }
    }

    #[test]
    fn should_keep_a_file_name_whole_in_a_url() {
        let beside = |pack: &str| {
            let location = PackLocation::from_pack_path(pack).beside("mods/50% #1?.toml");
            location.as_str().to_owned()
        };

        assert_eq!(
            beside("https://a.b/pack.toml"),
            "https://a.b/mods/50%25 %231%3F.toml"
        );
        assert_eq!(beside("/mnt/d/pack.toml"), "/mnt/d/mods/50% #1?.toml");
    }

    #[test]
    fn should_read_a_url_from_the_web_and_a_path_from_the_disk() {
        let host = FakeHost::default();
        host.put_on_web("https://a.b/pack.toml", "web");
        host.put_on_web("HTTPS://a.b/pack.toml", "web");
        host.put_on_disk("/mnt/d/pack.toml", "disk");
        let read = |path: &str| PackLocation::from_pack_path(path).read(&host);

        assert_eq!(read("https://a.b/pack.toml").unwrap(), b"web");
        assert_eq!(read("HTTPS://a.b/pack.toml").unwrap(), b"web");
        assert_eq!(read("/mnt/d/pack.toml").unwrap(), b"disk");
        assert!(read("/mnt/d/other.toml").is_err());
    }

    #[test]
    fn should_find_the_pack_in_a_picked_folder() {
        for picked in ["/mnt/d/пак", "/mnt/d/пак/", "/mnt/d/пак/pack.toml"] {
            let source = ImportSourceDto::File {
                path: picked.to_owned(),
            };
            assert_eq!(PackLocation::from(&source).as_str(), "/mnt/d/пак/pack.toml");
        }
    }

    #[test]
    fn should_not_take_an_error_page_for_the_file() {
        let error = PackLocation::from_pack_path("https://a.b/pack.toml")
            .read(&FakeHost::default())
            .unwrap_err();

        assert_eq!(
            error.to_string(),
            "Failed to download https://a.b/pack.toml: it responded with HTTP 404"
        );
    }
}
