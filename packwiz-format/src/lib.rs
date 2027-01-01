//! The files the plugin reads and writes. The plugin itself links only for wasm, inside the
//! launcher; what needs no host function is here, where `cargo test` can run it.

mod installed;
mod pack;
mod settings;

pub use installed::*;
pub use pack::*;
pub use settings::*;
