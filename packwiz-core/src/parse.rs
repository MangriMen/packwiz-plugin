//! Parsing of the files the plugin reads. The error names the file and says what is wrong in it.

use serde::de::DeserializeOwned;

use crate::Result;

pub fn toml<T: DeserializeOwned>(name: &str, bytes: &[u8]) -> Result<T> {
    toml::from_slice(bytes).map_err(|e| format!("Failed to parse {name}: {e}").into())
}

pub fn json<T: DeserializeOwned>(name: &str, bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|e| format!("Failed to parse {name}: {e}").into())
}
