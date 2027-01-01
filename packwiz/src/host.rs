//! The host functions the plugin wraps. The rest are called through `pdk::host` as they are.

use std::collections::HashMap;

use aether_core_plugin_pdk::{self as pdk, api::v0::HttpRequestDto};

pub use aether_core_plugin_pdk::api::v0::LogLevelDto as LogLevel;

/// Log through the host. A failed log is dropped: there is nowhere else to report it.
pub fn log(level: LogLevel, message: impl Into<String>) {
    let _ = pdk::host::log(level, message);
}

/// GET `url` through the host's `http_get` and return the response body.
///
/// The host answers any HTTP status with a response, so a non-2xx status is turned into an
/// error here: a 404 page must never be parsed as a pack.
pub fn http_get_bytes(url: &str) -> crate::Result<Vec<u8>> {
    let response = pdk::host::http_get(HttpRequestDto {
        url: url.to_owned(),
        headers: HashMap::new(),
    })?;

    if !(200..300).contains(&response.status) {
        return Err(format!("{url} responded with HTTP {}", response.status).into());
    }

    Ok(response.body)
}
