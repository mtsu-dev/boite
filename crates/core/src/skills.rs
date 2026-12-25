//! The longer how-tos of Boite. Each is a file below the data folder that an agent opens when it needs it: its
//! instructions hold only the name, what it is for and where it is.

use crate::{
    App, disk,
    error::Result,
    guide::Words,
    logs::story,
    settings::{experiments, settings},
    store::Db,
    words::joined,
};
use api::logs::Level;
use serde_json::Value;
use std::{fs, io, path::Path};

/// Who is told of them.
#[derive(Clone, Copy, PartialEq)]
pub enum Reader {
    Thread,
    /// It sits on a council, and changes nothing.
    Member,
    /// It has no checkout of its own.
    Mochi,
}

const REPORT: &str = "boite-report-issue";
const PROOF: &str = "boite-prove-it";
const DESIGN: &str = "boite-design";
const COUNCIL: &str = "boite-council";
/// The name of each, and its file, which begins with what it is for.
const ALL: [(&str, &str); 5] = [
    (REPORT, include_str!("skills/report-issue.md")),
    (PROOF, include_str!("skills/prove-it.md")),
    ("boite-visual", include_str!("skills/visual.md")),
    (DESIGN, include_str!("skills/design.md")),
    (COUNCIL, include_str!("skills/council.md")),
];
const OF_MOCHI: [(&str, &str); 5] = [
    ("boite-morning-brief", include_str!("skills/morning-brief.md")),
    ("boite-finding", include_str!("skills/finding.md")),
    ("boite-watching-routine", include_str!("skills/watching-routine.md")),
    ("boite-mail-trigger", include_str!("skills/mail-trigger.md")),
    ("boite-pr-guard", include_str!("skills/pr-guard.md")),
];

const LOGS: &str = "Boite itself failing (turn, window, phone)? `boite logs problems`";

/// What the guide of an agent says of them, a line for each.
pub fn told(app: &App, db: &Db, words: &Words, reader: Reader) -> Result<String> {
    let is_for = |name| match name {
        PROOF => reader == Reader::Thread,
        DESIGN => reader == Reader::Thread && experiments::has("design"),
        COUNCIL => reader != Reader::Member,
        _ => true,
    };
    let own = if reader == Reader::Mochi { &OF_MOCHI[..] } else { &[] };
    // They are side by side: one line says where all are.
    let files = app.dir.join("skills").join("<name>").join("SKILL.md");
    let (mut lines, mut report) = (vec![], String::new());
    for (name, text) in own.iter().chain(ALL.iter().filter(|(name, _)| is_for(name))) {
        let Some(path) = kept(&app.dir, name, text) else { continue };
        if *name == REPORT {
            report = format!("; skill {name}: {path}");
        } else {
            let said = text.lines().find_map(|line| line.strip_prefix("description: ")).unwrap_or_default();
            lines.push(Some(format!("{name}: {}", serde_json::from_str::<String>(said)?)));
        }
    }
    if !lines.is_empty() {
        let head = [words.get("agent.skills").to_string(), format!("Files: {}", files.display())];
        lines.splice(0..0, head.map(Some));
    }
    lines.push(settings(db)?.agent_log_access.then(|| LOGS.to_string() + &report));
    Ok(joined(lines, "\n"))
}

/// Where those of a mochi are, for one that is told nothing else of Boite's tools.
pub fn of_mochi(app: &App) -> String {
    let named = OF_MOCHI.iter().filter_map(|(name, text)| Some(format!("{name} ({})", kept(&app.dir, name, text)?)));
    format!("Your skills, read before using one: {}.", named.collect::<Vec<_>>().join(", "))
}

/// Where one is, unless it cannot be written.
fn kept(data: &Path, name: &str, text: &str) -> Option<String> {
    let folder = data.join("skills").join(name);
    let path = folder.join("SKILL.md");
    match keep(&folder, &path, text) {
        Ok(()) => Some(path.display().to_string()),
        Err(error) => {
            let message = format!("The skill {name} could not be written: {error}");
            story::told(Level::Warn, "skills", "skills.write-failed", message, Value::Null);
            None
        }
    }
}

/// An agent runs as this user too, and what it left in a file is not for the next one: a link, a folder and other words
/// are replaced.
fn keep(folder: &Path, path: &Path, text: &str) -> io::Result<()> {
    if fs::symlink_metadata(folder).is_ok_and(|found| !found.is_dir()) {
        fs::remove_file(folder)?;
    }
    match fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => fs::remove_dir_all(path)?,
        Ok(found) if found.is_file() && fs::read(path)? == text.as_bytes() => return Ok(()),
        _ => {}
    }
    disk::write_whole(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_says_its_name_and_what_it_is_for() {
        for (name, text) in ALL.iter().chain(&OF_MOCHI) {
            let head = format!("---\nname: {name}\ndescription: \"");
            assert!(text.starts_with(&head) && text.lines().nth(3) == Some("---"), "{name}");
        }
    }
}
