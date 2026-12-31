//! What opens over the window about a project shared with a contact: how it is shared and lent, or one of their
//! conversations, to read and to write to.

mod guard;
mod sharing;
mod tasks;
mod thread;

use super::{Hand, Wish, hand, is_on, listed, with};
use crate::{
    app::{Order, Shown, View},
    desk::sure::Sure,
    folders::{room, whole},
    form::{CONTROL, Form, page},
    sheet::{Look, Setter, icon_button, spinner},
    store::News,
    texts::{CLOSE, Text},
    theme::{Face, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::shared::{Connection, Revoke, RevokeParams, Scope, SharedThread, State, View as Shared};
use egui::{Context, Frame, Id, Label, Rect, Sense, Ui, pos2, vec2};
use std::collections::BTreeSet;

pub const WITH: Text = Text("With {}", "Avec {}");
const TABS: [(Tab, Text); 3] =
    [(Tab::Sharing, Text("Sharing", "Partage")), (Tab::Tasks, Text("Tasks", "Tâches")), (Tab::Guard, guard::GUARD)];
const REVOKE: Text = Text("Revoke access", "Révoquer l'accès");
const REVOKE_TITLE: Text = Text("Revoke this shared project?", "Révoquer ce projet partagé\u{a0}?");
const REVOKE_BODY: Text = Text(
    "Shared conversations close. Only this project's remote jobs are cancelled.",
    "Les conversations partagées se ferment. Seules les tâches distantes de ce projet sont annulées.",
);
const WIDE: f32 = 700.0;
const TALL: f32 = 640.0;
/// How tall it is at least: one that has less room scrolls.
const LEAST: f32 = 300.0;
const HEAD: f32 = 60.0;

#[derive(Clone)]
pub enum Over {
    Project(Scope),
    Thread(Scope, Box<SharedThread>),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Sharing,
    Tasks,
    Guard,
}

/// What a person has in hand there, and what was asked for them.
#[derive(Clone, Default)]
pub struct Held {
    pub on: Option<Over>,
    tab: Tab,
    sharing: sharing::Held,
    tasks: tasks::Held,
    guard: guard::Held,
    thread: thread::Held,
}

impl Held {
    /// The core was away: what was asked of it before then has no answer.
    pub fn asks_again(&mut self) {
        self.sharing = sharing::Held::default();
        self.tasks.asks_again();
        self.guard.asks_again();
    }
}

impl Over {
    const fn scope(&self) -> &Scope {
        match self {
            Self::Project(scope) | Self::Thread(scope, _) => scope,
        }
    }
}

/// The word for how one stands.
pub const fn state(state: State) -> Text {
    match state {
        State::Pending => Text("Waiting for consent", "En attente du consentement"),
        State::Active => Text("Shared", "Partagé"),
        State::Declined => Text("Declined", "Refusé"),
        State::Revoked => Text("Access revoked", "Accès révoqué"),
    }
}

pub fn open(ctx: &Context, over: Over) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Hand>(hand()).over.on = Some(over));
}

/// Hears of the one that a change of it answers.
fn changed(id: &str, view: Shared) -> News {
    News::People(super::Heard::Shares(Box::new(super::shares::Said::One(id.into(), Ok(view)))))
}

pub fn show(ui: &Ui, view: &View, orders: &mut Vec<Order>) {
    let ctx = ui.ctx();
    let looked = &view.store.people.shares.over;
    if view.shown != Shown::People && !view.store.people.shares.page.is_empty() {
        orders.push(Order::People(Wish::Page(BTreeSet::new())));
    }
    let is_open = ctx.data_mut(|data| data.get_temp_mut_or_default::<Hand>(hand()).over.on.is_some());
    if !is_open || !is_on(view.store) {
        if looked.is_some() {
            orders.push(Order::People(Wish::Looks(None)));
        }
        return;
    }
    with(ctx, |hand| {
        hand.fresh(view.store);
        let Some(over) = hand.over.on.clone() else { return };
        if looked.as_ref() != Some(over.scope()) {
            orders.push(Order::People(Wish::Looks(Some(over.scope().clone()))));
        }
        let theme = view.set.theme;
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(0).fill(theme.background);
        let room = room(ctx);
        let size = vec2(WIDE.min(room.x), room.y.clamp(LEAST, TALL));
        let shown = whole(ui, Id::unique("shared project"), frame, |ui| {
            let area = ui.allocate_exact_size(size, Sense::hover()).0;
            let (top, rest) = area.split_top_bottom_at_y(area.top() + HEAD);
            ui.painter().hline(top.x_range(), top.bottom(), Theme::hairline(theme.border));
            let closes = head(ui, view, top, &over);
            match &over {
                Over::Project(scope) => project(ui, view, rest, (hand, scope), orders),
                Over::Thread(scope, thread) => thread::show(ui, view, rest, (hand, scope, thread), orders),
            }
            closes
        });
        if shown.inner || shown.should_close() {
            hand.over.on = None;
        }
    });
}

/// What it is of, and the way out.
fn head(ui: &mut Ui, view: &View, place: Rect, over: &Over) -> bool {
    let (set, words, theme) = (view.set, view.set.words, view.set.theme);
    let open = view.store.people.shares.open(&over.scope().shared_project_id);
    let one = open.and_then(|open| open.view.as_ref());
    let contact = one.map_or("", |one| &one.contact.name);
    let offline = one.is_some_and(|one| one.connection != Connection::Connected).then(|| words.say(listed::OFFLINE));
    let (title, under) = match over {
        Over::Project(_) => {
            let title = if contact.is_empty() { String::new() } else { format!(" · {contact}") };
            let stands = one.map(|one| words.say(state(one.shared.state)));
            (
                format!("{}{title}", words.say(listed::HEADING)),
                [stands.map(String::from), offline.map(String::from), None],
            )
        }
        Over::Thread(_, thread) => {
            let of = [Some(words.fill(WITH, contact)), Some(thread.machine.clone()), Some(thread.agent.agent.clone())];
            (thread.agent.title.clone(), of)
        }
    };
    let under: Vec<_> = under.into_iter().flatten().filter(|part| !part.is_empty()).collect();
    let wide = place.width() - 84.0;
    let title = set.line(title, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), wide);
    let under = set.line(under.join(" · "), Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let above = place.center().y - (title.size().y + under.size().y) / 2.0;
    for (galley, at) in [(title.clone(), above), (under, above + title.size().y)] {
        let spot = Rect::from_min_size(pos2(place.left() + 20.0, at), galley.size());
        ui.put(spot, Label::new(galley).selectable(false));
    }
    let center = pos2(place.right() - 26.0, place.center().y);
    icon_button(ui, set, center, icon::CLOSE, 16.0, words.say(CLOSE), true)
}

/// Words alone in the middle: it is not there yet, or is no more.
fn alone(ui: &mut Ui, set: &Setter, place: Rect, said: Option<(&str, bool)>) {
    let Some((text, is_wrong)) = said else { return spinner(ui, place.center(), 8.0, set.theme.muted) };
    let ink = if is_wrong { set.theme.danger } else { set.theme.muted };
    let said = set.text(text, Theme::text(Face::Text, TEXT_META, ink), place.width() - 60.0);
    ui.put(Rect::from_center_size(place.center(), said.size()), Label::new(said).selectable(false));
}

fn project(ui: &mut Ui, view: &View, place: Rect, (hand, scope): (&mut Hand, &Scope), orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let open = view.store.people.shares.open(&scope.shared_project_id);
    let refused = open.and_then(|open| open.refused.as_deref());
    let Some((open, one)) = open.and_then(|open| Some((open, open.view.as_ref()?))) else {
        return alone(ui, set, place, refused.map(|why| (why, true)));
    };
    if one.shared.state != State::Active {
        return alone(ui, set, place, Some((words.say(state(one.shared.state)), false)));
    }
    let held = &mut hand.over;
    page(ui, *view, (place, f32::INFINITY, ("shared", held.tab as u8)), (&mut hand.shared, orders), |form| {
        let tabs = TABS.map(|(tab, name)| (tab, words.say(name).to_string()));
        if let Some(tab) = form.tabs(words.say(listed::HEADING), &tabs, held.tab) {
            held.tab = tab;
        }
        if let Some(why) = refused {
            form.note(why, set.theme.danger);
        }
        match held.tab {
            Tab::Sharing => {
                sharing::show(form, &mut held.sharing, (scope, one));
                revokes(form, scope);
            }
            Tab::Tasks => tasks::show(form, &mut held.tasks, (open, one)),
            Tab::Guard => guard::show(form, &mut held.guard, (open, one)),
        }
    });
}

/// The end of it, which cancels what the other side has done here.
fn revokes(form: &mut Form, scope: &Scope) {
    let words = form.view.set.words;
    form.card("", |form| {
        let rect = form.room(CONTROL + 20.0);
        let mut left = rect.left();
        if !form.start(&mut left, rect.center().y, (None, words.say(REVOKE)), Look::Outline).clicked() {
            return;
        }
        let id = scope.shared_project_id.clone();
        let params = RevokeParams { shared_project_id: id.clone(), request_id: super::chat::new_id() };
        let does = Order::ask::<Revoke>(params, move |view| changed(&id, view));
        let (title, body) = (words.say(REVOKE_TITLE).into(), words.say(REVOKE_BODY).into());
        form.orders.push(Order::Sure(Box::new(Sure::of(title, body, REVOKE, does))));
    });
}
