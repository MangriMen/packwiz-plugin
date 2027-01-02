use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The hash of a file, as the pack and the installer's record write it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHash {
    #[serde(rename = "type")]
    pub format: String,
    pub value: String,
}

impl FileHash {
    pub fn sha256(bytes: &[u8]) -> Self {
        Self {
            format: "sha256".to_owned(),
            value: format!("{:x}", Sha256::digest(bytes)),
        }
    }

    pub fn is(&self, other: &Self) -> bool {
        self.format == other.format && self.value.eq_ignore_ascii_case(&other.value)
    }

    /// Whether this may be the hash of `bytes`. Only sha256 is computed, the one packwiz writes for
    /// the files of a pack; another one is left for the installer to check.
    pub fn admits(&self, bytes: &[u8]) -> bool {
        self.format != "sha256" || self.is(&Self::sha256(bytes))
    }

    /// A name for a file with this hash, `None` when the hash does not tell it from every other
    /// file. The value comes from the pack, so it is a name only when it is nothing but a digest.
    pub fn file_name(&self) -> Option<String> {
        let is_digest =
            self.value.len() == 64 && self.value.bytes().all(|byte| byte.is_ascii_hexdigit());

        (self.format == "sha256" && is_digest).then(|| self.value.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_tell_a_file_by_its_sha256_only() {
        let hash = FileHash::sha256(b"lib");
        let upper = FileHash {
            value: hash.value.to_uppercase(),
            ..hash.clone()
        };
        assert!(upper.admits(b"lib"));
        assert!(!upper.admits(b"other"));
        assert_eq!(upper.file_name(), Some(hash.value.clone()));

        let other_format = FileHash {
            format: "sha1".to_owned(),
            ..hash
        };
        assert!(other_format.admits(b"other"));
        assert_eq!(other_format.file_name(), None);
    }

    #[test]
    fn should_make_no_file_name_of_what_is_no_digest() {
        for value in [
            "",
            "00",
            "../../../../../../../../../../../../../../../../../../../../a",
        ] {
            let hash = FileHash {
                format: "sha256".to_owned(),
                value: value.to_owned(),
            };
            assert_eq!(hash.file_name(), None, "{value}");
        }
    }
}
