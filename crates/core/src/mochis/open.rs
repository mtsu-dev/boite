//! `OPEN.md`: what a mochi has in progress and what it waits for, one line each.
//!
//! A line that is no item, a title or a remark of its person, stays where it is. What is closed goes to the archive.

use super::{
    Mochi, called,
    folder::{self, ARCHIVE},
    schedule,
    words::{self, line, start, text},
};
use crate::{
    error::{Result, refuse},
    order,
    store::{Tx, View},
    token,
};
use api::{
    Time,
    notebooks::{
        AddItemParams, Added, CloseItemParams, Closed, Item, ItemState, Items, ListItemsParams, UpdateItemParams,
        Updated, Waits,
    },
};
use jiff::civil::Date;
use std::{
    mem::replace,
    path::{Path, PathBuf},
    time::Duration,
};

pub const FILE: &str = "OPEN.md";
pub const HEADER: &str =
    "# Open items\n\nWhat is in progress or waiting, one line each. Closed items move to memories-archive.md.\n\n";
/// The most a list keeps.
pub const ITEMS: usize = 40;
pub const CHARACTERS: usize = 8_000;
pub const TEXT: usize = 300;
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
    let AddItemParams { text, due, blocked_by, see, .. } = asked;
    let item =
        list.add(Item { due, blocked_by, see, ..blank("", asked.waits.map_or(ItemState::Doing, state), text) })?;
    let (path, count) = list.save(tx, &mochi)?;
    Ok(Added { item, path, count })
}

pub fn update(tx: &mut Tx, asked: UpdateItemParams) -> Result<Updated> {
    let mochi = called(tx, asked.who)?;
    let mut list = List::of(&mochi)?;
    let UpdateItemParams { text, waits, due, blocked_by, see, .. } = asked;
    if text.is_none() && waits.is_none() && due.is_none() && blocked_by.is_none() && see.is_none() {
        refuse!("agents.open.update: give the new text, waits, due, blockedBy or see");
    }
    let before = list.find(&asked.id)?.1;
    let item = list.update(Item {
        text: text.unwrap_or(before.text),
        state: waits.map_or(before.state, |waits| waits.map_or(ItemState::Doing, state)),
        due: due.unwrap_or(before.due),
        blocked_by: blocked_by.unwrap_or(before.blocked_by),
        see: see.unwrap_or(before.see),
        ..before
    })?;
    let (path, _) = list.save(tx, &mochi)?;
    Ok(Updated { item, path })
}

pub fn close(tx: &mut Tx, asked: CloseItemParams) -> Result<Closed> {
    let mochi = called(tx, asked.who)?;
    let mut list = List::of(&mochi)?;
    let how = text("reason", &asked.reason.unwrap_or_default(), FIELD, false)?;
    let (item, line) = list.close(&asked.id, &how)?;
    // Kept first: between the two writes it is twice there, and never lost.
    let archive = folder::put_away(tx, &mochi, &[line])?;
    let (_, count) = list.save(tx, &mochi)?;
    Ok(Closed { item, archive: archive.to_string_lossy().into_owned(), count })
}

/// The ids of what waits for its person.
pub fn waiting(folder: &Path) -> Result<Vec<String>> {
    let items = items(&folder::file(&folder.join(FILE))?);
    Ok(items.into_iter().filter(|item| item.state == ItemState::WaitsUser).map(|item| item.id).collect())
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
    format!("## Open items\n{}", shown(items, &schedule::today(), SHOWN))
}

/// Where the list is, and what of it a brief begins with: what is due, waits or is blocked.
pub fn first(folder: &Path) -> Result<Option<(String, String)>> {
    const BRIEF: usize = 1_500;
    let (path, today) = (folder.join(FILE), schedule::today());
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
    order::by_key(&mut items, |item| rank(item, today));
    let lines: Vec<_> = items.iter().map(|item| in_context(item, today)).collect();
    words::list(&lines, most, "more: boite mochi open")
}

fn in_context(item: &Item, today: &str) -> String {
    let opened = if item.opened.is_empty() { String::new() } else { format!("{} ", item.opened) };
    let state = if item.state == ItemState::Doing { String::new() } else { format!("{}: ", named(item.state)) };
    let when = match item.due.as_deref() {
        Some(due) if due < today => ", overdue",
        Some(due) if due == today => ", today",
        _ => "",
    };
    format!("- [{}] {opened}{state}{}{}", item.id, item.text, fields(item, when))
}

/// The file while it is changed.
#[derive(Clone)]
pub struct List {
    lines: Vec<String>,
    path: PathBuf,
    /// What it held.
    before: String,
}

impl List {
    pub fn of(mochi: &Mochi) -> Result<Self> {
        let path = mochi.brain.join(FILE);
        let before = folder::held(&path)?.filter(|file| !file.is_empty()).unwrap_or_else(|| HEADER.into());
        let lines = before.strip_suffix('\n').unwrap_or(&before).split('\n').map(Into::into).collect();
        Ok(Self { lines, path, before })
    }

    pub fn find(&self, id: &str) -> Result<(usize, Item)> {
        let found = self.lines.iter().enumerate().filter_map(|(at, line)| Some((at, parsed(line)?)));
        if let Some(found) = found.clone().find(|(_, item)| item.id == id.trim()) {
            return Ok(found);
        }
        let known = found.map(|(_, item)| item.id).collect::<Vec<_>>().join(", ");
        let known = if known.is_empty() { known } else { format!(": {known}") };
        refuse!("no item {} in {}; boite mochi open lists them{known}", id.trim(), self.path.display());
    }

    /// Whether one says this already.
    pub fn says(&self, text: &str) -> bool {
        self.lines.iter().filter_map(|line| parsed(line)).any(|item| item.text == text)
    }

    /// Puts a new one after the last.
    pub fn add(&mut self, item: Item) -> Result<Item> {
        let today = schedule::today();
        let item = checked(Item { id: self.new_id()?, opened: today.clone(), changed: today, ..item })?;
        let last = self.lines.iter().rposition(|line| parsed(line).is_some());
        self.lines.insert(last.map_or(self.lines.len(), |last| last + 1), written(&item));
        Ok(item)
    }

    /// Gives one its new text and fields. It is no longer one that nobody looks at.
    pub fn update(&mut self, item: Item) -> Result<Item> {
        let (at, _) = self.find(&item.id)?;
        let item = checked(Item { changed: schedule::today(), stale: None, ..item })?;
        self.lines[at] = written(&item);
        Ok(item)
    }

    /// Takes one out, and gives it with its line for the archive.
    pub fn close(&mut self, id: &str, how: &str) -> Result<(Item, String)> {
        let (at, item) = self.find(id)?;
        self.lines.remove(at);
        let kept = Item { changed: String::new(), stale: None, ..item.clone() };
        let how = if how.is_empty() { String::new() } else { format!(" | closed: {}", plain(how)) };
        Ok((item, format!("- {} closed {}{how}", schedule::today(), &written(&kept)[2..])))
    }

    /// Marks those that nobody touched for so long, and names them with the day since when. One is left as it is when a
    /// full list has no room for the mark: nothing else that was to be written is lost for it.
    pub fn mark_stale(&mut self, after: Duration) -> Vec<(String, String)> {
        let mut marked = vec![];
        for at in 0..self.lines.len() {
            let Some(item) = parsed(&self.lines[at]).filter(|item| item.stale.is_none()) else { continue };
            let since = touched(&item).to_string();
            if schedule::start_of(&since).is_none_or(|since| Time::now() - since <= after) {
                continue;
            }
            let id = item.id.clone();
            let line = replace(&mut self.lines[at], written(&Item { stale: Some(true), ..item }));
            if self.is_too_full() {
                self.lines[at] = line;
            } else {
                marked.push((id, since));
            }
        }
        marked
    }

    /// One that no item has, nor one that was closed.
    fn new_id(&self) -> Result<String> {
        let archive = folder::file(&self.path.with_file_name(ARCHIVE))?;
        Ok(new_id(&format!("{archive}\n{}", self.lines.join("\n"))))
    }

    /// Whether it holds more than it may. One that a person wrote beyond that may stay as it is, and get shorter.
    pub fn is_too_full(&self) -> bool {
        let is_over = |now: usize, was: usize, most: usize| now > was.max(most);
        let long = |file: &str| file.chars().count();
        // Written with an end of line, that a person may leave out.
        let (now, was) = (self.file(), format!("{}\n", self.before.strip_suffix('\n').unwrap_or(&self.before)));
        is_over(items(&now).len(), items(&was).len(), ITEMS) || is_over(long(&now), long(&was), CHARACTERS)
    }

    fn file(&self) -> String {
        self.lines.join("\n") + "\n"
    }

    /// What the file is to hold, if it changes.
    pub fn whole(&self) -> Result<Option<String>> {
        if self.is_too_full() {
            refuse!("{}", self.full());
        }
        let file = self.file();
        Ok((file != self.before).then_some(file))
    }

    /// Answers where it is and how many items it holds.
    fn save(&self, tx: &mut Tx, mochi: &Mochi) -> Result<(String, usize)> {
        if let Some(file) = self.whole()? {
            folder::write(tx, mochi, FILE, &file)?;
        }
        Ok((self.path.to_string_lossy().into_owned(), self.lines.iter().filter_map(|line| parsed(line)).count()))
    }

    fn full(&self) -> String {
        const CITED: usize = 5;
        let mut oldest = items(&self.before);
        let (count, long) = (oldest.len(), self.before.chars().count());
        let stale = match oldest.iter().filter(|item| item.stale.is_some()).count() {
            0 => String::new(),
            stale => format!(" {stale} marked stale: ask the user whether they still hold."),
        };
        order::by(&mut oldest, |a, b| touched(a).cmp(touched(b)).then(b.id.cmp(&a.id)));
        let cited = oldest.iter().take(CITED).map(|item| {
            let since =
                if item.changed.is_empty() { String::new() } else { format!(", unchanged since {}", item.changed) };
            format!("[{}] {}{since}: {}", item.id, named(item.state), start(&item.text, 80))
        });
        format!(
            "{} holds {count} items and {long} characters, past what the list keeps ({ITEMS} items, {CHARACTERS} characters); nothing was written.\nClose what is done or no longer followed (boite mochi open close <id> [how]), or merge related items (boite mochi open update <id> <text covering both>, then close the other).{stale}\nUnchanged the longest: {}",
            self.path.display(),
            cited.collect::<Vec<_>>().join("; ")
        )
    }
}

/// An id that a text does not have.
pub fn new_id(known: &str) -> String {
    loop {
        let id = token::id::<4>("").to_lowercase();
        if !known.contains(&format!("[{id}]")) {
            return id;
        }
    }
}

/// The day one changed last.
fn touched(item: &Item) -> &str {
    if item.changed.is_empty() { &item.opened } else { &item.changed }
}

fn state(waits: Waits) -> ItemState {
    match waits {
        Waits::User => ItemState::WaitsUser,
        Waits::Other => ItemState::WaitsOther,
    }
}

fn named(state: ItemState) -> &'static str {
    match state {
        ItemState::Doing => "doing",
        ItemState::WaitsUser => "waits user",
        ItemState::WaitsOther => "waits other",
    }
}

/// On one line, without the sign that parts the fields.
fn plain(text: &str) -> String {
    line(text).replace('|', "/")
}

/// An item as somebody gave it, within the bounds of its fields.
fn checked(item: Item) -> Result<Item> {
    let field = |name, given: &str, longest| text(name, given, longest, true).map(|text| plain(&text));
    let short = |name, given: Option<String>| given.map(|given| field(name, &given, FIELD)).transpose();
    let due = item.due.map(|due| due.trim().to_string());
    if due.as_ref().is_some_and(|due| !is_day(due)) {
        refuse!("due: expected a calendar day YYYY-MM-DD, such as 2026-12-24");
    }
    let (blocked_by, see) = (short("blockedBy", item.blocked_by)?, short("see", item.see)?);
    Ok(Item { text: field("text", &item.text, TEXT)?, due, blocked_by, see, ..item })
}

/// An item that nobody can be asked to make shorter, cut to those bounds.
pub fn bounded(item: Item) -> Item {
    let field = |given: &str, longest| start(&plain(given), longest);
    let short = |given: Option<String>| given.map(|given| field(&given, FIELD));
    Item { text: field(&item.text, TEXT), blocked_by: short(item.blocked_by), see: short(item.see), ..item }
}

fn is_day(day: &str) -> bool {
    day.len() == 10 && day.parse::<Date>().is_ok()
}

fn blank(id: &str, state: ItemState, text: String) -> Item {
    let (opened, changed) = (String::new(), String::new());
    Item { id: id.into(), state, text, opened, changed, due: None, blocked_by: None, see: None, stale: None }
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
        [ItemState::Doing, ItemState::WaitsUser, ItemState::WaitsOther].into_iter().find(|one| named(*one) == head)?;
    let mut fields = rest.strip_prefix(' ').filter(|_| is_id)?.split(" | ");
    let mut item = blank(id, state, fields.next()?.trim().into());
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
    let mut line = format!("- [{}] {}: {}", item.id, named(item.state), item.text);
    for (name, day) in [("opened", &item.opened), ("changed", &item.changed)] {
        if !day.is_empty() {
            line += &format!(" | {name} {day}");
        }
    }
    line + &fields(item, "")
}

/// What follows the text of an item, and `when` its day is.
fn fields(item: &Item, when: &str) -> String {
    let mut fields = item.due.as_ref().map_or(String::new(), |due| format!(" | due {due}{when}"));
    for (name, field) in [("blocked by", &item.blocked_by), ("see", &item.see)] {
        if let Some(field) = field {
            fields += &format!(" | {name}: {field}");
        }
    }
    if item.stale.is_some() {
        fields += " | stale";
    }
    fields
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
