//! What BoiteOS says of its `os` command. Claude Code reads it by itself, as the policy of the machine. Every other
//! agent has it from here.

use agents::Protocol;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// Where the images of BoiteOS put it. The older ones only have it where Claude Code looks, which may hold the words of
/// somebody else.
const PLACES: [&str; 2] = ["/usr/share/boiteos/agent-guide.md", "/etc/claude-code/CLAUDE.md"];
/// Another place, or none when it is empty.
const PLACE: &str = "BOITE_BOITEOS_GUIDE";
const TITLE: &str = "# BoiteOS agent guide";
/// It has a fifth of that. A larger file is something else.
const LARGEST: u64 = 16 << 10;

/// The guide with an empty line after it, or nothing where there is no BoiteOS, or for an agent that knows it.
pub fn guide(protocol: Option<Protocol>) -> String {
    let is_known = protocol.is_none_or(|protocol| matches!(protocol, Protocol::Claude | Protocol::Echo));
    if is_known || !cfg!(target_os = "linux") {
        return String::new();
    }
    let places = match env::var_os(PLACE) {
        Some(place) => vec![PathBuf::from(place)],
        None => PLACES.map(PathBuf::from).into(),
    };
    places.iter().find_map(|place| read(place)).unwrap_or_default()
}

fn read(place: &Path) -> Option<String> {
    let about = fs::metadata(place).ok().filter(|about| about.is_file() && about.len() <= LARGEST);
    let text = about.and_then(|_| fs::read_to_string(place).ok())?;
    text.trim().starts_with(TITLE).then(|| format!("{}\n\n", text.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_counts_only_while_it_is_that_guide() {
        let place = env::temp_dir().join(format!("boite-guide-{}.md", std::process::id()));
        assert_eq!(read(&place), None);
        let long = format!("{TITLE}\n{}", "a".repeat(LARGEST as usize));
        for (written, expected) in [
            ("\n# BoiteOS agent guide\n\nUse `os wait`.\n", Some("# BoiteOS agent guide\n\nUse `os wait`.\n\n")),
            ("# Company policy\nNo `os` here.\n", None),
            (&long, None),
            ("", None),
        ] {
            fs::write(&place, written).unwrap();
            assert_eq!(read(&place).as_deref(), expected);
        }
        fs::remove_file(&place).unwrap();
        assert_eq!([Some(Protocol::Claude), Some(Protocol::Echo), None].map(guide), ["", "", ""]);
    }
}
