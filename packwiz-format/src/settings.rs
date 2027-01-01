use serde::{Deserialize, Serialize};

/// This plugin's settings of an instance. Only the format is here: the file sits inside the
/// instance, which belongs to the host, so its bytes are read and written by host functions.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct PackwizSettings {
    pub pack_path: String,
    pub update_on_launch: bool,
}

impl PackwizSettings {
    pub fn from_toml(bytes: &[u8]) -> Result<Self, String> {
        toml::from_slice(bytes).map_err(|e| format!("Failed to parse packwiz.toml: {e}"))
    }

    pub fn to_toml(&self) -> Result<String, String> {
        toml::to_string(self).map_err(|e| format!("Failed to serialize packwiz.toml: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_back_what_it_wrote() {
        let settings = PackwizSettings {
            pack_path: r#"/mnt/d/Мои паки/"Пак" \ один/pack.toml"#.to_owned(),
            update_on_launch: true,
        };

        let toml = settings.to_toml().unwrap();

        assert_eq!(PackwizSettings::from_toml(toml.as_bytes()), Ok(settings));
    }

    #[test]
    fn should_refuse_broken_settings() {
        let missing = PackwizSettings::from_toml(b"pack_path = \"pack.toml\"").unwrap_err();
        assert!(
            missing.contains("missing field `update_on_launch`"),
            "{missing}"
        );

        assert!(PackwizSettings::from_toml(b"").is_err());
        assert!(PackwizSettings::from_toml(b"pack_path = ").is_err());
        assert!(PackwizSettings::from_toml(b"pack_path = \"\xff\"").is_err());
    }
}
