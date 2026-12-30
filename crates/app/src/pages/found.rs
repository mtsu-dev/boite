//! What the search of the settings finds: the pages, their cards and their lines, by their words in any order.

use super::{
    FAMILIES, NOTHING, Page, accounts, archived, brain, browser, diagnostics, hooks, instructions, keyboard, limits,
    lines::CARDS, machines, mcp, reach, secrets, sights, telemetry, transcripts, usage,
};
use crate::{
    app::{Order, View},
    form::{Form, PAD},
    phone,
    sheet::{Look, press},
    spelling::{has, plain},
    texts::{CONNECT, MEMORY, PROJECTS, STATUS, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{CornerRadius, Id, Key, Sense, pos2, vec2};
use std::collections::HashSet;

/// The cards that are not of the table, and what is in them: the page, its name and the card it is in.
pub(super) const PLACES: [(Page, Text, Text); 29] = [
    (Page::Machines, CONNECT, CONNECT),
    (Page::Machines, machines::ADD, CONNECT),
    (Page::Machines, sights::SEEN, sights::SEEN),
    (Page::Machines, sights::NEVER, sights::NEVER),
    (Page::Machines, sights::NAMED, sights::NEVER),
    (Page::Advanced, reach::TAILNET, reach::TAILNET),
    (Page::Archived, archived::DELETED, archived::DELETED),
    (Page::Accounts, accounts::LOCAL, accounts::LOCAL),
    (Page::Accounts, limits::gateway::HEADING, limits::gateway::HEADING),
    (Page::Accounts, secrets::TITLE, secrets::TITLE),
    (Page::Keyboard, keyboard::FILE, keyboard::FILE),
    (Page::Brain, brain::CONNECT, brain::CONNECT),
    (Page::Brain, hooks::HEADING, hooks::HEADING),
    (Page::Brain, instructions::TITLE, instructions::TITLE),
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
    (Page::Resources, MEMORY, MEMORY),
    (Page::Diagnostics, STATUS, STATUS),
    (Page::Diagnostics, diagnostics::REPORT, STATUS),
    (Page::Diagnostics, diagnostics::LOG, diagnostics::LOG),
];

/// One of them, with the line or the card that it leads to.
struct Found {
    page: Page,
    name: &'static str,
    /// The card it is in, when that has another name.
    card: Option<&'static str>,
    goal: Option<&'static str>,
}

/// The settings whose words say what is looked for, in the place of the page: those whose own name does come first.
/// Enter opens the one at `at`, which the arrows and the pointer move, while the search `hears` the keys.
pub(super) fn show(form: &mut Form, (written, hears): (&str, bool), at: &mut usize) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let all = find(&form.view, &plain(written));
    let Some(last) = all.len().checked_sub(1) else {
        let said = set.line(set.words.say(NOTHING), Theme::text(Face::Text, TEXT_BODY, theme.muted), form.wide());
        let room = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 72.0), Sense::hover()).0;
        form.ui.painter().galley(room.center() - said.size() / 2.0, said, theme.muted);
        return;
    };
    *at = (*at).min(last);
    let pressed = |key| hears && form.ui.input(|input| input.key_pressed(key));
    let moved = match (pressed(Key::ArrowDown), pressed(Key::ArrowUp)) {
        (true, false) => Some(if *at == last { 0 } else { *at + 1 }),
        (false, true) => Some(at.checked_sub(1).unwrap_or(last)),
        _ => None,
    };
    *at = moved.unwrap_or(*at);
    let enter = pressed(Key::Enter);
    form.card("", |form| {
        for (nth, one) in all.iter().enumerate() {
            let is_chosen = line(form, one, (nth, last), at);
            if moved == Some(nth) {
                form.ui.scroll_to_cursor(None);
            }
            if is_chosen || enter && nth == *at {
                form.orders.push(Order::Setting(one.page, one.goal));
            }
        }
    });
}

/// One of them: its name, where it is, and that it leads there. Says whether it was clicked.
fn line(form: &mut Form, one: &Found, (nth, last): (usize, usize), at: &mut usize) -> bool {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let wide = form.wide();
    let name = set.text(one.name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), wide * 0.6);
    let rect = form.room((name.size().y + 18.0).max(40.0));
    let place = rect.expand2(vec2(PAD - 1.0, 0.0));
    let page = set.words.say(one.page.name());
    let trail = match one.card {
        _ if one.goal.is_none() => String::new(),
        Some(card) => format!("{page} · {card}"),
        None => page.into(),
    };
    let id = Id::unique(("found", one.page, one.name, one.goal));
    let pressed = press(form.ui, id, place, one.name, Look::Drawn, theme);
    // It goes where the pointer went, and stays where the arrows led while that rests.
    if pressed.hovered() && form.ui.input(|input| input.pointer.is_moving()) {
        *at = nth;
    }
    let round = |is_end| if is_end { RADIUS_LG - 1 } else { 0 };
    let (top, end) = (round(nth == 0), round(nth == last));
    let corners = CornerRadius { nw: top, ne: top, sw: end, se: end };
    let painter = form.ui.painter();
    if nth == *at {
        form.ui.ctx().accesskit_node_builder(id, |node| node.set_selected(true));
        painter.rect_filled(place, corners, theme.active);
        painter.with_clip_rect(place.with_max_x(place.left() + 2.0).intersect(painter.clip_rect())).rect_filled(
            place,
            corners,
            theme.accent,
        );
    } else if pressed.hovered() {
        painter.rect_filled(place, corners, theme.hover);
    }
    let middle = rect.center().y;
    let mark = set.icon(icon::CHEVRON_RIGHT, 15.0, theme.subtle);
    let start = rect.left() + name.size().x + 12.0;
    let room = rect.right() - mark.size().x - 12.0 - start;
    painter.galley(pos2(rect.right() - mark.size().x, middle - mark.size().y / 2.0), mark, theme.subtle);
    let trail = set.line(trail, Theme::text(Face::Text, TEXT_META, theme.muted), room.max(0.0));
    painter.galley(pos2(start, middle - trail.size().y / 2.0), trail, theme.muted);
    painter.galley(pos2(rect.left(), middle - name.size().y / 2.0), name, theme.foreground);
    pressed.clicked()
}

fn find(view: &View, sought: &str) -> Vec<Found> {
    let (words, is_phone) = (view.set.words, phone::is_on(view.set.ctx));
    let mut all: Vec<(bool, Found)> = Vec::new();
    let mut seen = HashSet::new();
    let mut look = |page: Page, name: Text, others: &[Option<Text>], card: Option<Text>, goal| {
        let page = page.at(is_phone);
        let name = words.say(name);
        let family = FAMILIES.iter().find(|(_, pages)| pages.contains(&page.at(false))).and_then(|(family, _)| *family);
        let own = plain(name);
        let is_named = has(&own, sought);
        let mut text = own;
        for other in others.iter().copied().chain([card, Some(page.name()), family]).flatten() {
            text.push(' ');
            text.push_str(&plain(words.say(other)));
        }
        if page.is_there(view) && has(&text, sought) && seen.insert((page, name)) {
            all.push((
                !is_named,
                Found { page, name, card: card.map(|card| words.say(card)).filter(|card| *card != name), goal },
            ));
        }
    };
    for page in FAMILIES.iter().flat_map(|(_, pages)| *pages) {
        look(*page, page.name(), &[], None, None);
    }
    for card in CARDS {
        let mut lines = card.lines.iter().filter(|line| line.is_there(view)).peekable();
        if let (Some(title), Some(first)) = (card.title, lines.peek()) {
            look(card.page, title, &[], None, Some(first.key));
        }
        lines.for_each(|line| look(card.page, line.name, &[line.about], card.title, Some(line.key)));
    }
    for (page, name, card) in PLACES {
        // A phone has it beside the archive.
        let page = if is_phone && card.0 == transcripts::TITLE.0 { Page::Archived } else { page };
        look(page, name, &[], Some(card), Some(card.0));
    }
    all.sort_by_key(|(is_other, _)| *is_other);
    all.into_iter().map(|(_, found)| found).collect()
}
