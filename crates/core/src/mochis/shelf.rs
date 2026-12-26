//! The notebooks in a pass over the memory of a mochi: it reads whole the few that what was said is about, and knows
//! the names of the others. It gives back whole what it read whole, and only adds lines to another.

use super::{
    copies::Files,
    folder,
    notebooks::{FOLDER, LONGEST, MOST, all, named},
    quotes,
    rewrite::Edit,
};
use crate::{
    error::{Result, refuse},
    order,
    token::hash,
};
use api::{Time, notebooks::Notebook};
use serde_json::json;
use std::{collections::HashSet, path::Path};

/// How many it reads whole, and their characters together.
const SHOWN: usize = 3;
const CHARACTERS: usize = 24_000;

pub struct Shelf {
    pub shown: Vec<(Notebook, String)>,
    listed: Vec<Notebook>,
}

/// What a pass reads: first the notebooks that were written `since`, then those that are named in what was `said`.
pub fn of(brain: &Path, said: &str, since: Time) -> Result<Shelf> {
    let (mut shown, mut listed, mut room) = (vec![], all(brain)?, CHARACTERS);
    let is_named = |one: &Notebook| quotes::holds(said, &one.name);
    let mut concerned: Vec<_> = listed.iter().filter(|one| one.updated_at > since || is_named(one)).cloned().collect();
    order::by_key(&mut concerned, |one| one.updated_at <= since);
    for one in concerned {
        if shown.len() < SHOWN && one.characters <= room {
            room -= one.characters;
            let text = folder::file(Path::new(&one.path))?;
            listed.retain(|other| other.name != one.name);
            shown.push((one, text));
        }
    }
    Ok(Shelf { shown, listed })
}

impl Shelf {
    /// The rules and the data of the notebooks, once there are some or the memory is `long` enough to need one.
    pub fn prompt(&self, name: &str, long: usize, target: usize) -> Option<(String, String)> {
        if self.shown.is_empty() && self.listed.is_empty() && long <= target / 2 {
            return None;
        }
        let over = if long > target { " MEMORY.md is past its target: do it now for its largest domains." } else { "" };
        let rules = format!(
            "Notebooks: the detail of one domain (a project, a person, a field) goes in {FOLDER}/<name>.md of {name}'s brain, read only when that subject comes up; MEMORY.md keeps one line pointing to each.
- When MEMORY.md holds several lines on one domain, move them into its notebook and leave one pointer line: \"<domain>: {FOLDER}/<name>.md, <what it holds>\".{over}
- Reconcile rather than pile up: update a notebook's section in place, merge repeats, keep dated reports as written, drop what is finished.
- A name is lowercase letters, digits, - or _; at most {MOST} notebooks of {LONGEST} characters.
- A notebook shown whole below comes back whole. For any other, listed or new, give only the lines to add at its end; a new one starts with \"# <name>: <what it covers>\"."
        );
        let mut data = vec![];
        if !self.listed.is_empty() {
            let one = |one: &Notebook| json!({ "name": one.name, "about": one.about, "characters": one.characters });
            let listed: Vec<_> = self.listed.iter().map(one).collect();
            data.push(format!("The other notebooks, as JSON data: {}", json!(listed)));
        } else if self.shown.is_empty() {
            data.push("There is no notebook yet.".into());
        }
        let whole = |(one, text): &(Notebook, String)| {
            format!("Notebook {}, shown whole, as JSON data: {}", json!(one.name), json!(text))
        };
        data.extend(self.shown.iter().map(whole));
        Some((rules, data.join("\n\n")))
    }
}

pub fn file(name: &str) -> String {
    format!("{FOLDER}/{name}.md")
}

/// Whether a rewrite loses what it was to keep.
pub fn lost_most(before: usize, after: usize) -> bool {
    before > 1_500 && after * 10 < before * 3
}

/// What the notebooks named in an answer are to hold, by file, with what they held. Nothing is written yet.
pub fn plan(brain: &Path, blocks: &[(String, String)], shown: &Files) -> Result<Vec<Edit>> {
    let (mut count, mut edits) = (all(brain)?.len(), Vec::<Edit>::new());
    for (typed, text) in blocks {
        let name = match named(typed) {
            Ok(name) => name,
            Err(error) => refuse!("The pass named a notebook {}: {}", json!(typed), error.problem().message),
        };
        let file = file(&name);
        let before = folder::held(&brain.join(&file))?;
        let was = before.as_deref().unwrap_or_default();
        let planned = edits.iter().position(|edit| edit.name == file).map(|at| edits.remove(at).after);
        let now = planned.unwrap_or_else(|| was.into());
        let lines: Vec<_> = text.lines().map(str::trim_end).collect();
        let after = if let Some(seen) = shown.get(&file) {
            if hash(was) != *seen {
                refuse!("{file} changed during the pass");
            }
            let after = format!("{}\n", lines.join("\n").trim());
            if lost_most(was.chars().count(), after.chars().count()) {
                refuse!("The rewrite of {file} dropped most of it");
            }
            after
        } else {
            added(&name, &now, &lines)
        };
        let long = after.chars().count();
        if long > LONGEST {
            refuse!("{file} would hold {long} of {LONGEST} characters");
        }
        count += usize::from(now.is_empty() && !after.is_empty());
        if count > MOST {
            refuse!("A new notebook {name} would pass the {MOST} a mochi keeps");
        }
        if after != was {
            edits.push(Edit { name: file, before, after });
        }
    }
    Ok(edits)
}

/// Lines at the end of a notebook, each of them once.
fn added<'a>(name: &str, before: &'a str, lines: &[&'a str]) -> String {
    let mut known: HashSet<&str> = before.lines().map(str::trim).collect();
    let is_new = before.is_empty();
    let mut kept: Vec<&str> = lines.to_vec();
    kept.retain(|line| if line.trim().is_empty() { is_new } else { known.insert(line.trim()) });
    let lines = kept.join("\n");
    match (lines.trim(), before.trim_end()) {
        ("", _) => before.into(),
        (lines, "") if lines.starts_with('#') => format!("{lines}\n"),
        (lines, "") => format!("# {name}\n\n{lines}\n"),
        (lines, before) => format!("{before}\n{lines}\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process};

    #[test]
    fn a_notebook_that_was_only_listed_keeps_what_it_holds() {
        let brain = env::temp_dir().join(format!("boite-shelf-{}", process::id()));
        fs::create_dir_all(brain.join(FOLDER)).unwrap();
        fs::write(brain.join(file("lab")), "# lab\n\nGrey.\n").unwrap();
        let blocks = [("lab".into(), "Blue.".into())];
        let whole = Files::from([(file("lab"), hash("# lab\n\nGrey.\n"))]);
        let after = |shown: &Files| plan(&brain, &blocks, shown).unwrap().remove(0).after;
        assert_eq!([after(&Files::new()), after(&whole)], ["# lab\n\nGrey.\nBlue.\n", "Blue.\n"]);
        fs::remove_dir_all(brain).unwrap();
    }

    #[test]
    fn lines_are_added_to_a_notebook_once() {
        for (before, lines, expected) in [
            ("", "", ""),
            ("", "Grey.", "# lab\n\nGrey.\n"),
            ("", "# lab: machines\n\nGrey.\nGrey.", "# lab: machines\n\nGrey.\n"),
            ("# lab\n\nGrey.\n", "\nGrey.\nBlue.", "# lab\n\nGrey.\nBlue.\n"),
            ("# lab\n\nGrey.\n", "Grey.", "# lab\n\nGrey.\n"),
        ] {
            assert_eq!(added("lab", before, &lines.lines().collect::<Vec<_>>()), expected, "{lines:?}");
        }
    }
}
