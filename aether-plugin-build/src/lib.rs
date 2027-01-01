//! Builds a Rust plugin for the Aether launcher and puts together the package the launcher
//! installs. It is the whole of a plugin's `xtask`:
//!
//! ```no_run
//! fn main() -> aether_plugin_build::Result<()> {
//!     aether_plugin_build::run()
//! }
//! ```
//!
//! with `xtask = "run --package xtask --"` under `[alias]` in `.cargo/config.toml`.
//!
//! The plugin is the package of the workspace that has `[package.metadata.aether-plugin]`:
//!
//! ```toml
//! [package.metadata.aether-plugin]
//! name = "My plugin"                       # shown to the user
//! api_version = "^0.5.0"                   # the plugin API versions it works with
//! host_functions = ["log", "http_get"]     # every host function it calls
//! allowed_hosts = ["example.com"]          # optional: where it may connect to
//! memory_limit = 67108864                  # optional, in bytes
//! ```
//!
//! Its id is the name of the package; the version, the description, the authors and the license
//! are the package's too. `capabilities.json` and `icon.png` are taken from the folder of its
//! `Cargo.toml`, if they are there.
//!
//! The build fails when the plugin calls a host function that is not declared, which the launcher
//! would refuse to load, and when `capabilities.json` names a handler the plugin does not export,
//! which would fail when it is called. The rest the launcher checks when the plugin is installed.

mod manifest;
mod package;
mod wasm;
mod workspace;

use clap::{Args, Parser, Subcommand};

pub use anyhow::Result;

use workspace::Workspace;

#[derive(Parser)]
#[command(bin_name = "cargo xtask", about = "Builds and packages the plugin")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Build the wasm
    Build,
    /// Build, check the wasm and write the plugin's files to a folder
    Bundle(Options),
    /// Bundle and zip the files
    Package(Options),
    /// Delete what the release build of the plugin left
    Clean,
}

#[derive(Args)]
struct Options {
    /// Package the plugin under another id, to install it next to the original
    #[arg(long)]
    id: Option<String>,
}

/// Do what the command line asks for.
pub fn run() -> Result<()> {
    let cli = Cli::parse();
    let workspace = Workspace::read()?;

    match cli.command {
        Command::Build => println!("Plugin built: {}", workspace.build()?.display()),
        Command::Bundle(Options { id }) => println!(
            "Plugin bundled in {}",
            package::bundle(&workspace, id)?.display()
        ),
        Command::Package(Options { id }) => println!(
            "Plugin packaged in {}",
            package::package(&workspace, id)?.display()
        ),
        Command::Clean => {
            package::clean(&workspace)?;
            println!("Build artifacts are deleted");
        }
    }

    Ok(())
}
