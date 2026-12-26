//! The open items of several mochis in one list.

use super::Old;
use crate::mochis::open::{self, CHARACTERS, HEADER, ITEMS, TEXT, new_id, parsed, written};
use crate::order;
use api::notebooks::{Item, ItemState};

pub struct Open {
    pub file: Option<String>,
    /// What the list has no room for, by mochi: it goes to the notebook of each.
    pub over: Vec<Vec<String>>,
    /// The lines that are no item, by mochi.
    pub notes: Vec<Vec<String>>,
}

impl Open {
    pub fn of(olds: &[Old]) -> Self {
        let is_note = |line: &&str| {
            !line.trim().is_empty()
                && parsed(line).is_none()
                && !HEADER.lines().any(|known| known.trim() == line.trim())
        };
        let notes = olds.iter().map(|old| old.open.lines().filter(is_note).map(Into::into).collect()).collect();
        let mut known: String = olds.iter().map(|old| old.archive.clone() + &old.open).collect();
        let (mut all, mut given, mut over) = (vec![], String::new(), vec![vec![]; olds.len()]);
        for (at, old) in olds.iter().enumerate() {
            for (line, item) in old.open.lines().filter_map(|line| Some((line.trim(), parsed(line)?))) {
                // One of another mochi may have its id already, in its list or among what it closed.
                let mark = format!("[{}]", item.id);
                let closed = |(other, old): (usize, &Old)| other != at && old.archive.contains(&mark);
                let is_taken = given.contains(&mark) || olds.iter().enumerate().any(closed);
                let id = if is_taken { new_id(&known) } else { item.id.clone() };
                given += &format!("[{id}]");
                known += &format!("[{id}]");
                let start = format!("{}: ", old.mochi.name());
                let text = if item.text.starts_with(&start) { item.text.clone() } else { start + &item.text };
                if text.chars().count() > TEXT {
                    over[at].push(line.to_string());
                } else {
                    all.push((at, line, Item { id, text, ..item }));
                }
            }
        }
        order::by_key(&mut all, |(at, _, item)| (rank(item.state), *at));
        let (mut file, mut count) = (HEADER.to_string(), 0);
        for (at, line, item) in all {
            let kept = written(&item);
            if count < ITEMS && file.chars().count() + kept.chars().count() < CHARACTERS {
                (file, count) = (file + &kept + "\n", count + 1);
            } else {
                over[at].push(line.into());
            }
        }
        Self { file: (count > 0).then_some(file), over, notes }
    }

    pub const FILE: &str = open::FILE;
}

/// What waits for the person comes first.
fn rank(state: ItemState) -> u8 {
    match state {
        ItemState::WaitsUser => 0,
        ItemState::Doing => 1,
        ItemState::WaitsOther => 2,
    }
}
