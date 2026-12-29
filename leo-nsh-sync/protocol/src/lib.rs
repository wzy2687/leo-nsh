//! File-level wire format shared by the server and clients. No Leo dependencies.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

pub const MAX_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_REQUEST: usize = MAX_BYTES * 4 / 3 + 16 * 1024;
pub const MAX_GROUP: usize = 64 * 1024 * 1024;
pub const MAX_MEMBERS: usize = 256;

pub fn hash(data: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(64);
    for byte in Sha256::digest(data) {
        write!(&mut s, "{byte:02x}").unwrap();
    }
    s
}

/// All paths on the wire are relative, slash separated and portable between
/// Windows and Unix. Reject aliases instead of silently rewriting a name.
pub fn path_key(path: &str) -> Result<String, &'static str> {
    if path.len() > 2048 {
        return Err("path too long");
    }
    for part in path.split('/') {
        let stem = part.split('.').next().unwrap().trim_end().to_ascii_uppercase();
        if part.is_empty()
            || part.len() > 255
            || part.ends_with([' ', '.'])
            || part.chars().any(|c| c.is_control() || "\\:*?\"<>|".contains(c))
            || part.eq_ignore_ascii_case(".git")
            || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONOUT$" | "CONIN$")
            || ["COM", "LPT"]
                .iter()
                .any(|p| stem.strip_prefix(p).is_some_and(|s| s.chars().count() == 1 && "123456789¹²³".contains(s)))
        {
            return Err("unsafe workspace path");
        }
    }
    Ok(path.nfc().collect::<String>().to_lowercase())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    pub workspace_id: Uuid,
    pub device_id: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Revision {
    /// First revision of this atomic group. Older and independent files omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<i64>,
    pub revision: i64,
    pub file_id: Uuid,
    pub path: String,
    /// None is a tombstone. An empty file has the digest of zero bytes.
    pub digest: Option<String>,
    pub size: u64,
    pub device_id: Uuid,
    pub request_id: Uuid,
    pub created_at: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub identity: Identity,
    pub files: Vec<Revision>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    pub request_id: Uuid,
    pub file_id: Uuid,
    pub path: String,
    pub expected: i64,
    pub digest: Option<String>,
    pub content: Option<String>,
    // Required even for deletion. Missing JSON fields never mean "delete".
    pub delete: bool,
}

impl Commit {
    pub fn new(file_id: Uuid, path: String, expected: i64, bytes: Option<&[u8]>) -> Self {
        Self {
            request_id: Uuid::new_v4(),
            file_id,
            path,
            expected,
            digest: bytes.map(hash),
            content: bytes.map(|b| STANDARD.encode(b)),
            delete: bytes.is_none(),
        }
    }

    pub fn verify(&self) -> Result<Option<Vec<u8>>, &'static str> {
        path_key(&self.path)?;
        if self.expected < 0 || self.request_id.is_nil() || self.file_id.is_nil() {
            return Err("invalid identifier or revision");
        }
        match (&self.content, &self.digest, self.delete) {
            (None, None, true) if self.expected > 0 => Ok(None),
            (Some(encoded), Some(digest), false) => {
                let data = STANDARD.decode(encoded).map_err(|_| "invalid base64")?;
                if data.len() > MAX_BYTES || hash(&data) != *digest {
                    return Err("size limit or hash mismatch");
                }
                Ok(Some(data))
            }
            _ => Err("invalid commit"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_names_only() {
        for path in [
            "",
            ".",
            "..",
            "a/../b",
            "./doc",
            "C:/dir",
            "/a",
            "a\\b",
            "a//b",
            "CON.txt",
            "a/.Git/x",
            "doc:stream",
            "notes. ",
            "COM1.leo",
            "dir/NUL",
            "dir/\n",
        ] {
            assert!(path_key(path).is_err(), "{path:?}");
        }
        assert_eq!(path_key("学习/E\u{301}.leo"), path_key("学习/é.LEO"));
    }
    #[test]
    fn deletion_is_explicit_and_distinct_from_empty() {
        let mut c = Commit::new(Uuid::new_v4(), "a".into(), 1, Some(b""));
        assert_eq!(c.verify(), Ok(Some(vec![])));
        c.digest = None;
        c.content = None;
        assert!(c.verify().is_err());
        c.delete = true;
        assert_eq!(c.verify(), Ok(None));
    }
}
