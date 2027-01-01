use serde::{Deserialize, Serialize};

/// This plugin's settings of an instance. Only the format is here: the file sits inside the
/// instance, which belongs to the host, so its bytes are read and written by host functions.
#[derive(Debug, Serialize, Deserialize)]
pub struct PackwizSettings {
    pub pack_path: String,
    pub update_on_launch: bool,
}

impl PackwizSettings {
    pub fn from_toml(bytes: &[u8]) -> crate::Result<Self> {
        Ok(toml::from_slice(bytes)
            .map_err(|e| format!("Failed to parse pack settings as TOML. {e}"))?)
    }

    pub fn to_toml(&self) -> crate::Result<String> {
        Ok(toml::to_string(self).map_err(|_| "Failed to serialize pack as TOML")?)
    }
}
