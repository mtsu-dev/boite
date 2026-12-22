//! The release of an agent that Boite installs itself, as the file of its provider says it.

use super::is_inside;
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
    pub fn runs_here(&self) -> bool {
        let here = match env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            other => other,
        };
        self.arch.as_ref().is_none_or(|arch| arch == here)
    }

    pub fn fault(&self) -> Option<(String, String)> {
        let publisher = self.latest.iter().flat_map(|latest| [&latest.version_url, &latest.manifest, &latest.url]);
        let mut addresses = publisher.chain([&self.url]);
        let sizes = || self.files.iter().map(|file| file.bytes).chain([self.archive_bytes]);
        let (field, expected) = match self {
            _ if !is_plain(&self.version) => ("version", "letters, digits, dots and dashes"),
            // What the publisher says is what the download is checked against.
            _ if !addresses.all(|address| address.starts_with("https://")) => ("url", "an https address"),
            _ if !is_digest(&self.sha256) => ("sha256", "64 hexadecimal digits"),
            _ if !sizes().all(|size| (1..1 << 40).contains(&size)) => ("files", "files with their sizes"),
            _ if self.files.is_empty() || !self.files.iter().all(|file| is_inside(&file.path)) => {
                ("files", "one or more paths inside the folder of the release")
            }
            _ => return None,
        };
        Some((format!("install.{field}"), expected.into()))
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
