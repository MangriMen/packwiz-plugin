//! Reading many files of a pack.

use aether_core_plugin_api::v0::{HostError, HttpErrorDto};

use crate::{Error, Result, ResultExt, host::Host};

use super::{FileHash, IndexFile, PackLocation, location::successful};

/// The most requests the host takes in one call.
const REQUESTS: usize = 1000;

/// A pack has hundreds of files, and on a bad connection some of them always fail.
const ROUNDS: usize = 5;

/// A round in which more files than this were asked for and none came says that the connection is
/// gone, and the next one could take minutes to say the same.
const FEW: usize = 8;

/// The contents of `files`, in the same order, each checked against its hash.
///
/// What is downloaded is kept in the plugin's cache: the next version of a pack has most of the
/// files of this one, and an update reads what was read to ask the user about it.
pub fn fetch(
    host: &dyn Host,
    location: &PackLocation,
    files: &[&IndexFile],
) -> Result<Vec<Vec<u8>>> {
    match location {
        PackLocation::Url(_) => download(host, location, files),
        PackLocation::File(_) => files
            .iter()
            .map(|file| {
                let bytes = location.beside(&file.path).read(host)?;
                checked(file, bytes)
            })
            .collect(),
    }
}

fn download(
    host: &dyn Host,
    location: &PackLocation,
    files: &[&IndexFile],
) -> Result<Vec<Vec<u8>>> {
    let mut contents: Vec<Option<Vec<u8>>> = files
        .iter()
        .map(|file| from_cache(host, &file.hash))
        .collect();

    for round in 1.. {
        let missing: Vec<usize> = (0..files.len())
            .filter(|&i| contents[i].is_none())
            .collect();
        let mut failed = 0;
        let mut last_error = None;

        for some in missing.chunks(REQUESTS) {
            let urls: Vec<String> = some
                .iter()
                .map(|&i| location.beside(&files[i].path).as_str().to_owned())
                .collect();

            for ((&i, url), answer) in some.iter().zip(&urls).zip(host.http_get_many(&urls)?) {
                let bytes = answer
                    .context(format!("Failed to download {url}"))
                    .and_then(|answer| successful(url, answer))
                    .and_then(|bytes| checked(files[i], bytes));

                match bytes {
                    Ok(bytes) => {
                        to_cache(host, &files[i].hash, &bytes);
                        contents[i] = Some(bytes);
                    }
                    Err(e) => {
                        failed += 1;
                        // One that will not go away by itself is the one to report.
                        if last_error.as_ref().is_none_or(may_pass) {
                            last_error = Some(e);
                        }
                    }
                }
            }
        }

        // All the files of the round are in the cache by now, for the next attempt of the user.
        let Some(error) = last_error else { break };
        let is_connection_gone = failed == missing.len() && failed > FEW;
        if round == ROUNDS || is_connection_gone || !may_pass(&error) {
            return Err(error);
        }
    }

    Ok(contents.into_iter().flatten().collect())
}

/// Whether the same request may succeed when it is sent again.
fn may_pass(Error(failure): &Error) -> bool {
    matches!(
        failure.host,
        Some(HostError::Http {
            // The size limit is for all the answers of a call together.
            error: HttpErrorDto::Network { .. } | HttpErrorDto::ResponseTooLarge { .. },
            ..
        })
    )
}

fn checked(file: &IndexFile, bytes: Vec<u8>) -> Result<Vec<u8>> {
    if file.hash.admits(&bytes) {
        Ok(bytes)
    } else {
        Err(format!(
            "{} does not match the index of the pack. The pack may have changed just now: try \
             again in a few minutes.",
            file.path
        )
        .into())
    }
}

fn from_cache(host: &dyn Host, hash: &FileHash) -> Option<Vec<u8>> {
    // A write cut short leaves a part of the file.
    host.read_cache(&hash.file_name()?)
        .filter(|bytes| hash.admits(bytes))
}

fn to_cache(host: &dyn Host, hash: &FileHash, bytes: &[u8]) {
    if let Some(name) = hash.file_name()
        && let Err(e) = host.write_cache(&name, bytes)
    {
        host.warn(&format!("Failed to keep a file of the pack: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::{FakeHost, network_error};

    const PACK: &str = "https://a.b/pack.toml";

    fn file(path: &str) -> IndexFile {
        IndexFile {
            path: path.to_owned(),
            hash: FileHash::sha256(path.as_bytes()),
            is_metafile: true,
            alias: None,
        }
    }

    /// A pack on the web whose files hold their own paths.
    fn pack(count: usize) -> (FakeHost, Vec<IndexFile>) {
        let host = FakeHost::default();
        let files: Vec<_> = (0..count).map(|i| file(&format!("mods/{i}"))).collect();
        for file in &files {
            host.put_on_web(&format!("https://a.b/{}", file.path), &file.path);
        }
        (host, files)
    }

    fn fetch_all(host: &FakeHost, files: &[IndexFile]) -> Result<Vec<Vec<u8>>> {
        let location = PackLocation::from_pack_path(PACK);
        fetch(host, &location, &files.iter().collect::<Vec<_>>())
    }

    #[test]
    fn should_download_each_file_once() {
        let (host, files) = pack(REQUESTS + 2);

        let contents = fetch_all(&host, &files).unwrap();
        assert_eq!(contents[REQUESTS + 1], b"mods/1001");
        assert_eq!(host.requests.take().len(), REQUESTS + 2);

        assert_eq!(fetch_all(&host, &files).unwrap(), contents);
        assert!(host.requests.take().is_empty());
    }

    #[test]
    fn should_download_again_what_the_cache_has_only_a_part_of() {
        let (host, files) = pack(1);
        let name = files[0].hash.file_name().unwrap();
        host.write_cache(&name, b"mod").unwrap();

        assert_eq!(fetch_all(&host, &files).unwrap(), [b"mods/0"]);
        assert_eq!(host.read_cache(&name).unwrap(), b"mods/0");
    }

    #[test]
    fn should_ask_again_only_for_what_failed() {
        let (mut host, files) = pack(3);
        host.fails = Box::new(|url, times| (url.ends_with("/1") && times < 3).then(network_error));

        assert_eq!(fetch_all(&host, &files).unwrap().len(), 3);

        let requests = host.requests.take();
        assert_eq!(requests.len(), 5);
        assert_eq!(requests[3..], ["https://a.b/mods/1"; 2]);
    }

    #[test]
    fn should_give_up_and_keep_what_it_got() {
        let (mut host, files) = pack(3);
        host.fails = Box::new(|url, _| url.ends_with("/1").then(network_error));

        let error = fetch_all(&host, &files).unwrap_err().to_string();

        assert!(
            error.starts_with("Failed to download https://a.b/mods/1: "),
            "{error}"
        );
        assert_eq!(host.requests.take().len(), 2 + ROUNDS);
        assert_eq!(host.cache.borrow().len(), 2);
    }

    #[test]
    fn should_not_wait_for_a_connection_that_is_gone() {
        let (mut host, files) = pack(FEW + 1);
        host.fails = Box::new(|_, _| Some(network_error()));

        assert!(fetch_all(&host, &files).is_err());
        assert_eq!(host.requests.take().len(), FEW + 1);
    }

    #[test]
    fn should_not_ask_again_for_what_will_fail_again() {
        // The error that stays is told before the one that may pass.
        let (mut host, mut files) = pack(3);
        files[1] = file("mods/gone");
        host.fails = Box::new(|url, _| (!url.ends_with("gone")).then(network_error));
        let error = fetch_all(&host, &files).unwrap_err().to_string();
        assert!(error.ends_with("HTTP 404"), "{error}");
        assert_eq!(host.requests.take().len(), 3);

        let (host, files) = pack(1);
        host.put_on_web("https://a.b/mods/0", "another version");
        let error = fetch_all(&host, &files).unwrap_err().to_string();
        assert!(error.contains("does not match the index"), "{error}");
        assert!(host.cache.borrow().is_empty());
    }

    #[test]
    fn should_read_a_pack_on_the_disk_from_there() {
        let host = FakeHost::default();
        host.put_on_disk("/mnt/d/mods/0", "mods/0");
        let location = PackLocation::from_pack_path("/mnt/d/pack.toml");

        let contents = fetch(&host, &location, &[&file("mods/0")]).unwrap();

        assert_eq!(contents, [b"mods/0"]);
        assert!(host.cache.borrow().is_empty());
        assert!(fetch(&host, &location, &[&file("mods/1")]).is_err());
    }
}
