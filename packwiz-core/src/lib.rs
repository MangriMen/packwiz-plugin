//! What the plugin does, without the launcher: it is reached through the [`Host`] port. The
//! plugin crate links only for wasm, inside the launcher; everything here runs under
//! `cargo test`.

mod disabled;
mod error;
mod host;
mod import;
mod installed;
mod installer;
mod location;
mod pack;
mod parse;
mod settings;
mod update;

#[cfg(test)]
mod fake_host;

use error::ResultExt;

pub use error::{Error, Result};
pub use host::{Content, Host, LogLevel};
pub use import::import;
pub use update::{update, update_before_launch};
