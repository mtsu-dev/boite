//! The release of an agent that Boite installs itself, as the file of its provider says it.

use serde::{Deserialize, Serialize};
use std::env;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Install {
    pub version: String,
    /// The only processor it runs on.
    pub arch: Option<String>,
    #[serde(default)]
    pub format: Format,
    pub url: String,
    pub sha256: String,
    /// The size of what is downloaded.
    pub archive_bytes: u64,
    pub files: Vec<InstallFile>,
    pub latest: Option<Publisher>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Zip,
    Tgz,
    /// Not an archive: the program itself.
    Binary,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InstallFile {
    pub path: String,
    pub bytes: u64,
}

/// Where the publisher says which release is the last, with `{version}` for it in the other addresses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Publisher {
    pub version_url: String,
    pub manifest: String,
    /// What this system is called there.
    pub platform: String,
    pub url: String,
}

impl Install {
    /// The one of this machine, as a file names it.
    pub fn processor() -> &'static str {
        match env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            other => other,
        }
    }

    /// Whether what is downloaded is the program itself.
    pub fn is_program(&self) -> bool {
        self.format == Format::Binary
    }
}

/// A version is the name of a folder, so it is one word that cannot lead anywhere else.
pub fn is_plain(version: &str) -> bool {
    version.len() <= 128
        && version.starts_with(|first: char| first.is_ascii_alphanumeric())
        && version.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
}

pub fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}
