//! A conversation that cannot be made shorter: what every request of it carries fills it again.

use crate::order;
use std::{cmp::Reverse, fs, path::Path};

/// The files that Claude Code reads into every request, in its folder and in those above it.
const READ: [&str; 4] = ["CLAUDE.md", "CLAUDE.local.md", ".claude/CLAUDE.md", "AGENTS.md"];
/// From how many bytes on it warns of one.
const LARGE: u64 = 40_000;

/// The large ones may be why. `None` when there is none, for then nobody knows.
pub fn why(folder: &str) -> Option<String> {
    let files = Path::new(folder).ancestors().flat_map(|folder| READ.map(|name| folder.join(name)));
    let size = |path: &Path| fs::metadata(path).ok().filter(|file| file.is_file()).map(|file| file.len());
    let mut large =
        files.filter_map(|path| Some((size(&path)?, path))).filter(|(size, _)| *size > LARGE).collect::<Vec<_>>();
    order::by_key(&mut large, |(size, _)| Reverse(*size));
    let them = if large.len() == 1 { "it" } else { "them" };
    let named = large.iter().map(|(size, path)| format!("{} ({} KB)", path.display(), (size + 512) / 1024));
    let named = named.collect::<Vec<_>>().join(", ");
    (!large.is_empty()).then(|| {
        format!(
            "Claude could not compact this conversation: what every request carries refilled the compaction limit within \
             three turns, three times in a row, so Boite does not resume it. Large instruction files in the thread's \
             folder and its parents, likely in every request: {named}. Shrink {them}, then write to the thread."
        )
    })
}

#[cfg(test)]
mod tests {
    use super::why;
    use std::{env, fs, process};

    #[test]
    fn the_large_files_are_named_from_the_largest_down() {
        let root = env::temp_dir().join(format!("boite-full-{}", process::id()));
        let inside = root.join("inside");
        fs::create_dir_all(&inside).unwrap();
        fs::write(inside.join("CLAUDE.md"), "x".repeat(40_000)).unwrap();
        assert_eq!(why(inside.to_str().unwrap()), None);
        fs::write(inside.join("AGENTS.md"), "x".repeat(50 << 10)).unwrap();
        fs::write(root.join("CLAUDE.md"), "x".repeat(60 << 10)).unwrap();
        let why = why(inside.to_str().unwrap()).unwrap();
        let named = [root.join("CLAUDE.md"), inside.join("AGENTS.md")].map(|path| path.display().to_string());
        assert!(why.contains(&format!("{} (60 KB), {} (50 KB). Shrink them", named[0], named[1])), "{why}");
        fs::remove_dir_all(root).unwrap();
    }
}
