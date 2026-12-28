//! What the search finds besides conversations: the projects, the files of the one in view, the machines, the mochis and
//! the colours that the window can wear.

use super::{Sought, placed};
use crate::{
    app::{HOME, Order, Seat, Shown, View},
    home,
    kept::Looks,
    mochis::{MOCHIS, face},
    order::spoken,
    pages::{OURS, Page, colours, machines::MACHINES, roster::sign_of},
    palette::Line,
    panel::{EXPLORER, Surface, Wish},
    spelling::{answers, rank},
    texts::{ADD_PROJECT, NEW_CONVERSATION, PROJECTS, Text},
    theme::{Theme, icon, palettes::PALETTES},
};
use api::{ProjectId, projects::Project};
use serde_json::{Value, json};
use std::cmp::Reverse;

const THEMES: Text = Text("Color themes", "Thèmes de couleurs");
const THEME_WORDS: Text = Text("theme color colour palette scheme", "thème couleur couleurs palette");
const MACHINE_WORDS: Text =
    Text("machine computer server rename updates", "machine ordinateur serveur renommer mises à jour");
const CONVERSATIONS: Text = Text("Show conversations", "Voir les conversations");
const OPEN_FILE: Text = Text("Open file", "Ouvrir le fichier");
const OF_MACHINE: Text = Text("Machine settings", "Réglages machine");
const APPLIES: Text = Text("Apply theme", "Appliquer le thème");
/// How many mochis there are before anything is written, and how many answer.
const MET: [usize; 2] = [3, 6];
/// How many projects, machines or colours answer at most.
const MOST: usize = 8;

/// Whether the words are in a name, or in what else it is known by, in either language.
fn answer(name: &str, also: Text, written: &str) -> bool {
    answers(&[name, also.0, also.1].join(" "), written)
}

fn project<'a>(project: &'a Project, order: Order) -> Line<'a> {
    Line { project: Some(project), title: &project.name, beside: &project.path, order, ..Line::default() }
}

/// Those of the machine in view. Its name finds them too, when there are others.
fn known<'a>(view: &View<'a>, written: &str) -> impl Iterator<Item = &'a Project> {
    let shown = view.store.projects.iter().filter(|project| project.archived != Some(true));
    let machine = if view.machines.is_several() { view.machines.name(view.seat) } else { "" };
    shown.filter(move |project| answers(&format!("{} {} {machine}", project.name, project.path), written))
}

/// The machine in front, then the others.
fn everywhere<'a>(view: &View<'a>) -> impl Iterator<Item = View<'a>> {
    let view = *view;
    view.machines.stores().filter_map(move |(seat, _)| view.at(seat))
}

/// Where a new conversation can go, as the list has them: under the name of each machine when there are several, or all
/// in one list with the best first once something is written.
pub fn homes<'a>(view: &View<'a>, listed: &[(Seat, ProjectId)], written: &str) -> Vec<Line<'a>> {
    let (all, looks) = (view.machines, !written.is_empty());
    let of_one = |view: View<'a>| {
        let mut own: Vec<_> = known(&view, "").collect();
        own.sort_by_key(|of| listed.iter().position(|one| *one == (view.seat, of.id)).unwrap_or(usize::MAX));
        let own = own.into_iter().map(|of| project(of, Order::Back)).collect();
        let name = if all.is_several() { all.name(view.seat) } else { "" };
        let machine = (looks && all.is_several()).then(|| (sign_of(all, view.seat), name));
        let lines = home::places(&view, own).into_iter();
        lines.map(move |line| (name, Line { group: if looks { "" } else { name }, machine, ..line }))
    };
    let mut lines: Vec<_> = everywhere(view).flat_map(of_one).collect();
    if looks {
        let worth = |(machine, line): &(&str, Line)| {
            let folder = line.project.map_or("", |project| &*project.path);
            rank(&[(line.title, 0), (*machine, 5), (folder, 15)], written)
        };
        let mut ranked: Vec<_> = lines.into_iter().filter_map(|one| Some((Reverse(worth(&one)?), one))).collect();
        ranked.sort_by_key(|(worth, _)| *worth);
        lines = ranked.into_iter().map(|(_, one)| one).collect();
    }
    let new =
        Line { title: view.set.words.say(ADD_PROJECT), order: Order::Browse(None), apart: true, ..Line::default() };
    lines.into_iter().map(|(_, line)| line).chain([new]).collect()
}

/// The projects by their names, each with its conversations. One that is named so comes before one that is only in a
/// folder named so.
pub fn projects<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let group = view.set.words.say(PROJECTS);
    let of_one = |view: View<'a>| {
        // The search goes there by itself, whichever machine it is on.
        let order = |of: &Project| Order::Seek(Sought::Within(view.seat, of.id));
        let line =
            |of| Line { group, goes: CONVERSATIONS, order: order(of), ..placed(&view, project(of, Order::Back)) };
        known(&view, written).map(line).collect::<Vec<_>>()
    };
    let mut lines: Vec<_> = everywhere(view).flat_map(of_one).collect();
    lines.sort_by_key(|line| !answers(line.title, written));
    fewer(lines, MOST)
}

/// The way to one more conversation in the project that is looked in.
pub fn another<'a>(view: &View<'a>, (seat, of): (Seat, ProjectId), written: &str) -> Option<Line<'a>> {
    let order = Order::Show(Shown::Draft(of));
    let line = Line {
        mark: icon::PLUS,
        title: view.set.words.say(NEW_CONVERSATION),
        order: if seat == view.seat { order } else { order.on(seat) },
        ..Line::default()
    };
    answers(line.title, written).then_some(line)
}

/// The files, as the core ranked them. One opens beside the conversation.
pub fn files<'a>(view: &View<'a>, files: &'a [String]) -> impl Iterator<Item = Line<'a>> {
    let group = view.set.words.say(EXPLORER);
    files.iter().map(move |path| {
        let (folder, title) = path.rsplit_once(['/', '\\']).unwrap_or(("", path));
        let order = Order::Panel(Wish::Show(Surface::File(path.clone())));
        Line { group, goes: OPEN_FILE, mark: icon::FILE, title, beside: folder, order, ..Line::default() }
    })
}

/// As many as there is room for, and the first says how many more there are.
pub fn fewer(mut lines: Vec<Line>, most: usize) -> Vec<Line> {
    let more = lines.len().saturating_sub(most);
    lines.truncate(most);
    if let Some(first) = lines.first_mut() {
        first.more = more;
    }
    lines
}

/// The mochis of all the machines, the one that a person spoke to last first. One is found by its name, and opens where a
/// person talks to it.
pub fn mochis<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let words = view.set.words;
    let of_one = |view: View<'a>| {
        let known = view.store.mochis.iter().filter(|mochi| answers(&mochi.name, written));
        known.map(move |mochi| {
            let spoke = mochi.thread.and_then(|thread| view.store.thread(thread)).map_or(mochi.since, spoken);
            let line = Line {
                group: words.say(MOCHIS),
                face: Some((view.seat, &mochi.portrait)),
                title: &mochi.name,
                last: words.ago(spoke),
                state: mochi.state,
                order: face::open(mochi),
                ..Line::default()
            };
            (Reverse(spoke.0), placed(&view, line))
        })
    };
    let mut lines: Vec<_> = everywhere(view).flat_map(of_one).collect();
    lines.sort_by_key(|(spoke, _)| *spoke);
    fewer(lines.into_iter().map(|(_, line)| line).collect(), MET[usize::from(!written.is_empty())])
}

/// The machines of the person: this one, then those of its group, each with how it stands. Their page renames them and
/// brings their updates.
pub fn machines<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let (words, all) = (view.set.words, view.machines);
    let line = |(seat, _)| Line {
        group: words.say(MACHINES),
        goes: OF_MACHINE,
        mark: icon::MONITOR,
        title: all.name(seat),
        last: words.say(if seat == HOME { OURS } else { all.reached(seat).word() }).to_string(),
        order: Order::Setting(Page::Machines, None),
        ..Line::default()
    };
    let is_it = |line: &Line| answer(line.title, MACHINE_WORDS, written);
    fewer(all.all().into_iter().map(line).filter(is_it).collect(), MOST)
}

/// The colours the window can wear, each with a sample of them. One that is only dark takes the window into the night.
pub fn themes<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let words = view.set.words;
    let kept = view.store.settings.get("window").and_then(|window| window.get("look")).cloned().unwrap_or_default();
    let looks = serde_json::from_value::<Looks>(kept.clone()).unwrap_or_default();
    let dark = view.set.theme.is_dark();
    let worn = if dark { looks.dark } else { looks.light };
    let own = (colours::OWN, None, false);
    let others = PALETTES.iter().map(|one| (one.name, Some(one.colours(dark)), one.is_only_dark() && !dark));
    let line = |(name, colours, darkens): (Text, Option<_>, bool)| {
        let theme = Theme::chosen(colours, dark || darkens, looks.accent);
        let mut look = kept.clone();
        if darkens {
            look["theme"] = json!("dark");
        }
        look[if dark || darkens { "dark" } else { "light" }] = serde_json::to_value(colours).unwrap_or(Value::Null);
        Line {
            group: words.say(THEMES),
            goes: APPLIES,
            sample: Some([theme.background, theme.accent]),
            title: words.say(name),
            on: worn == colours,
            order: Order::Set("window.look", look),
            ..Line::default()
        }
    };
    [own]
        .into_iter()
        .chain(others)
        .filter(|(name, ..)| answer(words.say(*name), THEME_WORDS, written))
        .map(line)
        .collect()
}
