//! What this build goes by, in its title and beside the clock, and what it is drawn with there.

use super::finder::release;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Brand {
    pub name: &'static str,
    /// What the desktop shows of it, as its packages do.
    pub icon: &'static [u8],
    /// What stands for it among the agents.
    pub mark: &'static [u8],
}

const RELEASE: Brand = Brand {
    name: "Boite",
    icon: include_bytes!("../../../../apps/shell/src-tauri/icons-dev/128x128@2x.png"),
    mark: include_bytes!("../../icons/boite.png"),
};
const NIGHTLY: Brand = {
    let drawn = include_bytes!("../../../../apps/shell/src-tauri/icons-nightly/128x128@2x.png");
    Brand { name: "boite (de nuit)", icon: drawn, mark: drawn }
};

/// That of the build this window is.
pub fn own() -> Brand {
    of(release())
}

fn of(version: &str) -> Brand {
    let is_nightly = version.split_once('-').is_some_and(|(_, rest)| rest.starts_with("nightly."));
    if is_nightly { NIGHTLY } else { RELEASE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nightly_has_a_name_and_an_icon_of_its_own() {
        let known = ["2.2.0", "2.2.0-beta.1", "2.2.0-nightly.20261227.1"].map(of);
        assert_eq!(known, [RELEASE, RELEASE, NIGHTLY]);
        for drawn in known.into_iter().flat_map(|brand| [brand.icon, brand.mark]) {
            assert_eq!(image::load_from_memory(drawn).unwrap().width(), 256);
        }
    }
}
