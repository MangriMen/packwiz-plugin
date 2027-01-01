//! `cargo xtask`: builds the plugin and puts together the package the launcher installs.

mod host_functions;
mod manifest;
mod package;
mod workspace;

use anyhow::Result;
use clap::{Parser, Subcommand};

use workspace::Workspace;

#[derive(Parser)]
#[command(author, version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Build the wasm
    Build,
    /// Build, check the host functions and write the plugin's files to a folder
    Bundle,
    /// Bundle and zip the files
    Package,
    /// Delete what the release build of the plugin left
    Clean,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let workspace = Workspace::read()?;

    match cli.command {
        Command::Build => println!("Plugin built: {}", workspace.build()?.display()),
        Command::Bundle => println!(
            "Plugin bundled in {}",
            package::bundle(&workspace)?.display()
        ),
        Command::Package => println!(
            "Plugin packaged in {}",
            package::package(&workspace)?.display()
        ),
        Command::Clean => {
            workspace.clean()?;
            println!("Build artifacts are deleted");
        }
    }

    Ok(())
}
