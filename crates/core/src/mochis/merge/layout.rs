//! The folder of a merged mochi before anything of it is written.
//!
//! Its memory is short: a map. What each of the others was for, how it worked and what it knew is a notebook, which is
//! read when its subject comes up.

use super::{
    Old, introduction,
    names::{FILE, Names},
    open::Open,
    rules::{LONGEST, Rules},
};
use crate::{
    error::Result,
    mochis::{
        domains::{self, over},
        folder::{ARCHIVE, INSTRUCTIONS, MEMORY, OLDER},
        notebooks::{self, FOLDER},
        pictures, routines, schedule,
        words::{and, start},
    },
};
use api::{
    MochiId, RoutineId, Time,
    domains::Entry,
    merges::{self, Notebook},
    mochis::Standing,
    routines::{Builtin, Routine},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// What a routine is called, at most.
const ROUTINE: usize = 80;
const SKILLS: &str = "skills";
/// The checkpoints of routines.
const RUNS: &str = "runs";

pub struct Layout {
    /// The files that are written, by their place in the folder.
    pub texts: Vec<(String, String)>,
    /// What is copied as it is.
    pub copies: Vec<(PathBuf, String)>,
    pub notebooks: Vec<Notebook>,
    pub routines: Vec<Copied>,
    pub skills: usize,
    pub rules: merges::Rules,
    /// How its instructions begin.
    pub introduction: String,
}

/// A routine that the merged mochi has now.
pub struct Copied {
    /// Whose it was, in order.
    pub at: usize,
    before: RoutineId,
    pub now: Routine,
    /// What the notebook of its mochi says of it.
    line: String,
}

impl Layout {
    pub fn of(olds: &[Old], id: MochiId, name: &str, now: Time) -> Result<Self> {
        let day = schedule::day_of(now);
        let (routines, open, rules) = (copied(olds, id, name, now), Open::of(olds), Rules::of(olds));
        let mut shelf = Names::default();
        olds.iter().for_each(|old| drop(shelf.take(&old.slug, notebooks::NAME)));
        let mut all = Self {
            texts: open.file.iter().map(|file| (Open::FILE.to_string(), file.clone())).collect(),
            copies: vec![],
            notebooks: vec![],
            skills: 0,
            rules: merges::Rules { characters: rules.long, max: LONGEST, shared: rules.parts, split: rules.is_split() },
            introduction: introduction::write(
                name,
                &day,
                &olds.iter().map(|old| (old.mochi.name(), old.slug.as_str())).collect::<Vec<_>>(),
            ),
            routines,
        };
        let mut parts = vec![];
        for (at, old) in olds.iter().enumerate() {
            let from = old.mochi.name();
            let mut body = vec![format!(
                "{from} was merged into {name} on {day}. This is what {from} was for, how it worked and what it knew: follow its instructions for this domain."
            )];
            body.extend(told(old));
            body.extend(rules.section(at, from));
            body.push(format!("\n## Memory\n\n{}", or(&old.memory, "(empty)")));
            let own: Vec<_> =
                all.routines.iter().filter(|routine| routine.at == at).map(|it| it.line.clone()).collect();
            let over = format!(
                "Open items moved here\n\n{name}'s open list had no room for these; they are as {from} wrote them."
            );
            for (heading, lines) in
                [("Routines", &own), (&over, &open.over[at]), ("Notes from its open list", &open.notes[at])]
            {
                if !lines.is_empty() {
                    body.push(format!("\n## {heading}\n\n{}", lines.join("\n")));
                }
            }
            parts.push(all.domain(old, &body.join("\n"), &mut shelf));
        }
        all.texts.push((domains::FILE.into(), all.list(olds, &parts, now).text()?));
        let own = all.gather(olds, shelf)?;
        all.texts.push((INSTRUCTIONS.into(), rules.file(olds, &parts)));
        let older = olds.iter().filter(|old| !old.archive.trim().is_empty()).map(|old| {
            let own = old.archive.strip_prefix(OLDER).unwrap_or(&old.archive).trim();
            format!("## From {}\n\n{own}\n", old.mochi.name())
        });
        let older = older.collect::<Vec<_>>().join("\n");
        if !older.is_empty() {
            all.texts.push((ARCHIVE.into(), format!("{OLDER}{older}")));
        }
        let shelves: Vec<_> = parts.into_iter().zip(own).map(|(parts, own)| [parts, own].concat()).collect();
        all.texts.push((MEMORY.into(), all.map(olds, name, &day, &shelves)));
        Ok(all)
    }

    /// The characters of how all of them work, as one file.
    pub fn long(&self) -> usize {
        self.texts.iter().find(|(name, _)| name == INSTRUCTIONS).map_or(0, |(_, text)| text.chars().count())
    }

    /// Writes the notebooks of a domain. Gives their names.
    fn domain(&mut self, old: &Old, body: &str, shelf: &mut Names) -> Vec<String> {
        let (from, slug) = (old.mochi.name(), &old.slug);
        let heading = |at: usize| match at {
            0 => Some(format!("# {slug}: domain of {from}")),
            at => Some(format!("# {slug}-{0}: domain of {from} (part {0})", at + 1)),
        };
        let write = |(at, text): (usize, String)| {
            let name = if at == 0 { slug.clone() } else { shelf.take(&format!("{slug}-{}", at + 1), notebooks::NAME) };
            self.notebooks.push(Notebook { name: name.clone(), from: from.into(), characters: text.chars().count() });
            self.texts.push((format!("{FOLDER}/{name}.md"), text));
            name
        };
        over(body, heading).unwrap_or_default().into_iter().enumerate().map(write).collect()
    }

    fn list(&self, olds: &[Old], parts: &[Vec<String>], now: Time) -> domains::List {
        let entry = |(at, old): (usize, &Old)| Entry {
            notebook: old.slug.clone(),
            parts: parts[at][1..].to_vec(),
            name: old.mochi.name().into(),
            from: old.mochi.name().into(),
            agent_id: Some(old.mochi.profile.id.to_string()),
            avatar: pictures::face(&old.mochi),
            routine_ids: self
                .routines
                .iter()
                .filter(|routine| routine.at == at)
                .map(|it| it.now.id.to_string())
                .collect(),
        };
        domains::List::new(Some(now), olds.iter().enumerate().map(entry).collect())
    }

    /// What else is in their folders, each under a name of its own. Gives the notebooks each of them had.
    fn gather(&mut self, olds: &[Old], mut shelf: Names) -> Result<Vec<Vec<String>>> {
        let mut books = vec![];
        for old in olds {
            books.push(notebooks::all(&old.mochi.brain)?);
        }
        let named: Vec<_> = olds
            .iter()
            .zip(&books)
            .map(|(old, own)| (&*old.slug, own.iter().map(|one| one.name.clone()).collect()))
            .collect();
        let mut own = vec![];
        for ((old, books), placed) in olds.iter().zip(&books).zip(shelf.place(&named, whole, notebooks::NAME)) {
            for (book, (_, name)) in books.iter().zip(&placed) {
                let (from, characters) = (old.mochi.name().into(), book.characters);
                self.notebooks.push(Notebook { name: name.clone(), from, characters });
                self.copies.push((book.path.clone().into(), format!("{FOLDER}/{name}.md")));
            }
            own.push(placed.into_iter().map(|(_, name)| name).collect());
        }

        let mut files = Names::default();
        shelf.all().for_each(|name| drop(files.take(&format!("{name}.md"), FILE)));
        let known = |name: &String| {
            name.strip_suffix(".md").is_some_and(|name| notebooks::named(name).is_ok_and(|same| same == name))
        };
        self.copy(olds, FOLDER, whole, &mut files, |name| !known(name))?;

        for path in
            self.copy(olds, SKILLS, |name| name.strip_suffix(".md").unwrap_or(name), &mut Names::default(), |_| true)?
        {
            let is_skill = if path.is_dir() {
                path.join("SKILL.md").exists()
            } else {
                path.extension().is_some_and(|it| it == "md")
            };
            self.skills += usize::from(is_skill);
        }

        let mut runs = Names::default();
        for (at, old) in olds.iter().enumerate() {
            for name in entries(&old.mochi.brain.join(RUNS))? {
                let same = |routine: &&Copied| routine.at == at && routine.before.as_str() == name;
                let now = self.routines.iter().find(same).map(|routine| routine.now.id.to_string());
                let to = now.unwrap_or_else(|| runs.take(&name, FILE));
                self.copies.push((old.mochi.brain.join(RUNS).join(name), format!("{RUNS}/{to}")));
            }
        }

        // What the folder of a merged one has of its own.
        let own_files = [INSTRUCTIONS, MEMORY, Open::FILE, ARCHIVE, domains::FILE, FOLDER, SKILLS, RUNS];
        let is_other = |name: &String| !own_files.iter().any(|own| own.eq_ignore_ascii_case(name));
        self.copy(olds, "", whole, &mut Names::default(), is_other)?;
        Ok(own)
    }

    /// Takes what is in one folder of each of them. Gives where it is.
    fn copy(
        &mut self,
        olds: &[Old],
        folder: &str,
        key: fn(&str) -> &str,
        taken: &mut Names,
        is_it: impl Fn(&String) -> bool,
    ) -> Result<Vec<PathBuf>> {
        let mut found = vec![];
        for old in olds {
            let mut names = entries(&old.mochi.brain.join(folder))?;
            names.retain(&is_it);
            found.push((&*old.slug, names));
        }
        let mut paths = vec![];
        for (old, placed) in olds.iter().zip(taken.place(&found, key, FILE)) {
            for (from, to) in placed {
                let from = old.mochi.brain.join(folder).join(from);
                paths.push(from.clone());
                self.copies.push((from, Path::new(folder).join(to).to_string_lossy().into_owned()));
            }
        }
        Ok(paths)
    }

    /// Its memory: where to look for what.
    fn map(&self, olds: &[Old], name: &str, day: &str, shelves: &[Vec<String>]) -> String {
        let names: Vec<_> = olds.iter().map(|old| old.mochi.name()).collect();
        let mut text = format!(
            "# {name}: map\n\n{name} was made on {day} from {}. Each one's role, instructions and memory are now its notebook: read it with `boite mochi memory --domain <name>` when its subject comes up, and follow the instructions there for that domain.\n\n## Domains\n\n",
            and(&names)
        );
        for (old, shelf) in olds.iter().zip(shelves) {
            let what = start(old.mochi.profile.own.domain.trim().lines().next().unwrap_or_default(), 120);
            let what = if what.is_empty() { what } else { format!(" ({what})") };
            let also = if shelf.len() > 1 { format!("; also {}", shelf[1..].join(", ")) } else { String::new() };
            text += &format!("- {}{what}: notebook {}{also}\n", old.mochi.name(), shelf[0]);
        }
        text += "\n## Before the merge\n\n";
        for old in olds {
            text += &format!(
                "- {}'s conversation is archived (thread {}); `boite mochi recall` finds what it said.\n",
                old.mochi.name(),
                old.mochi.thread()
            );
        }
        olds.iter().enumerate().filter_map(|(at, old)| self.work(at, old)).for_each(|line| text += &line);
        text
    }

    /// Where one worked, which stays there, and what it ran there.
    fn work(&self, at: usize, old: &Old) -> Option<String> {
        let name = old.mochi.name();
        let runs = |routine: &&Copied| routine.at == at && has_check(&routine.now);
        let checks: Vec<_> =
            self.routines.iter().filter(runs).map(|routine| format!("{:?}", routine.now.name)).collect();
        let folder = old
            .work
            .as_ref()
            .map(|work| format!("{name}'s work folder stays at {}, and you work in a new one.", work.path));
        let whose = if folder.is_some() { "Its".into() } else { format!("{name}'s") };
        let checks = (!checks.is_empty()).then(|| {
            format!("{whose} routines that run a command: {}; check that each works from your work folder before its next run.", checks.join(", "))
        });
        let said: Vec<_> = folder.into_iter().chain(checks).collect();
        (!said.is_empty()).then(|| format!("- {}\n", said.join(" ")))
    }
}

/// A name that is another one for any other letter.
fn whole(name: &str) -> &str {
    name
}

/// Whether a routine begins with a command, and has yet to come.
pub fn has_check(routine: &Routine) -> bool {
    routine.check.as_ref().is_some_and(|check| !check.trim().is_empty()) && !routines::is_spent(routine)
}

fn or(text: &str, none: &str) -> String {
    if text.trim().is_empty() { none.into() } else { text.trim().into() }
}

/// What a mochi was for, as the card of its domain reads it.
fn told(old: &Old) -> [String; 2] {
    let own = &old.mochi.profile.own;
    [
        format!("\n## Role\n\n{}", or(&own.domain, domains::NONE)),
        format!("\n## Instructions\n\n{}", or(&own.instructions, domains::NONE)),
    ]
}

/// The routines of all of them, under the names of their mochis. One morning brief stays on, and nothing begins that a
/// paused mochi held.
fn copied(olds: &[Old], id: MochiId, name: &str, now: Time) -> Vec<Copied> {
    let is_brief = |routine: &Routine| routine.builtin == Some(Builtin::Morning);
    let first = olds.iter().position(|old| old.routines.iter().any(is_brief));
    let copy = |at: usize, old: &Old, routine: &Routine| {
        let (from, is_first) = (old.mochi.name(), is_brief(routine) && first == Some(at));
        let off = match old.mochi.profile.own.status {
            _ if !routine.enabled => Some(", off as it was".to_string()),
            Standing::Paused => Some(format!(", off: {from} was paused")),
            _ if is_brief(routine) && !is_first => Some(format!(", off: {name} keeps one morning brief")),
            _ => None,
        };
        let long = format!("{from}: {}", routine.name);
        let named = if is_first || long.chars().count() > ROUTINE { routine.name.clone() } else { long };
        let (when, off) = (schedule::text(&routine.schedule), (off.is_none(), off.unwrap_or_default()));
        Copied {
            at,
            before: routine.id,
            line: format!("- \"{}\" is now \"{named}\" ({when}){}", routine.name, off.1),
            now: Routine {
                id: RoutineId::new(),
                revision: 1,
                created_at: now,
                updated_at: now,
                agent_id: id,
                name: named,
                enabled: off.0,
                builtin: routine.builtin.filter(|_| is_first),
                next_at: routine.next_at.or_else(|| schedule::next(&routine.schedule, now)).filter(|_| off.0),
                last_turn_id: None,
                ..routine.clone()
            },
        }
    };
    let own = |(at, old): (usize, &Old)| old.routines.iter().map(|routine| copy(at, old, routine)).collect::<Vec<_>>();
    olds.iter().enumerate().flat_map(own).collect()
}

/// What is in a folder, without what was left half written. A link is no folder: it may lead anywhere.
fn entries(folder: &Path) -> Result<Vec<String>> {
    if !fs::symlink_metadata(folder).is_ok_and(|about| about.is_dir()) {
        return Ok(vec![]);
    }
    let names = fs::read_dir(folder)?.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()));
    let mut names = names.collect::<io::Result<Vec<_>>>()?;
    names.retain(|name| !(name.starts_with('.') && name.ends_with(".part")));
    names.sort();
    Ok(names)
}

/// A file or a folder, without the links in it.
pub fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let about = fs::symlink_metadata(from)?;
    if about.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if about.is_file() {
        to.parent().map_or(Ok(()), fs::create_dir_all)?;
        fs::copy(from, to)?;
    }
    Ok(())
}
