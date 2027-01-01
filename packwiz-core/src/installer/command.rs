//! `packwiz-installer`, the program that downloads the pack's files: its jars, the command that
//! runs it and what its answer means.

use aether_core_plugin_api::v0::{CommandDto, OutputDto};

use crate::{
    Result, ResultExt,
    host::{Host, LogLevel},
};

const JAVA_VERSION: u32 = 8;

/// A jar the plugin runs, pinned to a release and to its digest.
///
/// The host downloads it and refuses anything whose sha256 differs, so a changed or replaced
/// release asset never gets to run. A new release is taken on purpose: download it, check it,
/// and update the URL and the digest together.
struct Jar {
    name: &'static str,
    url: &'static str,
    sha256: &'static str,
}

const INSTALLER: Jar = Jar {
    name: "packwiz-installer",
    url: "https://github.com/packwiz/packwiz-installer/releases/download/v0.5.14/packwiz-installer.jar",
    sha256: "c9f646908d340d84773948a9a7d98bc1dae250d35e1016dc6e2b8459760b5598",
};

const BOOTSTRAP: Jar = Jar {
    name: "packwiz-installer-bootstrap",
    url: "https://github.com/packwiz/packwiz-installer-bootstrap/releases/download/v0.0.3/packwiz-installer-bootstrap.jar",
    sha256: "a8fbb24dc604278e97f4688e82d3d91a318b98efc08d5dbfcbcbcab6443d116c",
};

/// Have the host fetch the jar into the plugin's `/cache` (a no-op when it is already there) and
/// return its path. The body never passes through the plugin's memory.
fn ensure_jar(host: &dyn Host, jar: &Jar) -> Result<String> {
    host.log(
        LogLevel::Debug,
        &format!("Ensure redistributable {} ({})", jar.name, jar.url),
    );

    host.download_to_cache(jar.url, jar.sha256)
        .context(format!("Failed to download redistributable {}", jar.name))
}

/// The command that installs or updates the pack at `pack_path` in the instance, with the jars
/// and the Java it needs in place.
///
/// The host translates the paths that start with `#` into its own. The installer's jar is named
/// with `--bootstrap-main-jar`, or the bootstrap would look for it in the working directory,
/// which is the instance.
pub fn command(host: &dyn Host, instance_id: &str, pack_path: &str) -> Result<CommandDto> {
    let installer = ensure_jar(host, &INSTALLER)?;
    let bootstrap = ensure_jar(host, &BOOTSTRAP)?;

    host.log(LogLevel::Debug, &format!("Looking for Java {JAVA_VERSION}"));
    let java = host
        .get_java(JAVA_VERSION)
        .or_else(|_| host.install_java(JAVA_VERSION))?;
    host.log(LogLevel::Debug, &format!("Java path: {java}"));

    let instance_dir = host.instance_dir(instance_id)?;

    Ok(CommandDto {
        program: java,
        args: vec![
            "-jar".to_owned(),
            format!("#{bootstrap}"),
            "--bootstrap-no-update".to_owned(),
            "--bootstrap-main-jar".to_owned(),
            format!("#{installer}"),
            pack_path.to_owned(),
        ],
        current_dir: Some(format!("#{instance_dir}")),
    })
}

/// The host answers a non-zero exit like any other: the installer failed when it did not exit
/// with 0, and what it printed says why.
pub fn succeeded(host: &dyn Host, output: &OutputDto) -> Result<()> {
    if output.success() {
        return Ok(());
    }

    let exit = match output.exit_code {
        Some(code) => format!("exited with code {code}"),
        None => "was killed".to_owned(),
    };

    // packwiz-installer reports some failures on stdout; stderr is preferred when it has any.
    let (stream, truncated) = if output.stderr.iter().any(|b| !b.is_ascii_whitespace()) {
        (&output.stderr, output.stderr_truncated)
    } else {
        (&output.stdout, output.stdout_truncated)
    };
    let text = String::from_utf8_lossy(stream);
    let text = text.trim();

    let message = match (text.is_empty(), truncated) {
        (true, _) => format!("packwiz-installer {exit}"),
        (false, false) => format!("packwiz-installer {exit}: {text}"),
        (false, true) => format!("packwiz-installer {exit}: {text} (output cut short)"),
    };

    host.log(LogLevel::Error, &message);
    Err(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::fake::{FakeHost, INSTANCE, exit};

    #[test]
    fn should_run_the_cached_jars_in_the_instance() {
        let command = command(&FakeHost::default(), INSTANCE, "https://a.b/pack.toml").unwrap();

        assert_eq!(command.program, "/java/8");
        assert_eq!(
            command.args,
            [
                "-jar",
                &format!("#/cache/{}", BOOTSTRAP.sha256),
                "--bootstrap-no-update",
                "--bootstrap-main-jar",
                &format!("#/cache/{}", INSTALLER.sha256),
                "https://a.b/pack.toml",
            ]
        );
        assert_eq!(command.current_dir.as_deref(), Some("#/instances/one"));
    }

    #[test]
    fn should_install_java_when_the_launcher_has_none() {
        let host = FakeHost {
            has_java: false,
            ..FakeHost::default()
        };

        let command = command(&host, INSTANCE, "pack.toml").unwrap();

        assert_eq!(command.program, "/installed-java/8");
    }

    #[test]
    fn should_say_why_the_installer_failed() {
        let message = |output: OutputDto| {
            succeeded(&FakeHost::default(), &output)
                .unwrap_err()
                .to_string()
        };

        assert!(succeeded(&FakeHost::default(), &exit(0)).is_ok());
        assert_eq!(message(exit(1)), "packwiz-installer exited with code 1");
        assert_eq!(
            message(OutputDto {
                exit_code: None,
                ..exit(0)
            }),
            "packwiz-installer was killed"
        );
        assert_eq!(
            message(OutputDto {
                stdout: b"out\n".to_vec(),
                stderr: b" \n".to_vec(),
                ..exit(1)
            }),
            "packwiz-installer exited with code 1: out"
        );
        assert_eq!(
            message(OutputDto {
                stdout: b"out".to_vec(),
                stderr: b"err".to_vec(),
                stderr_truncated: true,
                ..exit(1)
            }),
            "packwiz-installer exited with code 1: err (output cut short)"
        );
    }
}
