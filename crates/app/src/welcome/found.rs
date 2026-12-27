//! The agents that the core found on this machine, in the tour, whose pictures are made up. One that needs a sign-in
//! opens its page.

use super::steps::row;
use crate::{
    app::Order,
    form::Form,
    logo,
    pages::{Page, accounts},
    sheet::{Look, meta, press},
    store::Store,
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    accounts::{Account, AccountStatus},
    providers::Provider,
};
use egui::{Id, Role, Sense, WidgetInfo, pos2};

pub(super) const HERE: Text = Text("On this computer", "Sur cet ordinateur");
const NONE: Text = Text("No agent found yet", "Aucun agent trouvé pour l'instant");
const SIGNED_IN: Text = Text("Signed in", "Connecté");
const SIGNED_OUT: Text = Text("Not signed in", "Non connecté");
const OPEN: Text = Text("Open Settings, Providers", "Ouvrir Réglages, Fournisseurs");

/// How many of them show.
const ROWS: usize = 4;
const TALL: f32 = 24.0;
/// The most that its state or its account takes.
const WHO: f32 = 190.0;

/// Those that are ready go before those that need something.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum State {
    SignedIn,
    Ready,
    SignedOut,
}

/// The account it is signed in with that has a name to show: its own login first, then any other.
fn signed_in<'a>(store: &'a Store, agent: &'a Provider) -> Option<&'a Account> {
    let ok = || accounts::own(store, agent).filter(|account| account.status == AccountStatus::Ok);
    let mut named = ok().filter(|account| account.identity.is_some());
    named.clone().find(|account| account.isolation_dir.is_none()).or_else(|| named.next()).or_else(|| ok().next())
}

/// A name without the addresses in it, which a person beside the screen has no need to read.
fn veiled(name: &str) -> String {
    let word = |word: &str| if word.contains('@') { accounts::masked(word) } else { word.into() };
    name.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

fn found(store: &Store) -> Vec<(&Provider, State)> {
    let mut found: Vec<_> = store
        .providers
        .iter()
        .filter(|agent| agent.enabled)
        .filter_map(|agent| {
            let is_ok = signed_in(store, agent).is_some();
            let has = accounts::own(store, agent).next().is_some();
            (agent.available || has).then_some((
                agent,
                match () {
                    () if is_ok => State::SignedIn,
                    () if agent.available && accounts::is_free(store, agent) => State::Ready,
                    () => State::SignedOut,
                },
            ))
        })
        .collect();
    found.sort_by(|(_, one), (_, other)| one.partial_cmp(other).unwrap_or(std::cmp::Ordering::Equal));
    found
}

pub fn show(form: &mut Form) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let found = found(form.view.store);
    form.ui.add_space(8.0);
    let head = row(form, 21.0);
    let title = meta(set, words.say(HERE), theme.muted);
    let read = form.ui.interact(head, Id::unique("tour found"), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Heading, true, words.say(HERE)));
    form.ui.painter().galley(pos2(head.left(), head.center().y - title.size().y / 2.0), title, theme.muted);
    let more = found.len().saturating_sub(ROWS);
    if more > 0 {
        let mut right = head.right();
        let more = form.end(&mut right, head.center().y, (None, &format!("+{more}")), Look::Bare);
        if more.on_hover_text(words.say(OPEN)).clicked() {
            form.orders.push(Order::Setting(Page::Accounts, None));
        }
    }
    if found.is_empty() {
        line(form, None, words.say(NONE), State::SignedOut);
    }
    for (agent, state) in found.into_iter().take(ROWS) {
        line(form, Some(agent), &agent.name, state);
    }
}

fn line(form: &mut Form, agent: Option<&Provider>, name: &str, state: State) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let place = row(form, TALL);
    let middle = place.center().y;
    let said = match state {
        _ if agent.is_none() => "",
        State::SignedIn => words.say(SIGNED_IN),
        State::Ready => words.say(accounts::READY),
        State::SignedOut => words.say(SIGNED_OUT),
    };
    let whole = if said.is_empty() { name.to_string() } else { format!("{name}, {said}") };
    let mut uncovered = false;
    if state == State::SignedOut {
        let pressed = press(form.ui, Id::unique("tour agent").with(name), place, &whole, Look::Bare, theme);
        if pressed.on_hover_text(words.say(OPEN)).clicked() {
            if let Some(agent) = agent {
                accounts::open(form.ui.ctx(), &agent.id);
            }
            form.orders.push(Order::Setting(Page::Accounts, None));
        }
    } else {
        let read = form.ui.interact(place, Id::unique("tour agent").with(name), Sense::hover());
        read.widget_info(|| WidgetInfo::labeled(Role::Label, true, &whole));
        uncovered = read.hovered();
    }
    let mut left = place.left() + 4.0;
    if let Some(agent) = agent {
        logo::show(form.ui, set, &agent.id, &agent.name, pos2(left + 8.0, middle), 16.0);
        left += 24.0;
    }
    let who = agent.filter(|_| state == State::SignedIn).and_then(|agent| signed_in(form.view.store, agent));
    let who = who.and_then(|account| account.identity.as_deref());
    let said = who.map_or_else(|| said.into(), |who| if uncovered { who.into() } else { veiled(who) });
    let room = place.width() - if said.is_empty() { 40.0 } else { WHO + 30.0 };
    let galley = set.line(name, Theme::text(Face::Text, TEXT_META, theme.foreground), room);
    form.ui.painter().galley(pos2(left, middle - galley.size().y / 2.0), galley, theme.foreground);
    // What is ready has its sign before the words, what leads somewhere after them.
    let (said, right) = (set.line(said, Theme::text(Face::Text, TEXT_META, theme.muted), WHO), place.right() - 4.0);
    let (at, sign, ink) = if state == State::SignedOut {
        let sign = set.icon(icon::CHEVRON_RIGHT, 14.0, theme.muted);
        (right - sign.size().x, sign, theme.muted)
    } else {
        let sign = set.icon(icon::CHECK, 13.0, theme.success);
        (right - said.size().x - 4.0 - sign.size().x, sign, theme.success)
    };
    let end = if state == State::SignedOut { at - 8.0 } else { right };
    form.ui.painter().galley(pos2(at, middle - sign.size().y / 2.0), sign, ink);
    form.ui.painter().galley(pos2(end - said.size().x, middle - said.size().y / 2.0), said, theme.muted);
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_address_is_not_read_beside_its_agent() {
        assert_eq!(
            super::veiled("Somebody (some@where.example)"),
            "Somebody (\u{2022}\u{2022}\u{2022}\u{2022}@\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}.\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022})"
        );
        assert_eq!(super::veiled("Some team"), "Some team");
    }
}
