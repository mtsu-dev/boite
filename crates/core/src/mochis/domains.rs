//! What a [merged](super::merge) mochi does, by the mochi that did it before.
//!
//! Each is a notebook, whose first sections are what a person reads and writes on a card: there is no other copy of
//! them. The list is a file of the folder, so it goes wherever the folder goes. One that was merged before there was
//! such a file has its list read from its instructions or its notebooks, until a card is saved.

mod shape;

pub use shape::{NONE, over};

use super::{
    Mochi, folder,
    merge::{self, introduction},
    notebooks::{self, FOLDER, LONGEST},
    pass, pictures, routines,
    words::text,
};
use crate::{
    disk,
    error::{Error, Result, log, refuse},
    moves, order,
    store::{Db, Tx, View},
    token::hash,
};
use api::{
    Time,
    domains::{Domain, Domains, Entry, Problem, SaveParams},
    mochis::MochiParams,
    routines::Routine,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use shape::{Sections, ending, parted, room_under, under};

pub const FILE: &str = "domains.json";

/// The file.
#[derive(Serialize, Deserialize)]
pub struct List {
    v: u8,
    at: Option<Time>,
    domains: Vec<Entry>,
}

impl List {
    pub fn new(at: Option<Time>, domains: Vec<Entry>) -> Self {
        Self { v: 1, at, domains }
    }

    pub fn text(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)? + "\n")
    }

    fn is_sound(&self) -> bool {
        // A name in it is a file of the folder, and leads nowhere else.
        let is_name = |name: &String| notebooks::named(name).is_ok_and(|same| same == *name);
        let is_sound = |entry: &Entry| is_name(&entry.notebook) && entry.parts.iter().all(is_name);
        self.v == 1 && !self.domains.is_empty() && self.domains.iter().all(is_sound)
    }

    fn of(db: &Db, mochi: &Mochi) -> Result<Option<Self>> {
        let path = mochi.brain.join(FILE);
        if let Some(file) = folder::held(&path)? {
            match serde_json::from_str::<Self>(&file) {
                Ok(list) if list.is_sound() => return Ok(Some(list)),
                _ => log!("{} is no list of domains", path.display()),
            }
        }
        found(db, mochi)
    }
}

/// The list of one that has no file, if something says that it was merged.
fn found(db: &Db, mochi: &Mochi) -> Result<Option<List>> {
    let mut headings = vec![];
    for notebook in notebooks::all(&mochi.brain)? {
        let text = folder::file(notebook.path.as_ref())?;
        let (Some((from, part)), mut lines) = (heading(&text), text.lines().skip(1)) else { continue };
        let first = lines.find(|line| !line.trim().is_empty()).unwrap_or_default();
        let into = first.split_once(" was merged into ").and_then(|(_, rest)| rest.split_once(". This is what "));
        let into = into.and_then(|(into, _)| into.rsplit_once(" on ")).map(|(name, day)| (name.into(), noon(day)));
        headings.push(Heading { notebook: notebook.name, from, part, into });
    }
    let (at, domains) = match introduction::read(&mochi.profile.own.instructions) {
        Some((day, domains)) => (noon(&day), domains),
        None => {
            let mut firsts: Vec<_> = headings.iter().filter(|heading| heading.part == 1).collect();
            let is_own = |heading: &&Heading| matches!(&heading.into, Some((name, _)) if name == mochi.name());
            if firsts.iter().any(is_own) {
                firsts.retain(is_own);
            }
            let at = firsts.iter().find_map(|heading| heading.into.as_ref()?.1);
            (at, firsts.into_iter().map(|heading| (heading.from.clone(), heading.notebook.clone())).collect())
        }
    };
    if domains.is_empty() {
        return Ok(None);
    }
    // Where they were merged, it is known who they were. Elsewhere the name draws a face.
    let known = merge::origins(db, mochi)?;
    let entry = |(from, notebook): (String, String)| -> Result<Entry> {
        let start = format!("{notebook}-");
        let is_part =
            |heading: &&Heading| heading.from == from && heading.part > 1 && heading.notebook.starts_with(&start);
        let mut parts: Vec<_> = headings.iter().filter(is_part).collect();
        order::by_key(&mut parts, |heading| (heading.part, &heading.notebook));
        let old = known.iter().flat_map(|known| &known.from).find(|old| old.name == from);
        let old = old.map(|old| db.find::<Mochi>(old.agent_id)).transpose()?.flatten();
        Ok(Entry {
            parts: parts.into_iter().map(|heading| heading.notebook.clone()).collect(),
            notebook,
            name: from.clone(),
            avatar: old.as_ref().map_or_else(|| pictures::robot(&from), pictures::face),
            agent_id: old.map(|old| old.profile.id.to_string()),
            routine_ids: vec![],
            from,
        })
    };
    let domains = domains.into_iter().map(entry).collect::<Result<_>>()?;
    Ok(Some(List::new(known.map(|known| known.at).or(at), domains)))
}

/// What the first lines of a notebook say of the mochi it comes from.
struct Heading {
    notebook: String,
    from: String,
    part: usize,
    /// The mochi it was merged into, and when.
    into: Option<(String, Option<Time>)>,
}

/// Whose domain a notebook is, and which part of it.
fn heading(text: &str) -> Option<(String, usize)> {
    let (name, from) = text.lines().next()?.strip_prefix("# ")?.split_once(": domain of ")?;
    let from = from.trim_end();
    let part = from.strip_suffix(')').and_then(|from| from.rsplit_once(" (part "));
    let (from, part) = part.and_then(|(from, part)| Some((from, part.parse().ok()?))).unwrap_or((from, 1));
    (!name.contains(' ')).then(|| (from.into(), part))
}

fn noon(day: &str) -> Option<Time> {
    format!("{day}T12:00:00Z").parse::<Timestamp>().ok().map(|at| Time(at.as_millisecond()))
}

/// The notebooks of a domain, in order. One that is gone is none.
fn texts(mochi: &Mochi, entry: &Entry) -> Result<Vec<Option<String>>> {
    let names = std::iter::once(&entry.notebook).chain(&entry.parts);
    names.map(|name| folder::held(&mochi.brain.join(FOLDER).join(format!("{name}.md")))).collect()
}

/// All of them as one text. Those left empty at the end add nothing.
fn joined(texts: &[Option<String>]) -> String {
    let mut bodies: Vec<_> = texts.iter().flatten().map(|text| parted(text).1).collect();
    while bodies.len() > 1 && bodies.last().is_some_and(|body| body.is_empty()) {
        bodies.pop();
    }
    bodies.join("\n")
}

fn domain(mochi: &Mochi, entry: Entry, own: &[Routine]) -> Result<Domain> {
    let texts = texts(mochi, &entry)?;
    let body = joined(&texts);
    let sections = Sections::of(&body);
    let problem = match &sections {
        _ if texts.contains(&None) => Some(Problem::Missing),
        None => Some(Problem::Shape),
        Some(_) => None,
    };
    let (role, instructions, rules) = sections
        .filter(|_| problem.is_none())
        .map_or_else(Default::default, |sections| (sections.role, sections.instructions, sections.rules));
    Ok(Domain {
        characters: texts.iter().flatten().map(|text| text.chars().count()).sum(),
        revision: hash(json!(texts).to_string()),
        entry: Entry { routine_ids: routine_ids(&entry, own, &body), ..entry },
        role,
        instructions,
        rules,
        problem,
    })
}

/// The routines of a domain: a move gives them other ids, and its notebook says what each of them became.
fn routine_ids(entry: &Entry, own: &[Routine], body: &str) -> Vec<String> {
    let mut became = body.lines().skip_while(|line| line.trim_end() != "## Routines").skip(1);
    let became: Vec<_> = became
        .by_ref()
        .take_while(|line| !line.starts_with("# ") && !line.starts_with("## "))
        .filter_map(|line| {
            line.strip_prefix("- \"")?.split_once("\" is now \"")?.1.rsplit_once("\" (").map(|(now, _)| now)
        })
        .collect();
    let is_its = |routine: &&Routine| {
        let name = routine.name.as_str();
        entry.routine_ids.contains(&routine.id.to_string())
            || name.starts_with(&format!("{}: ", entry.from))
            || became.contains(&name)
    };
    own.iter().filter(is_its).map(|routine| routine.id.to_string()).collect()
}

pub fn list(view: &View, asked: MochiParams) -> Result<Domains> {
    let mochi = view.get::<Mochi>(asked.agent_id)?;
    let Some(List { at, domains, .. }) = List::of(view, &mochi)? else { return Ok(Domains::default()) };
    let own = routines::of(view, mochi.profile.id)?;
    let domains = domains.into_iter().map(|entry| domain(&mochi, entry, &own)).collect::<Result<_>>()?;
    Ok(Domains { at, domains })
}

fn refused(why: String, reason: &str, more: Value) -> Error {
    let mut about = json!({ "reason": reason });
    about.as_object_mut().into_iter().for_each(|about| about.extend(more.as_object().cloned().unwrap_or_default()));
    Error::Because(format!("agents.domain.save: {why}"), about)
}

pub fn save(tx: &mut Tx, asked: SaveParams) -> Result<Domain> {
    const ROOM: usize = 4 * LONGEST;
    let SaveParams { agent_id, notebook, expected_revision, .. } = asked;
    let name = text("name", &asked.name, 100, true)?;
    if name.contains(['\r', '\n']) {
        refuse!("name: expected one line");
    }
    let field = |name: &str, given: &str| {
        let given = text(name, given, ROOM, false)?;
        match ending(name, &given) {
            Some(line) => {
                refuse!("{name}: the line {line:?} would end its section of the notebook; write it another way")
            }
            None => Ok(given),
        }
    };
    let (role, instructions) = (field("role", &asked.role)?, field("instructions", &asked.instructions)?);
    let rules = asked.rules.map(|rules| field("rules", &rules)).transpose()?;

    let mochi = tx.get::<Mochi>(agent_id)?;
    let mut list = List::of(tx, &mochi)?.unwrap_or(List::new(None, vec![]));
    let Some(at) = list.domains.iter().position(|entry| entry.notebook == notebook) else {
        refuse!("notebook: {notebook} is no domain of this mochi; agents.domains.list lists them")
    };
    if pass::writes(tx, agent_id)? || moves::leaving(tx, mochi.thread())?.is_some() {
        let why = format!("{}'s memory is being tidied or it is moving; save once that ends", mochi.name());
        return Err(refused(why, "busy", json!({})));
    }
    let own = routines::of(tx, agent_id)?;
    let before = domain(&mochi, list.domains[at].clone(), &own)?;
    if before.revision != expected_revision {
        let why = format!("notebook {notebook} changed since it was read; read it again before saving");
        return Err(refused(why, "changed", json!({ "field": "expectedRevision" })));
    }
    match before.problem {
        Some(Problem::Missing) => {
            let why = format!("a part of notebook {notebook} is gone, so its domain cannot be rewritten here");
            return Err(refused(why, "missing", json!({})));
        }
        Some(Problem::Shape) => {
            let why = format!(
                "notebook {notebook} no longer has the sections a merge writes (## Role, ## Instructions, ## Memory), so its domain cannot be rewritten here"
            );
            return Err(refused(why, "shape", json!({})));
        }
        None => {}
    }
    if rules.is_some() && before.rules.is_none() {
        refuse!("rules: notebook {notebook} has no brain rules");
    }
    rewrite(tx, &mochi, &list.domains[at], &role, &instructions, rules.as_deref())?;
    list.domains[at].name = name;
    list.domains[at].routine_ids = before.entry.routine_ids;
    disk::write_whole(&mochi.brain.join(FILE), list.text()?)?;
    tx.mochis_changed();
    domain(&mochi, list.domains.swap_remove(at), &own)
}

/// Writes the sections of a card over the notebooks that the domain has, and no more of them.
fn rewrite(
    tx: &mut Tx,
    mochi: &Mochi,
    entry: &Entry,
    role: &str,
    instructions: &str,
    rules: Option<&str>,
) -> Result<()> {
    let before = texts(mochi, entry)?;
    let body = joined(&before);
    let Some(sections) = Sections::of(&body) else { return Ok(()) };
    let headings: Vec<_> = before.iter().flatten().map(|text| parted(text).0.to_string()).collect();
    let body = sections.with(role, instructions, rules);
    let Some(mut texts) = over(&body, |at| headings.get(at).cloned()) else {
        let (long, max, count) =
            (body.chars().count(), headings.iter().map(|heading| room_under(heading)).sum::<usize>(), headings.len());
        let plural = if count == 1 { "" } else { "s" };
        let why = format!(
            "its domain would hold {long} characters, past the {max} its {count} notebook{plural} hold; shorten it"
        );
        return Err(refused(why, "full", json!({ "field": "instructions", "characters": long, "max": max })));
    };
    texts.extend(headings.iter().skip(texts.len()).map(|heading| under(heading, "")));
    for ((name, text), before) in std::iter::once(&entry.notebook).chain(&entry.parts).zip(texts).zip(before) {
        if before.as_ref() != Some(&text) {
            folder::write(tx, mochi, &format!("{FOLDER}/{name}.md"), &text)?;
        }
    }
    Ok(())
}
