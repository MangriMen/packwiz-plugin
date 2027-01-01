//! `packwiz-installer`, the program that downloads the pack's files: its jars, the command that
//! runs it and what its answer means.

use aether_core_plugin_pdk::{
    self as pdk,
    api::v0::{CommandDto, DownloadToCacheParamsDto, FileHashDto, OutputDto},
};

use crate::{
    ResultExt,
    host::{LogLevel, log},
};

const JAVA_VERSION: u32 = 8;

/// A jar the plugin runs, pinned to a release and to its digest.
///
/// The host downloads it with `download_to_cache` and refuses anything whose sha256 differs, so
/// a changed or replaced release asset never gets to run. A new release is taken on purpose:
/// download it, check it, and update the URL and the digest together.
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
fn ensure_jar(jar: &Jar) -> crate::Result<String> {
    log(
        LogLevel::Debug,
        format!("Ensure redistributable {} ({})", jar.name, jar.url),
    );

    let cached = pdk::host::download_to_cache(DownloadToCacheParamsDto {
        url: jar.url.to_owned(),
        hash: FileHashDto::sha256(jar.sha256),
    })
    .context(format!("Failed to download redistributable {}", jar.name))?;

    Ok(cached.path)
}

/// The command that installs or updates the pack at `pack_path` in the instance, with the jars
/// and the Java it needs in place.
///
/// The host translates the paths that start with `#` into its own. The installer's jar is named
/// with `--bootstrap-main-jar`, or the bootstrap would look for it in the working directory,
/// which is the instance.
pub fn command(instance_id: &str, pack_path: &str) -> crate::Result<CommandDto> {
    let installer = ensure_jar(&INSTALLER)?;
    let bootstrap = ensure_jar(&BOOTSTRAP)?;

    log(LogLevel::Debug, format!("Looking for Java {JAVA_VERSION}"));
    let java = pdk::host::get_java(JAVA_VERSION)
        .or_else(|_| pdk::host::install_java(JAVA_VERSION))?
        .path;
    log(LogLevel::Debug, format!("Java path: {java}"));

    let instance_dir = pdk::host::instance_get_dir(instance_id)?.path;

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

/// `run_command` answers a non-zero exit like any other: the installer failed when it did not
/// exit with 0, and what it printed says why.
pub fn succeeded(output: &OutputDto) -> crate::Result<()> {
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

    log(LogLevel::Error, message.clone());
    Err(message.into())
}
