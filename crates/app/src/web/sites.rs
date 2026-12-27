//! The tabs of a person's own browser, as they are kept from one opening of the window to the next. The profile of one
//! is in its name, for good: a private one that is found again without its address is still private.

use super::Profile;
use crate::panel::Surface;
use api::ThreadId;
use serde::{Deserialize, Serialize, Serializer};

/// The profile that keeps nothing.
pub const PRIVATE: &str = "private";
const DEFAULT: &str = "default";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Site {
    pub id: String,
    pub url: String,
    pub title: String,
    pub zoom: f32,
}

impl Default for Site {
    fn default() -> Self {
        Self { id: String::new(), url: String::new(), title: String::new(), zoom: 1.0 }
    }
}

impl Site {
    /// A tab that is not one yet.
    pub fn new(profile: &str, url: String) -> Self {
        let profile = if is_profile(profile) { profile } else { DEFAULT };
        Self { id: format!("{profile}/{}", ThreadId::new()), url, ..Self::default() }
    }

    pub fn surface(&self) -> Surface {
        Surface::Site(self.id.clone())
    }
}

/// The profile of a tab, by its name.
pub fn profile(id: &str) -> &str {
    let profile = id.split_once('/').map_or(id, |(profile, _)| profile);
    if is_profile(profile) { profile } else { DEFAULT }
}

impl From<&str> for Profile {
    fn from(name: &str) -> Self {
        match name {
            DEFAULT => Self::Default,
            PRIVATE => Self::Private,
            name => Self::Named(name.into()),
        }
    }
}

/// Whether it names a folder and nothing else.
fn is_profile(name: &str) -> bool {
    let fits = |one: u8| one.is_ascii_lowercase() || one.is_ascii_digit();
    name.len() <= 40 && name.bytes().next().is_some_and(fits) && name.bytes().all(|one| fits(one) || one == b'-')
}

/// Those that are written down: where a private one went is told to nobody.
pub fn public<S: Serializer>(sites: &[Site], to: S) -> Result<S::Ok, S::Error> {
    to.collect_seq(sites.iter().filter(|site| profile(&site.id) != PRIVATE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_keeps_its_profile() {
        for (given, kept) in [("default", "default"), ("p-3f", "p-3f"), ("private", "private"), ("../x", "default")] {
            assert_eq!(profile(&Site::new(given, String::new()).id), kept);
        }
        assert_eq!(profile("/../x"), "default");
        assert_eq!(Profile::from("private"), Profile::Private);
    }

    #[test]
    fn a_private_tab_is_not_written_down() {
        #[derive(Serialize)]
        struct All(#[serde(serialize_with = "public")] Vec<Site>);
        let all = ["default", PRIVATE].map(|profile| Site::new(profile, format!("https://{profile}.example")));
        let written = serde_json::to_string(&All(all.into())).unwrap();
        assert!(written.contains("default.example") && !written.contains("private"), "{written}");
    }
}
