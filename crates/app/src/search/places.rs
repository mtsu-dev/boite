//! What the search finds besides conversations: the projects, the files of the one in view, the machines, what the
//! window can do and the colours it can wear.

use super::{Sought, placed};
use crate::{
    app::{HOME, Order, Seat, Shown, View},
    chords, home,
    kept::Looks,
    pages::{OURS, Page, colours, machines::MACHINES},
    palette::Line,
    panel::{EXPLORER, Surface, Wish},
    spelling::answers,
    texts::{ADD_PROJECT, COMMANDS, NEW_CONVERSATION, PROJECTS, Text},
    theme::{Theme, icon, palettes::PALETTES},
};
use api::{ProjectId, projects::Project};
use serde_json::{Value, json};

const THEMES: Text = Text("Color themes", "Thèmes de couleurs");
const THEME_WORDS: Text = Text("theme color colour palette scheme", "thème couleur couleurs palette");
const MACHINE_WORDS: Text =
    Text("machine computer server rename updates", "machine ordinateur serveur renommer mises à jour");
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

/// Where a new conversation can go, under the name of each machine when there are several.
pub fn homes<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let all = view.machines;
    let of_one = |view: View<'a>| {
        let own = known(&view, written).map(|of| project(of, Order::Back)).collect();
        let group = if all.is_several() { all.name(view.seat) } else { "" };
        home::places(&view, own, written).into_iter().map(move |line| Line { group, ..line })
    };
    let new = Line { title: view.set.words.say(ADD_PROJECT), order: Order::Browse(None), ..Line::default() };
    everywhere(view).flat_map(of_one).chain([new]).collect()
}

/// The projects by their names, each with its conversations. One that is named so comes before one that is only in a
/// folder named so.
pub fn projects<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let group = view.set.words.say(PROJECTS);
    let of_one = |view: View<'a>| {
        // The search goes there by itself, whichever machine it is on.
        let order = |of: &Project| Order::Seek(Sought::Within(view.seat, of.id));
        let line = |of| Line { group, order: order(of), ..placed(&view, project(of, Order::Back)) };
        known(&view, written).map(line).collect::<Vec<_>>()
    };
    let mut lines: Vec<_> = everywhere(view).flat_map(of_one).collect();
    lines.sort_by_key(|line| !answers(line.title, written));
    lines.truncate(MOST);
    lines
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
        Line { group, mark: icon::FILE, title, beside: folder, order, ..Line::default() }
    })
}

/// The machines of the person: this one, then those of its group, each with how it stands. Their page renames them and
/// brings their updates.
pub fn machines<'a>(view: &View<'a>, written: &str) -> Vec<Line<'a>> {
    let (words, all) = (view.set.words, view.machines);
    let line = |(seat, _)| Line {
        group: words.say(MACHINES),
        mark: icon::MONITOR,
        title: all.name(seat),
        last: words.say(if seat == HOME { OURS } else { all.reached(seat).word() }).to_string(),
        order: Order::Setting(Page::Machines, None),
        ..Line::default()
    };
    let is_it = |line: &Line| answer(line.title, MACHINE_WORDS, written);
    all.all().into_iter().map(line).filter(is_it).take(MOST).collect()
}

/// What the window can do, with the keys that do the same.
pub fn commands<'a>(view: &View<'a>, written: &str) -> impl Iterator<Item = Line<'a>> {
    let words = view.set.words;
    let here = matches!(view.shown, Shown::Thread(_));
    let offered = chords::ALL.iter().chain(chords::KEYLESS).filter(move |command| here || !command.here);
    let offered = offered.filter(|command| command.id != "palette" && answer("", command.name, written));
    offered.map(move |command| Line {
        group: words.say(COMMANDS),
        mark: command.mark,
        title: words.say(command.name),
        last: view.store.chords.label(command.id, words.french).unwrap_or_default(),
        order: Order::Run(command.id.into()),
        ..Line::default()
    })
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
