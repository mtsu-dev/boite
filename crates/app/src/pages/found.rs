//! What the search of the settings finds: the pages, their cards and their lines, by their words in any order.

use super::{
    FAMILIES, NOTHING, Page, accounts, archived, browser, diagnostics, hooks, keyboard, lines::CARDS, machines, mcp,
    reach, resources, secrets, sights, tab, tasks, telemetry, transcripts, usage,
};
use crate::{
    app::{Order, View},
    spelling::{has, plain},
    texts::{CONNECT, PROJECTS, STATUS, Text},
    theme::{Face, TEXT_META, Theme},
};
use egui::{Key, Sense, Ui, vec2};
use std::collections::HashSet;

/// The cards that are not of the table, and what is in them: the page, its name and the card it is in.
pub(super) const PLACES: [(Page, Text, Text); 27] = [
    (Page::Machines, CONNECT, CONNECT),
    (Page::Machines, machines::ADD, CONNECT),
    (Page::Machines, sights::SEEN, sights::SEEN),
    (Page::Machines, sights::NEVER, sights::NEVER),
    (Page::Machines, sights::NAMED, sights::NEVER),
    (Page::Advanced, reach::TAILNET, reach::TAILNET),
    (Page::Archived, archived::DELETED, archived::DELETED),
    (Page::Accounts, accounts::LOCAL, accounts::LOCAL),
    (Page::Accounts, secrets::TITLE, secrets::TITLE),
    (Page::Keyboard, keyboard::FILE, keyboard::FILE),
    (Page::Brain, hooks::HEADING, hooks::HEADING),
    (Page::Browser, browser::CARD, browser::CARD),
    (Page::Mcp, mcp::INSTALLED, mcp::INSTALLED),
    (Page::Mcp, mcp::CATALOG, mcp::CATALOG),
    (Page::Usage, usage::THREADS, usage::THREADS),
    (Page::Usage, PROJECTS, PROJECTS),
    (Page::Usage, usage::BREAKDOWN, usage::BREAKDOWN),
    (Page::Machines, machines::GROUP, machines::GROUP),
    (Page::General, telemetry::TITLE, telemetry::TITLE),
    (Page::General, telemetry::BASIC, telemetry::TITLE),
    (Page::General, telemetry::ENHANCED, telemetry::TITLE),
    (Page::General, transcripts::TITLE, transcripts::TITLE),
    (Page::Resources, resources::LIVE, resources::LIVE),
    (Page::Tasks, tasks::LOAD, tasks::LOAD),
    (Page::Diagnostics, STATUS, STATUS),
    (Page::Diagnostics, diagnostics::REPORT, STATUS),
    (Page::Diagnostics, diagnostics::LOG, diagnostics::LOG),
];

/// One of them, with the line or the card that it leads to.
struct Found {
    page: Page,
    name: &'static str,
    goal: Option<&'static str>,
}

/// The settings whose words say what is looked for: those whose own name does come first. Enter opens the first.
pub(super) fn show(ui: &mut Ui, view: &View, written: &str, orders: &mut Vec<Order>) {
    let words = view.set.words;
    let all = find(view, &plain(written));
    if all.is_empty() {
        let text = Theme::text(Face::Text, TEXT_META, view.set.theme.muted);
        let said = view.set.line(words.say(NOTHING), text, ui.available_width());
        let room = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover()).0;
        ui.painter().galley(room.min + vec2(10.0, 10.0), said, view.set.theme.muted);
    }
    let enter = ui.input(|input| input.key_pressed(Key::Enter));
    for (nth, Found { page, name, goal }) in all.into_iter().enumerate() {
        let under = goal.map(|_| words.say(page.name()));
        if tab(ui, view, page.icon(), (name, under), false, (page, name, goal)) || (enter && nth == 0) {
            orders.push(Order::Setting(page, goal));
        }
    }
}

fn find(view: &View, sought: &str) -> Vec<Found> {
    let words = view.set.words;
    let mut all: Vec<(bool, Found)> = Vec::new();
    let mut seen = HashSet::new();
    let mut look = |page: Page, name: Text, others: &[Option<Text>], goal| {
        let name = words.say(name);
        let family = FAMILIES.iter().find(|(_, pages)| pages.contains(&page)).and_then(|(family, _)| *family);
        let own = plain(name);
        let is_named = has(&own, sought);
        let mut text = own;
        for other in others.iter().copied().chain([Some(page.name()), family]).flatten() {
            text.push(' ');
            text.push_str(&plain(words.say(other)));
        }
        if has(&text, sought) && seen.insert((page, name)) {
            all.push((!is_named, Found { page, name, goal }));
        }
    };
    for page in FAMILIES.iter().flat_map(|(_, pages)| *pages) {
        look(*page, page.name(), &[], None);
    }
    for card in CARDS {
        let mut lines = card.lines.iter().filter(|line| line.is_there(view.store)).peekable();
        if let (Some(title), Some(first)) = (card.title, lines.peek()) {
            look(card.page, title, &[], Some(first.key));
        }
        lines.for_each(|line| look(card.page, line.name, &[line.about, card.title], Some(line.key)));
    }
    for (page, name, card) in PLACES {
        look(page, name, &[Some(card)], Some(card.0));
    }
    all.sort_by_key(|(is_other, _)| *is_other);
    all.into_iter().map(|(_, found)| found).collect()
}
