//! Whether the administrator of the machine lets this program change itself. Read from their file each time, since the
//! core that also reads it is not there while an update is installed.

use super::Why;
use serde_json::Value;
use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const RULE: &str = "updates.app";
/// More than any policy has to say.
const MOST: u64 = 256 << 10;

#[cfg(windows)]
const USUAL: &str = r"C:\ProgramData\Boite\policy.json";
#[cfg(target_os = "macos")]
const USUAL: &str = "/Library/Application Support/Boite/policy.json";
#[cfg(not(any(windows, target_os = "macos")))]
const USUAL: &str = "/etc/boite/policy.json";

/// Refuses in the name of the administrator. What installs itself takes more than what a person asks for.
pub fn check(by_itself: bool) -> Result<(), Why> {
    let usual = Path::new(USUAL);
    let file = match env::var_os("BOITE_POLICY_FILE") {
        Some(named) if !usual.try_exists().unwrap_or(true) => PathBuf::from(named),
        _ => usual.into(),
    };
    if says(&file, by_itself) { Ok(()) } else { Err(Why::Forbidden(file.display().to_string())) }
}

/// One that cannot be read allows nothing.
fn says(file: &Path, by_itself: bool) -> bool {
    let text = match fs::metadata(file).and_then(|about| Ok((about.len(), fs::read(file)?))) {
        Ok((size, text)) if size <= MOST => text,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return true,
        _ => return false,
    };
    let text = String::from_utf8_lossy(&text);
    let Ok(Value::Object(all)) = serde_json::from_str(text.trim_start_matches('\u{feff}')) else { return false };
    let inside = match all.get("updates") {
        Some(Value::Object(group)) => group.get("app"),
        Some(_) => return false,
        None => None,
    };
    match all.get(RULE).or(inside) {
        None => true,
        Some(Value::String(rule)) => rule == "auto" || (rule == "check" && !by_itself),
        Some(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_forbidden_or_unreadable_changes_nothing() {
        let file = env::temp_dir().join(format!("boite-allowed-{}.json", std::process::id()));
        let says = |text: &str| {
            fs::write(&file, text).unwrap();
            (says(&file, false), says(&file, true))
        };
        assert_eq!(says("{}"), (true, true));
        assert_eq!(says(r#"{"updates":{"app":"auto"}}"#), (true, true));
        assert_eq!(says("\u{feff}{\"updates\":{\"app\":\"check\"}}"), (true, false));
        assert_eq!(says(r#"{"updates.app":"off"}"#), (false, false));
        for odd in [r#"{"updates":true}"#, r#"{"updates":{"app":"Auto"}}"#, "[]", "not json"] {
            assert_eq!(says(odd), (false, false), "{odd}");
        }
        fs::remove_file(&file).unwrap();
        assert!(super::says(&file, true));
    }
}
