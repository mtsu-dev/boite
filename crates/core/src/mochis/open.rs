//! `OPEN.md`: what a mochi has in progress and what it waits for, one line each.
//!
//! A line that is no item, a title or a remark of its person, stays where it is. What is closed goes to the archive.

use super::{
    Mochi, called,
    folder::{self, ARCHIVE},
    profile::text,
    schedule,
};
use crate::{
    error::{Result, refuse},
    store::{Tx, View},
};
use api::{
    Time,
    notebooks::{
        AddItemParams, Added, CloseItemParams, Closed, Item, ItemState, Items, ListItemsParams, UpdateItemParams,
        Updated, Waits,
    },
};
use jiff::civil::Date;
use std::{cmp::Reverse, path::Path};

pub const FILE: &str = "OPEN.md";
const HEADER: &str =
    "# Open items\n\nWhat is in progress or waiting, one line each. Closed items move to memories-archive.md.\n\n";
/// The most a list keeps.
const ITEMS: usize = 40;
const CHARACTERS: usize = 8_000;
const TEXT: usize = 300;
const FIELD: usize = 200;
/// The characters of it that a session begins with.
const SHOWN: usize = 2_500;

pub fn list(view: &View, asked: ListItemsParams) -> Result<Items> {
    let mochi = called(view, asked.who)?;
    let path = mochi.brain.join(FILE);
    let mut items = items(&folder::file(&path)?);
    let waits = |item: &Item| item.state == ItemState::WaitsUser;
    let (count, waiting) = (items.len(), items.iter().filter(|item| waits(item)).count());
    if asked.waiting == Some(true) {
        items.retain(waits);
    }
    Ok(Items { exists: path.exists(), path: path.to_string_lossy().into_owned(), items, count, waiting })
}

pub fn add(tx: &mut Tx, asked: AddItemParams) -> Result<Added> {
    let mochi = called(tx, asked.who)?;
    let mut list = List::of(&mochi)?;
    let today = schedule::today();
    let item = Item {
        id: list.new_id()?,
        state: asked.waits.map_or(ItemState::Doing, state),
        text: field("text", &asked.text, TEXT)?,
        opened: today.clone(),
        changed: today,
        due: asked.due.map(|due| day(&due)).transpose()?,
        blocked_by: asked.blocked_by.map(|by| field("blockedBy", &by, FIELD)).transpose()?,
        see: asked.see.map(|see| field("see", &see, FIELD)).transpose()?,
        stale: None,
    };
    list.put(&item);
    let (path, count) = list.save(tx, &mochi)?;
    Ok(Added { item, path, count })
}

pub fn update(tx: &mut Tx, asked: UpdateItemParams) -> Result<Updated> {
    let mochi = called(tx, asked.who)?;
    let mut list = List::of(&mochi)?;
    let UpdateItemParams { text, waits, due, blocked_by, see, .. } = &asked;
    if text.is_none() && waits.is_none() && due.is_none() && blocked_by.is_none() && see.is_none() {
        refuse!("agents.open.update: give the new text, waits, due, blockedBy or see");
    }
    let (at, before) = list.find(&asked.id)?;
    // Who waits for an item heard of it: it is no longer one that nobody looks at.
    let mut item = Item { changed: schedule::today(), stale: None, ..before };
    if let Some(text) = asked.text {
        item.text = field("text", &text, TEXT)?;
    }
    if let Some(waits) = asked.waits {
        item.state = waits.map_or(ItemState::Doing, state);
    }
    if let Some(due) = asked.due {
        item.due = due.map(|due| day(&due)).transpose()?;
    }
    if let Some(by) = asked.blocked_by {
        item.blocked_by = by.map(|by| field("blockedBy", &by, FIELD)).transpose()?;
    }
    if let Some(see) = asked.see {
        item.see = see.map(|see| field("see", &see, FIELD)).transpose()?;
    }
    list.lines[at] = written(&item);
    let (path, _) = list.save(tx, &mochi)?;
    Ok(Updated { item, path })
}

pub fn close(tx: &mut Tx, asked: CloseItemParams) -> Result<Closed> {
    let mochi = called(tx, asked.who)?;
    let mut list = List::of(&mochi)?;
    let reason = asked.reason.map(|reason| text("reason", &reason, FIELD, false)).transpose()?.unwrap_or_default();
    let (at, item) = list.find(&asked.id)?;
    let line = list.close(at, item.clone(), &reason);
    // Kept first: between the two writes it is twice there, and never lost.
    let archive = folder::put_away(tx, &mochi, &[line])?;
    let (_, count) = list.save(tx, &mochi)?;
    Ok(Closed { item, archive: archive.to_string_lossy().into_owned(), count })
}

/// What a session begins with of it: first what is due, then what waits for its person, then for others.
pub fn section(folder: &Path) -> String {
    let items = match folder::file(&folder.join(FILE)) {
        Ok(file) => items(&file),
        Err(error) => return format!("## Open items\nYour open list cannot be read: {}", error.problem().message),
    };
    if items.is_empty() {
        return String::new();
    }
    format!("## Open items\n{}", shown(items, &schedule::day_of(Time::now()), SHOWN))
}

/// Where the list is, and what of it a brief begins with: what is due, waits or is blocked.
pub fn first(folder: &Path) -> Result<Option<(String, String)>> {
    const BRIEF: usize = 1_500;
    let (path, today) = (folder.join(FILE), schedule::day_of(Time::now()));
    let mut items = items(&folder::file(&path)?);
    items.retain(|item| rank(item, &today).0 < 3);
    let path = path.to_string_lossy().into_owned();
    Ok((!items.is_empty()).then(|| (path, shown(items, &today, BRIEF))))
}

/// The smallest presses most.
fn rank(item: &Item, today: &str) -> (u8, Option<String>) {
    let is_due = |item: &Item| item.due.as_deref().is_some_and(|due| due <= today);
    match item.state {
        _ if is_due(item) => (0, item.due.clone()),
        ItemState::WaitsUser => (1, None),
        ItemState::WaitsOther => (2, None),
        ItemState::Doing if item.blocked_by.is_some() => (2, None),
        ItemState::Doing => (3, None),
    }
}

fn shown(mut items: Vec<Item>, today: &str, most: usize) -> String {
    items.sort_by_key(|item| rank(item, today));
    let (mut lines, mut size) = (vec![], 0);
    for item in &items {
        let line = in_context(item, today);
        size += line.chars().count() + 1;
        if size > most {
            lines.push(format!("{} more: boite mochi open", items.len() - lines.len()));
            break;
        }
        lines.push(line);
    }
    lines.join("\n")
}

fn in_context(item: &Item, today: &str) -> String {
    let mut line = format!("- [{}] ", item.id);
    if !item.opened.is_empty() {
        line += &format!("{} ", item.opened);
    }
    if item.state != ItemState::Doing {
        line += &format!("{}: ", words(item.state));
    }
    line += &item.text;
    if let Some(due) = &item.due {
        let when = if due.as_str() < today {
            ", overdue"
        } else if due == today {
            ", today"
        } else {
            ""
        };
        line += &format!(" | due {due}{when}");
    }
    if let Some(by) = &item.blocked_by {
        line += &format!(" | blocked by: {by}");
    }
    if let Some(see) = &item.see {
        line += &format!(" | see: {see}");
    }
    if item.stale.is_some() {
        line += " | stale";
    }
    line
}

/// The file while it is changed.
pub struct List {
    pub lines: Vec<String>,
    path: String,
    before: Vec<Item>,
    long: usize,
}

impl List {
    pub fn of(mochi: &Mochi) -> Result<Self> {
        let path = mochi.brain.join(FILE);
        let file = folder::file(&path)?;
        let file = if file.is_empty() { HEADER.into() } else { file };
        let lines = file.strip_suffix('\n').unwrap_or(&file).split('\n').map(Into::into).collect();
        let long = file.chars().count();
        Ok(Self { lines, path: path.to_string_lossy().into_owned(), before: items(&file), long })
    }

    /// After the last one.
    pub fn put(&mut self, item: &Item) {
        let last = self.lines.iter().rposition(|line| parsed(line).is_some());
        self.lines.insert(last.map_or(self.lines.len(), |last| last + 1), written(item));
    }

    /// Takes one out, and gives its line for the archive.
    pub fn close(&mut self, at: usize, item: Item, how: &str) -> String {
        self.lines.remove(at);
        let kept = Item { changed: String::new(), stale: None, ..item };
        let how = if how.is_empty() { String::new() } else { format!(" | closed: {}", plain(how)) };
        format!("- {} closed {}{how}", schedule::today(), &written(&kept)[2..])
    }

    pub fn find(&self, id: &str) -> Result<(usize, Item)> {
        let found = self.lines.iter().enumerate().filter_map(|(at, line)| Some((at, parsed(line)?)));
        if let Some(found) = found.clone().find(|(_, item)| item.id == id.trim()) {
            return Ok(found);
        }
        let known = found.map(|(_, item)| item.id).collect::<Vec<_>>().join(", ");
        let known = if known.is_empty() { known } else { format!(": {known}") };
        refuse!("no item {} in {}; boite mochi open lists them{known}", id.trim(), self.path);
    }

    /// One that no item has, nor one that was closed.
    pub fn new_id(&self) -> Result<String> {
        let archive = folder::file(&Path::new(&self.path).with_file_name(ARCHIVE))?;
        loop {
            let id = String::from_utf8_lossy(&api::random::<4>("")).to_lowercase();
            if !archive.contains(&format!("[{id}]"))
                && self.lines.iter().filter_map(|line| parsed(line)).all(|item| item.id != id)
            {
                return Ok(id);
            }
        }
    }

    /// What the file is to hold, and how many items that is. A list that is full may still get shorter.
    pub fn whole(&self) -> Result<(String, usize)> {
        let file = self.lines.join("\n") + "\n";
        let (count, long) = (items(&file).len(), file.chars().count());
        if long > self.long && (count > ITEMS || long > CHARACTERS) {
            refuse!("{}", self.full());
        }
        Ok((file, count))
    }

    /// Answers where it is and how many items it holds.
    fn save(&self, tx: &mut Tx, mochi: &Mochi) -> Result<(String, usize)> {
        let (file, count) = self.whole()?;
        folder::write(tx, mochi, FILE, &file)?;
        Ok((self.path.clone(), count))
    }

    fn full(&self) -> String {
        const CITED: usize = 5;
        let Self { path, before, long, .. } = self;
        let mut oldest: Vec<_> = before.iter().collect();
        oldest.sort_by_key(|item| {
            (if item.changed.is_empty() { &item.opened } else { &item.changed }, Reverse(&item.id))
        });
        let cited = oldest.iter().take(CITED).map(|item| {
            let since =
                if item.changed.is_empty() { String::new() } else { format!(", unchanged since {}", item.changed) };
            let text: String = item.text.chars().take(80).collect();
            format!("[{}] {}{since}: {text}", item.id, words(item.state))
        });
        let stale = before.iter().filter(|item| item.stale.is_some()).count();
        let stale = if stale == 0 {
            String::new()
        } else {
            format!(" {stale} marked stale: ask the user whether they still hold.")
        };
        format!(
            "{path} holds {} items and {long} characters, past what the list keeps ({ITEMS} items, {CHARACTERS} characters); nothing was written.\nClose what is done or no longer followed (boite mochi open close <id> [how]), or merge related items (boite mochi open update <id> <text covering both>, then close the other).{stale}\nUnchanged the longest: {}",
            before.len(),
            cited.collect::<Vec<_>>().join("; ")
        )
    }
}

fn state(waits: Waits) -> ItemState {
    match waits {
        Waits::User => ItemState::WaitsUser,
        Waits::Other => ItemState::WaitsOther,
    }
}

fn words(state: ItemState) -> &'static str {
    match state {
        ItemState::Doing => "doing",
        ItemState::WaitsUser => "waits user",
        ItemState::WaitsOther => "waits other",
    }
}

/// On one line, without the sign that parts the fields.
fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "/")
}

fn field(name: &str, given: &str, longest: usize) -> Result<String> {
    text(name, given, longest, true).map(|text| plain(&text))
}

/// One that nobody typed, with the bounds of one that somebody did.
pub fn checked(item: Item) -> Result<Item> {
    let short = |name, text: Option<String>| text.map(|text| field(name, &text, FIELD)).transpose();
    let (blocked_by, see) = (short("blockedBy", item.blocked_by)?, short("see", item.see)?);
    Ok(Item { text: field("text", &item.text, TEXT)?, blocked_by, see, ..item })
}

fn is_day(day: &str) -> bool {
    day.len() == 10 && day.parse::<Date>().is_ok()
}

fn day(day: &str) -> Result<String> {
    let day = day.trim();
    if !is_day(day) {
        refuse!("due: expected a calendar day YYYY-MM-DD, such as 2026-12-24");
    }
    Ok(day.into())
}

pub fn items(file: &str) -> Vec<Item> {
    file.lines().filter_map(parsed).collect()
}

/// A field that nobody knows joins the text, so that a line edited by hand loses nothing.
pub fn parsed(line: &str) -> Option<Item> {
    let (id, rest) = line.trim_end().strip_prefix("- [")?.split_once("] ")?;
    let is_id =
        (3..=12).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    let (head, rest) = rest.split_once(':')?;
    let state =
        [ItemState::Doing, ItemState::WaitsUser, ItemState::WaitsOther].into_iter().find(|one| words(*one) == head)?;
    let mut fields = rest.strip_prefix(' ').filter(|_| is_id)?.split(" | ");
    let text = fields.next()?.trim().to_string();
    let (opened, changed) = (String::new(), String::new());
    let mut item =
        Item { id: id.into(), state, text, opened, changed, due: None, blocked_by: None, see: None, stale: None };
    for field in fields.map(str::trim).filter(|field| !field.is_empty()) {
        let dated = field.split_once(' ').filter(|(_, day)| is_day(day));
        match (dated, field.split_once(": ")) {
            (Some(("opened", day)), _) => item.opened = day.into(),
            (Some(("changed", day)), _) => item.changed = day.into(),
            (Some(("due", day)), _) if item.due.is_none() => item.due = Some(day.into()),
            (_, Some(("blocked by", by))) => item.blocked_by = Some(by.trim().into()),
            (_, Some(("see", see))) => item.see = Some(see.trim().into()),
            _ if field == "stale" => item.stale = Some(true),
            _ => item.text += &format!(" / {field}"),
        }
    }
    Some(item)
}

pub fn written(item: &Item) -> String {
    let mut line = format!("- [{}] {}: {}", item.id, words(item.state), item.text);
    for (name, day) in [("opened", &item.opened), ("changed", &item.changed)] {
        if !day.is_empty() {
            line += &format!(" | {name} {day}");
        }
    }
    for (name, field) in [("due ", &item.due), ("blocked by: ", &item.blocked_by), ("see: ", &item.see)] {
        if let Some(field) = field {
            line += &format!(" | {name}{field}");
        }
    }
    if item.stale.is_some() {
        line += " | stale";
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_the_same_once_read_and_written() {
        let whole = "- [ab2c] waits user: Which colour? | opened 2026-12-01 | changed 2026-12-03 | due 2026-12-24 | blocked by: the printer | see: notes.md | stale";
        for (line, expected) in [
            (whole, Some(whole)),
            ("- [abc] doing: one", Some("- [abc] doing: one")),
            ("- [abc] doing: one | by hand | due soon", Some("- [abc] doing: one / by hand / due soon")),
            ("- [abc] doing: one | due 2026-02-31", Some("- [abc] doing: one / due 2026-02-31")),
            ("- [ab] doing: too short", None),
            ("- [abc] done: no such state", None),
            ("# Open items", None),
        ] {
            assert_eq!(parsed(line).as_ref().map(written).as_deref(), expected, "{line}");
        }
    }

    #[test]
    fn a_session_begins_with_what_presses_most() {
        let file = "- [aaa] doing: a\n- [bbb] waits other: b\n- [ccc] waits user: c | opened 2026-12-01\n- [ddd] doing: d | due 2026-12-24\n- [eee] doing: e | due 2026-12-23\n- [fff] doing: f | due 2027-01-01\n";
        let expected = "- [eee] e | due 2026-12-23, overdue\n- [ddd] d | due 2026-12-24, today\n- [ccc] 2026-12-01 waits user: c\n- [bbb] waits other: b\n- [aaa] a\n- [fff] f | due 2027-01-01";
        assert_eq!(shown(items(file), "2026-12-24", SHOWN), expected);
    }
}
