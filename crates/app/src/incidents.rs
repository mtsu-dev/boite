//! What went wrong in the projects of the machines that answer: who saw it, who is on it and how it ended. A person reads it all on
//! one page, reports what they see, takes one and says how it was fixed.

mod detail;
mod list;
mod new;
mod register;

pub use list::status;
pub use register::{Register, sort};

use crate::{
    app::{Machines, Order, Reached, Seat, Shown, View},
    form::{self, Form, WIDE, Written},
    sheet::{Look, press},
    store::{Change, News, Store},
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_BODY, Theme, icon},
};
use api::{
    ProjectId,
    incidents::{Create, Created, Incident, List, ListParams, Priority, Scope},
};
use egui::{Context, Id, Rect, Sense, Ui, pos2, vec2};
use new::New;
use register::{Filter, Stand};
use std::{collections::HashMap, mem};

pub const INCIDENTS: Text = Text("Incidents", "Incidents");
const TWICE: Text =
    Text("Already reported as !{}: counted once more", "Déjà signalé comme !{} : compté une fois de plus");

/// The page is as wide as this to have the list beside the one that is open.
const TWO: f32 = 790.0;
const WIDEST: f32 = 1160.0;

/// A project, and the machine that has it.
type Place = (Seat, ProjectId);
/// One of its incidents, by its number.
type Key = (Seat, ProjectId, u32);

/// What a person has open on the page.
#[derive(Clone, Default)]
struct Hand {
    filter: Filter,
    open: Option<Key>,
    /// What they report, and whether it shows: it stays until the core has it or they give it up.
    new: New,
    reports: bool,
    /// Why one is over, or is back: what they began to say of each.
    asks: HashMap<Key, Why>,
    /// The number of the one that already said what they reported.
    twice: Option<u32>,
    written: Written,
}

#[derive(Clone, PartialEq, Eq)]
enum Why {
    Resolve(String),
    Reopen(String),
}

fn hand() -> Id {
    Id::unique("incidents")
}

/// Whether the person turned them on.
pub fn is_on(store: &Store) -> bool {
    store.settings.get("incidents").is_some_and(|on| on == true)
}

/// The way to the page, above the projects.
pub fn entry(ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
    if !is_on(view.store) {
        return;
    }
    let (set, theme) = (view.set, view.set.theme);
    let place =
        ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover()).0.with_max_y(ui.cursor().top() - 10.0);
    let here = view.shown == Shown::Incidents;
    if here {
        ui.painter().rect_filled(place, RADIUS_MD, theme.accent_soft);
    }
    let name = set.words.say(INCIDENTS);
    if press(ui, Id::unique("incidents entry"), place, name, Look::Bare, theme).clicked() {
        orders.push(if here { Order::Back } else { Order::Show(Shown::Incidents) });
    }
    let sign = set.icon(icon::SIREN, 16.0, theme.muted);
    ui.painter().galley(pos2(place.left() + 20.0, place.center().y) - sign.size() / 2.0, sign, theme.muted);
    let said = set.line(name, Theme::text(Face::Text, TEXT_BODY, theme.foreground), place.width());
    ui.painter().galley(pos2(place.left() + 38.0, place.center().y - said.size().y / 2.0), said, theme.foreground);
}

/// Asks for those of each project: the core says them one project at a time.
pub fn ask(projects: &[ProjectId], link: &crate::link::Link) {
    for &project in projects {
        let params = ListParams { scope: of(project), ..ListParams::default() };
        link.latest::<List>(project.to_string(), params, move |answer| {
            News::Store(Change::Incidents(project, answer.ok().map(|listed| listed.incidents)))
        });
    }
}

/// The machines whose incidents are on the page: those that answer and have them turned on. The one in front always is.
fn boards(all: Machines<'_>) -> Vec<(Seat, &Store)> {
    let mut boards = all.all();
    boards.retain(|(seat, store)| *seat == all.front || is_on(store) && all.reached(*seat) == Reached::Ready);
    boards
}

const fn of(project: ProjectId) -> Scope {
    Scope { thread_id: None, project_id: Some(project) }
}

/// Goes to one of a project, or to all of them.
pub fn go(ctx: &Context, (seat, project): (Seat, ProjectId), incident: Option<u32>) {
    ctx.data_mut(|data| {
        let hand = data.get_temp_mut_or_default::<Hand>(hand());
        // The filters of an earlier visit would hide it.
        hand.filter = Filter { project: Some((seat, project)), stand: Stand::All, ..Filter::default() };
        (hand.open, hand.reports) = (incident.map(|id| (seat, project, id)), false);
    });
}

/// Steps back inside the page. Says whether there was somewhere to go back to.
pub fn back(ctx: &Context) -> bool {
    ctx.data_mut(|data| {
        let hand = data.get_temp_mut_or_default::<Hand>(hand());
        // The one that is hidden keeps what was said of it.
        hand.open.is_some_and(|open| hand.asks.remove(&open).is_some())
            || mem::take(&mut hand.reports)
            || hand.open.take().is_some()
    })
}

pub fn show(ui: &mut Ui, view: &View, page: Rect, orders: &mut Vec<Order>) {
    let mut held = ui.data_mut(|data| data.remove_temp::<Hand>(hand())).unwrap_or_default();
    let mut written = mem::take(&mut held.written);
    made(view, &mut held, orders);
    let open = held.open.and_then(|(seat, project, id)| {
        let (_, store) = boards(view.machines).into_iter().find(|(one, _)| *one == seat)?;
        Some((seat, store.incidents.all.iter().find(|one| (one.project_id, one.id) == (project, id))?))
    });
    let room = page.shrink2(vec2(((page.width() - WIDEST) / 2.0).max(0.0), 0.0));
    let (left, right) = match open {
        Some(_) if room.width() > TWO => room.split_left_right_at_fraction(0.52),
        _ => (room, room),
    };
    if open.is_none() || left != right {
        form::page(ui, *view, (left, WIDEST, "incidents"), (&mut written, orders), |form| {
            list::show(form, &mut held, left != right);
        });
    }
    if let Some((seat, incident)) = open {
        if left != right {
            ui.painter().vline(right.left(), page.shrink(1.0).y_range(), Theme::hairline(view.set.theme.border));
        }
        let at = (right, WIDE, ("incident", seat, incident.project_id, incident.id));
        view.on(seat, orders, |view, orders| {
            form::page(ui, *view, at, (&mut written, orders), |form| {
                // Its buttons may have the names of those of the list, and both can show at once.
                form.part("detail", true, |form| detail::show(form, &mut held, incident, left != right));
            });
        });
    }
    held.written = written;
    ui.data_mut(|data| data.insert_temp(hand(), held));
}

/// Goes to what the person just reported, once the core has it.
fn made(view: &View, hand: &mut Hand, orders: &mut Vec<Order>) {
    let Some((seat, _)) = hand.new.project.filter(|_| hand.new.sent) else { return };
    let known = view.machines.store(seat).and_then(|store| store.facts.known::<Create>());
    let Some(Created { incident, duplicate }) = known else { return };
    hand.filter = Filter { project: hand.filter.project.map(|_| (seat, incident.project_id)), ..Filter::default() };
    hand.open = Some((seat, incident.project_id, incident.id));
    hand.twice = duplicate.then_some(incident.id);
    (hand.new, hand.reports) = (New::default(), false);
    orders.push(Order::Unlearn(|facts| facts.forget::<Create>()).on(seat));
}

const PRIORITIES: [(Priority, &str, Text); 4] = [
    (Priority::P0, "P0", Text("P0, everything stops", "P0, tout est bloqué")),
    (Priority::P1, "P1", Text("P1, urgent", "P1, urgent")),
    (Priority::P2, "P2", Text("P2, normal", "P2, normal")),
    (Priority::P3, "P3", Text("P3, minor", "P3, mineur")),
];

/// Its priority as a meter: a bar for a minor one, four when everything stops.
fn meter(form: &Form, incident: &Incident, right: egui::Pos2) -> egui::Response {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    let level = PRIORITIES.iter().position(|(priority, ..)| *priority == incident.priority).unwrap_or_default();
    let name = words.say(PRIORITIES[level].2);
    let bars = 4 - level;
    let ink = if bars > 2 { theme.danger } else { theme.muted };
    let place = Rect::from_min_max(right - vec2(18.0, 5.0), right + vec2(0.0, 5.0));
    for nth in 0..4 {
        let left = place.left() + nth as f32 * 5.0;
        let bar =
            Rect::from_min_max(pos2(left, place.bottom() - 4.0 - 2.0 * nth as f32), pos2(left + 3.0, place.bottom()));
        form.ui.painter().rect_filled(bar, 1, if nth < bars { ink } else { theme.faint.gamma_multiply(0.45) });
    }
    let said = form.ui.interact(place.expand(4.0), form.ui.scope_id().with(("meter", incident.id)), Sense::hover());
    said.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name));
    said.on_hover_text(name)
}
