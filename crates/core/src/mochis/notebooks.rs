//! The notebooks of a mochi, one file for each subject, and looking for words in all that it once knew.

use super::{
    Mochi, called, desk,
    folder::{self, ARCHIVE, dated},
    merge, notes, quotes, session,
    words::{line, start, text},
};
use crate::{
    error::{Result, refuse},
    messages, order, origin,
    search::{self, Term, Within},
    store::{Tx, View},
};
use api::{
    Time,
    messages::Role,
    mochis::Who,
    notebooks::{
        Hit, Notebook, Placement, ReadParams, RecallParams, Recalled, Shelf, Source, Speaker, Text, WriteParams,
        Written,
    },
};
use std::{fs, path::Path, time::SystemTime};
use unicode_normalization::UnicodeNormalization;

pub const FOLDER: &str = "notebooks";
pub const MOST: usize = 30;
pub const LONGEST: usize = 32_000;
/// The characters of the name of one.
pub const NAME: usize = 40;
const ABOUT: usize = 100;

pub fn list(view: &View, who: Who) -> Result<Shelf> {
    let mochi = called(view, who)?;
    let folder = mochi.brain.join(FOLDER);
    Ok(Shelf { folder: folder.to_string_lossy().into_owned(), notebooks: all(&mochi.brain)? })
}

/// Those of a mochi, by name. A file whose name no notebook could have is not one, and neither is a link.
pub fn all(brain: &Path) -> Result<Vec<Notebook>> {
    let Ok(files) = fs::read_dir(brain.join(FOLDER)) else { return Ok(vec![]) };
    let mut found = vec![];
    for file in files {
        let path = file?.path();
        let name = path.file_name().and_then(|file| file.to_str()).and_then(|file| file.strip_suffix(".md"));
        if let Some(name) = name
            && fs::symlink_metadata(&path).is_ok_and(|file| file.is_file())
            && named(name).is_ok_and(|same| same == name)
        {
            found.push(about(&path, name, &folder::file(&path)?));
        }
    }
    order::by(&mut found, |a, b| a.name.cmp(&b.name));
    Ok(found)
}

fn about(path: &Path, name: &str, text: &str) -> Notebook {
    let written = fs::metadata(path).and_then(|file| file.modified()).unwrap_or_else(|_| SystemTime::now());
    let since = written.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    Notebook {
        name: name.into(),
        about: subject(name, text),
        characters: text.chars().count(),
        path: path.to_string_lossy().into_owned(),
        updated_at: Time(since.as_millis() as i64),
    }
}

/// What its first heading says beyond its name.
fn subject(name: &str, text: &str) -> String {
    let first = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let Some((_, title)) = notes::heading(first) else { return String::new() };
    let is_name = |title: &str| title.to_lowercase().replace(['-', '_'], " ") == name.replace(['-', '_'], " ");
    let rest = match title.char_indices().nth(name.chars().count()).map(|(at, _)| title.split_at(at)) {
        None if is_name(title) => "",
        Some((named, rest)) if is_name(named) && !rest.starts_with(char::is_alphanumeric) => rest,
        _ => title,
    };
    let rest = rest.trim_start_matches(|letter: char| !letter.is_alphanumeric());
    start(rest, ABOUT)
}

/// The name a notebook has for what an agent typed: a file on any machine.
pub fn named(typed: &str) -> Result<String> {
    let words: String = typed.trim().nfc().flat_map(char::to_lowercase).collect();
    let name = line(&words).replace(' ', "-");
    let is_plain = name.chars().all(|letter| letter.is_alphanumeric() || "-_".contains(letter));
    if !is_plain || !name.starts_with(char::is_alphanumeric) || name.chars().count() > NAME {
        refuse!("domain: a notebook's name is 1 to {NAME} letters, digits, - or _, starting with a letter or a digit");
    }
    let port = name.strip_prefix("com").or(name.strip_prefix("lpt"));
    let is_port = port.is_some_and(|port| port.len() == 1 && port.bytes().all(|byte| (b'1'..=b'9').contains(&byte)));
    if is_port || ["con", "prn", "aux", "nul"].contains(&name.as_str()) {
        refuse!("domain: Windows reserves the name {name}; choose another");
    }
    Ok(name)
}

pub fn read(view: &View, asked: ReadParams) -> Result<Text> {
    let mochi = called(view, asked.who)?;
    let name = named(&asked.name)?;
    let path = mochi.brain.join(FOLDER).join(format!("{name}.md"));
    if !path.exists() {
        refuse!(
            "no notebook {name} in {}; boite mochi memory lists yours, boite mochi remember --domain {name} <fact> starts it",
            mochi.brain.join(FOLDER).display()
        );
    }
    let text = folder::file(&path)?;
    Ok(Text { notebook: about(&path, &name, &text), text })
}

pub fn write(tx: &mut Tx, asked: WriteParams) -> Result<Written> {
    let mochi = called(tx, asked.who)?;
    let (name, line) = (named(&asked.name)?, dated(&asked.text)?);
    let (file, folder) = (format!("{FOLDER}/{name}.md"), mochi.brain.join(FOLDER));
    let path = mochi.brain.join(&file);
    let created = !path.exists();
    if created && all(&mochi.brain)?.len() >= MOST {
        refuse!(
            "{} holds {MOST} notebooks, the most a mochi keeps; note this in one of them (boite mochi memory lists them) or merge two",
            folder.display()
        );
    }
    let before = if created { begun(&name, asked.about.as_deref())? } else { folder::file(&path)? };
    let text = with(&before, &line, &asked.place, &file, &name)?;
    let long = text.chars().count();
    if long > LONGEST {
        refuse!(
            "{file} would hold {long} of {LONGEST} characters; rewrite {} shorter (merge lines, drop what is finished) or move part of its subject to another notebook",
            path.display()
        );
    }
    folder::write(tx, &mochi, &file, &text)?;
    Ok(Written { text: Text { notebook: about(&path, &name, &text), text }, created })
}

fn begun(name: &str, about: Option<&str>) -> Result<String> {
    let about = line(&text("about", about.unwrap_or_default(), ABOUT, false)?);
    Ok(if about.is_empty() { format!("# {name}\n\n") } else { format!("# {name}: {about}\n\n") })
}

/// A notebook gets the headings that its notes ask for, which the memory does not.
fn with(before: &str, line: &str, place: &Placement, file: &str, name: &str) -> Result<String> {
    let title = place.section.as_deref().map(|title| title.trim().trim_start_matches('#').trim()).unwrap_or_default();
    let is_there = |line: &str| notes::heading(line).is_some_and(|(_, one)| one.to_lowercase() == title.to_lowercase());
    if place.replace.is_none() && !title.is_empty() && !before.lines().any(is_there) {
        return Ok(format!("{}\n\n## {title}\n{line}\n", before.trim_end()));
    }
    notes::placed(before, line, place, file, &format!("boite mochi memory --domain {name}"))
}

/// What a session begins with of them: their names, and what each is about.
pub fn section(brain: &Path) -> String {
    let folder = brain.join(FOLDER);
    let notebooks = match all(brain) {
        Ok(notebooks) => notebooks,
        Err(error) => return format!("Your notebooks cannot be read: {}", error.problem().message),
    };
    if notebooks.is_empty() {
        let none = format!("Your notebooks go in {}; there is none now.", folder.display());
        return if folder.exists() { none } else { String::new() };
    }
    let line = |Notebook { name, about, characters, .. }: &Notebook| {
        let long = match characters {
            0..1_000 => "under 1k characters".into(),
            _ => format!("{}k characters", (characters + 500) / 1_000),
        };
        let gap = if about.is_empty() { "" } else { ": " };
        format!("- {name}, {long}{gap}{about}")
    };
    let mut lines: Vec<String> = notebooks.iter().take(MOST).map(line).collect();
    if notebooks.len() > MOST {
        lines.push(format!("{} more: boite mochi memory", notebooks.len() - MOST));
    }
    format!(
        "Your notebooks, in {}, each read only when its subject comes up (boite mochi memory --domain <name>):\n{}",
        folder.display(),
        lines.join("\n")
    )
}

/// Looks in its files, in what its conversation said before this session, and in the answers of its desk.
pub fn recall(view: &View, asked: RecallParams) -> Result<Recalled> {
    let (query, limit) = (text("query", &asked.query, 500, true)?, asked.limit.unwrap_or(20));
    let terms = search::terms(&query);
    if terms.is_empty() || !(1..=100).contains(&limit) {
        refuse!("query: expected at least one word of letters or digits, and 1 to 100 answers");
    }
    let mochi = called(view, asked.who)?;
    let mut hits = in_files(&mochi, &terms)?;
    hits.extend(in_conversations(view, &mochi, &terms)?);
    order::by(&mut hits, |a, b| b.score.total_cmp(&a.score).then(b.at.cmp(&a.at)));
    let more = hits.len().saturating_sub(limit);
    hits.truncate(limit);
    Ok(Recalled { query, hits, more })
}

fn in_files(mochi: &Mochi, terms: &[Term]) -> Result<Vec<Hit>> {
    let mut files: Vec<_> =
        all(&mochi.brain)?.into_iter().map(|one| (Source::Notebook, one.name, one.path.into())).collect();
    files.push((Source::Archive, ARCHIVE.into(), mochi.brain.join(ARCHIVE)));
    let mut hits = vec![];
    for (source, name, path) in files {
        let mut under = None;
        for line in folder::file(&path)?.lines() {
            let day =
                line.split(|letter: char| !letter.is_ascii_digit() && letter != '-').find_map(super::schedule::named);
            if notes::heading(line).is_some() {
                under = day;
            }
            if let Some((score, snippet)) = search::grade(line, terms) {
                hits.push(Hit {
                    source,
                    r#where: name.clone(),
                    title: None,
                    role: None,
                    at: day.or(under),
                    snippet,
                    score,
                });
            }
        }
    }
    Ok(hits)
}

fn in_conversations(view: &View, mochi: &Mochi, terms: &[Term]) -> Result<Vec<Hit>> {
    let (own, since) = (mochi.thread(), session::since(view, mochi.thread())?);
    let watched = desk::of(view, mochi, Time::now())?;
    // Those of its desk, then those of the mochis it was made of.
    let mut titles: Vec<_> = watched.into_iter().map(|watch| (watch.thread.id, watch.thread.title)).collect();
    titles.extend(merge::former(view, mochi.profile.id)?);
    let threads: Vec<_> = titles.iter().map(|(id, _)| *id).chain([own]).collect();
    let given = serde_json::to_string(&threads)?;
    let within = "id IN (SELECT value FROM json_each(?1))";
    let within = Within { threads: within, given: &given, most: usize::MAX, each: false };
    let mut hits = vec![];
    for found in search::matches(view, terms, within)? {
        let role = match found.role {
            Role::User => Speaker::User,
            Role::Assistant => Speaker::Assistant,
            Role::System => continue,
        };
        let is_own = found.thread_id == own;
        // What this session knows needs no search, and a desk is known by what its conversations answered.
        if is_own && since.is_none_or(|since| found.message_created_at >= since)
            || !is_own && (role == Speaker::User || !messages::is_last_word(view, found.message_id)?)
        {
            continue;
        }
        let script = match role {
            Speaker::User => origin::script_of(view, messages::seq(view, found.thread_id, found.message_id)?)?,
            Speaker::Assistant => None,
        };
        let title = titles.iter().find(|(id, _)| *id == found.thread_id).map(|(_, title)| title.clone());
        hits.push(Hit {
            source: if is_own { Source::Conversation } else { Source::Desk },
            r#where: found.thread_id.to_string(),
            title,
            role: Some(role),
            at: Some(found.message_created_at),
            snippet: script.map_or(String::new(), |_| quotes::BY_SCRIPT.into()) + &found.snippet,
            score: found.score,
        });
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notebook_has_a_name_that_is_a_file_anywhere() {
        for (typed, expected) in [
            (" Home Lab ", Some("home-lab")),
            ("e\u{301}te\u{301}", Some("\u{e9}t\u{e9}")),
            ("a_b-2", Some("a_b-2")),
            ("com10", Some("com10")),
            ("com1", None),
            ("NUL", None),
            ("../x", None),
            ("-x", None),
            ("", None),
            ("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", None),
        ] {
            assert_eq!(named(typed).ok().as_deref(), expected, "{typed:?}");
        }
    }

    #[test]
    fn its_heading_says_what_it_is_about() {
        for (text, expected) in [
            ("# home-lab: the machines\n", "the machines"),
            ("\n## Home Lab, and its cables #\n", "and its cables"),
            ("# home-lab\n", ""),
            ("# home-labs\n", "home-labs"),
            ("the machines\n", ""),
        ] {
            assert_eq!(subject("home-lab", text), expected, "{text:?}");
        }
    }
}
