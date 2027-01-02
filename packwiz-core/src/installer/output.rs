//! What the answer of `packwiz-installer` means. All it has to tell of a failure is what it
//! printed: names and steps on stdout, the stack traces of the errors on stderr.

use std::borrow::Cow;

use aether_core_plugin_api::v0::OutputDto;

use crate::Result;

/// The launcher shows the message in a notification, and shows a line break as `\n`.
const MESSAGE_LIMIT: usize = 600;

/// As much of each stream as is worth keeping in the log.
const LOG_LIMIT: usize = 16 * 1024;

/// To the host a non-zero exit is an answer like any other, so a failed installer has to be told
/// from it here.
pub fn succeeded(output: &OutputDto) -> Result<()> {
    if output.success() {
        return Ok(());
    }

    let message = match (output.exit_code, reason(output)) {
        (Some(_), Some(reason)) => format!("packwiz-installer: {reason}"),
        // As when somebody ended it: the last line at least tells how far it got.
        (Some(code), None) => match last_line(&text(&output.stdout)) {
            Some(line) => format!("packwiz-installer exited with code {code} after \"{line}\""),
            None => format!("packwiz-installer exited with code {code}"),
        },
        (None, _) => "packwiz-installer was killed".to_owned(),
    };
    Err(cut(&message, MESSAGE_LIMIT).into_owned().into())
}

/// What the installer printed, for the log.
pub fn printed(output: &OutputDto) -> String {
    format!(
        "{}\n{}",
        cut(text(&output.stdout).trim(), LOG_LIMIT),
        cut(text(&output.stderr).trim(), LOG_LIMIT)
    )
}

/// The files of CurseForge that the installer says only the user can download: their ids and the
/// pages to download them from.
pub fn curseforge_pages(output: &OutputDto) -> Vec<(u64, String)> {
    text(&output.stderr)
        .lines()
        .filter_map(|line| {
            let (url, _) = line
                .strip_prefix("Please go to ")?
                .split_once(" and save this file to ")?;
            let (_, id) = url.rsplit_once("/files/")?;
            Some((id.parse().ok()?, url.to_owned()))
        })
        .collect()
}

/// In one line: what failed, and why.
fn reason(output: &OutputDto) -> Option<String> {
    let stdout = text(&output.stdout);
    let stderr = text(&output.stderr);

    let what = fatal_step(&stdout).or_else(|| failed_files(&stdout));
    let why = Some(causes(&stderr).join("; ")).filter(|why| !why.is_empty());

    match (what, why) {
        (Some(what), Some(why)) => Some(format!("{what}: {why}")),
        (what, why) => what.or(why),
    }
}

fn last_line(stdout: &str) -> Option<&str> {
    stdout.lines().map(str::trim).rfind(|line| !line.is_empty())
}

fn fatal_step(stdout: &str) -> Option<String> {
    let (_, step) = stdout
        .lines()
        .filter_map(|line| line.split_once("[FATAL] "))
        .next_back()?;
    Some(step.trim_end_matches([':', ' ']).to_owned())
}

/// The names come in one line, each with `: ` after it, as their errors go to the other stream.
fn failed_files(stdout: &str) -> Option<String> {
    let (_, names) = stdout.split_once("the following errors were encountered:")?;
    let names = names
        .split("Update cancelled by user!")
        .next()?
        .trim()
        .trim_end_matches(':')
        .replace(": ", ", ");

    Some(format!("failed to download {names}"))
}

/// The messages of the exceptions, without their classes and stack frames.
fn causes(stderr: &str) -> Vec<&str> {
    let mut causes = Vec::new();

    for line in stderr.lines() {
        if line.trim().is_empty() || line.starts_with(char::is_whitespace) {
            continue;
        }
        let line = line.strip_prefix("Caused by: ").unwrap_or(line).trim();
        let cause = match line.split_once(": ") {
            Some((class, message)) if class.contains('.') && !class.contains(' ') => message,
            _ => line,
        };
        // Files that fail together fail for the same reason.
        if !causes.contains(&cause) {
            causes.push(cause);
        }
    }

    causes
}

/// The command asks Java for UTF-8.
fn text(stream: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(stream)
}

fn cut(text: &str, limit: usize) -> Cow<'_, str> {
    if text.len() <= limit {
        return text.into();
    }
    format!("{}…", &text[..text.floor_char_boundary(limit)]).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::{MANUAL_STDERR, exit};

    fn output_of(stdout: &str, stderr: &str) -> OutputDto {
        OutputDto {
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            ..exit(1)
        }
    }

    fn message(output: &OutputDto) -> String {
        succeeded(output).unwrap_err().to_string()
    }

    // The outputs are of packwiz-installer v0.5.14, with fewer stack frames.

    #[test]
    fn should_name_the_files_that_failed_and_why() {
        let output = output_of(
            "Loading pack file...\n\
             Failed to download modpack, the following errors were encountered:\n\
             Lib: Some Map: Update cancelled by user!\n",
            "java.lang.Exception: Hash invalid!\n\
             \tat link.infra.packwiz.installer.DownloadTask.download(DownloadTask.kt:254)\n\
             link.infra.packwiz.installer.request.RequestException$Internal$HTTP$RequestFailed: HTTP request failed\n\
             \tat link.infra.packwiz.installer.target.path.HttpUrlPath.source(HttpUrlPath.kt:38)\n\
             Caused by: java.net.UnknownHostException: a.b\n\
             \t... 9 more\n",
        );

        assert_eq!(
            message(&output),
            "packwiz-installer: failed to download Lib, Some Map: Hash invalid!; HTTP request \
             failed; a.b"
        );
    }

    #[test]
    fn should_name_the_step_that_failed() {
        let output = output_of(
            "Loading pack file...\n[FATAL] Failed to download pack.toml: \n",
            "java.net.SocketTimeoutException: timeout\n\tat okio.a(b.kt:1)\n",
        );
        assert_eq!(
            message(&output),
            "packwiz-installer: Failed to download pack.toml: timeout"
        );

        let output = output_of("[FATAL] Your index file hash is invalid!\n", "");
        assert_eq!(
            message(&output),
            "packwiz-installer: Your index file hash is invalid!"
        );
    }

    #[test]
    fn should_say_what_is_known_of_any_other_failure() {
        assert!(succeeded(&exit(0)).is_ok());
        assert_eq!(message(&exit(1)), "packwiz-installer exited with code 1");
        assert_eq!(
            message(&output_of("out\n\n", " \n")),
            "packwiz-installer exited with code 1 after \"out\""
        );
        assert_eq!(
            message(&output_of("out", "Error: Could not create the JVM.\n")),
            "packwiz-installer: Error: Could not create the JVM."
        );
        assert_eq!(
            message(&OutputDto {
                exit_code: None,
                ..exit(0)
            }),
            "packwiz-installer was killed"
        );

        let long = message(&output_of("", &"ж".repeat(MESSAGE_LIMIT)));
        assert!(long.len() <= MESSAGE_LIMIT + '…'.len_utf8());
        assert!(long.ends_with("ж…"), "{long}");
    }

    #[test]
    fn should_find_the_files_only_the_user_can_download() {
        let page = |file: &str| format!("https://www.curseforge.com/minecraft/{file}");

        assert_eq!(
            curseforge_pages(&output_of("", MANUAL_STDERR)),
            [
                (42, page("mc-mods/map/files/42")),
                (43, page("shaders/light/files/43"))
            ]
        );
        assert!(curseforge_pages(&output_of("", "java.lang.Exception: Hash invalid!")).is_empty());
    }
}
