//! What the plugin does, without the launcher: it is reached through the [`Host`] port. The
//! plugin crate links only for wasm, inside the launcher; everything here runs under
//! `cargo test`.

mod error;
mod host;
mod import;
mod installer;
mod optional;
mod pack;
mod parse;
mod plugin_folder;
mod settings;
mod update;

use error::ResultExt;

pub use error::{Error, Result};
pub use host::{Content, Host, HttpAnswer, LogLevel};
pub use import::import;
pub use optional::list_optional_files;
pub use update::{update, update_before_launch};
