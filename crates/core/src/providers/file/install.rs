//! The release of an agent that Boite installs itself, as the file of its provider says it.

use serde::{Deserialize, Deserializer, Serialize};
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

#[derive(Deserialize)]
#[serde(untagged)]
enum Releases {
    One(Box<Install>),
    /// One for each processor.
    Each(Vec<Install>),
}

/// Without one for this machine it is the first, which says what it needs.
pub fn for_here<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Install>, D::Error> {
    Ok(Option::deserialize(from)?.and_then(|releases| match releases {
        Releases::One(install) => Some(*install),
        Releases::Each(all) => chosen(all, Install::processor()),
    }))
}

fn chosen(mut all: Vec<Install>, processor: &str) -> Option<Install> {
    let runs = |install: &Install| install.arch.as_deref().is_none_or(|arch| arch == processor);
    let at = all.iter().position(runs).unwrap_or(0);
    (at < all.len()).then(|| all.swap_remove(at))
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, from_str, from_value, json};

    #[test]
    fn a_machine_gets_the_release_of_its_processor() {
        let of = |arch: Option<&str>| {
            let release = json!({ "version": arch.unwrap_or("any"), "arch": arch, "url": "", "sha256": "",
                "archiveBytes": 1, "files": [] });
            from_value::<Install>(release).unwrap()
        };
        let version = |all: &[Option<&str>], processor: &str| {
            chosen(all.iter().map(|arch| of(*arch)).collect(), processor).map(|install| install.version)
        };
        let both = [Some("arm64"), Some("x64")];
        assert_eq!(version(&both, "x64").as_deref(), Some("x64"));
        assert_eq!(version(&both, "arm64").as_deref(), Some("arm64"));
        assert_eq!(version(&both, "riscv64").as_deref(), Some("arm64"), "it says what it needs");
        assert_eq!(version(&[None], "x64").as_deref(), Some("any"));
        assert_eq!(version(&[], "x64"), None);
    }

    /// Nobody has to find a terminal on a Mac to get the agents that Boite can bring.
    #[test]
    fn both_kinds_of_mac_get_their_agents_from_boite() {
        macro_rules! files {
            ($($id:literal)+) => {
                [$(($id, include_str!(concat!("../../../../../packages/core/src/providers/shipped/", $id, ".json")))),+]
            };
        }
        for (id, file) in files!("claude" "codex" "opencode-v2" "opencode" "muse") {
            let mac = &from_str::<Value>(file).unwrap()["profiles"]["macos"];
            let releases: Vec<Install> = from_value(mac["install"].clone()).unwrap();
            for processor in ["x64", "arm64"] {
                let release = chosen(releases.clone(), processor).unwrap();
                assert_eq!(release.arch.as_deref(), Some(processor), "{id}");
                let own = format!("{{agentsDir}}/{}", release.files[0].path);
                assert_eq!(mac["executable"][0]["value"], own, "{id}: what it brings is what runs");
            }
        }
    }
}
