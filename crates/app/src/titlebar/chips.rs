//! What goes on around the conversation in view, at the right of the bar: its subagents or its letters when they are
//! paused, and the pull requests that are watched for it.

use super::{MIDDLE, follow};
use crate::{
    app::{Order, View},
    menu,
    panel::{Linked, Surface, Wish},
    sheet::{Look, press},
    texts::{PAUSED, Text, WATCHES},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    pulls::{PullRequestWatch, Unwatch, WatchParams},
    threads::Thread,
};
use egui::{Id, Rect, Response, Ui, pos2, vec2};

const HELD: Text = Text(
    "Subagents are paused. Open the Subagents tab to resume them.",
    "Les sous-agents sont en pause. Ouvrez l'onglet Sous-agents pour les reprendre.",
);
const CUT: Text = Text(
    "Linked conversations are paused. Open Linked conversations to resume them.",
    "Les conversations liées sont en pause. Ouvrez Conversations liées pour les reprendre.",
);
pub(super) const CHECKS: Text = Text("Open checks #{}", "Ouvrir les vérifications #{}");
const STOP: Text = Text("Stop watching #{}", "Ne plus surveiller #{}");

/// Draws them from the right end, and says where they begin.
pub(super) fn show(ui: &Ui, view: &View, thread: &Thread, mut right: f32, orders: &mut Vec<Order>) -> f32 {
    let words = view.set.words;
    let watches = &thread.pull_request_watches;
    if !watches.is_empty() {
        let numbers = watches.iter().map(|watch| format!("#{}", watch.number)).collect::<Vec<_>>().join(" ");
        let failing = watches.iter().any(|watch| watch.seen.as_ref().is_some_and(|seen| seen.checks.failed > 0));
        let mark = if failing { icon::PULL_FAILING } else { icon::PULL_OPEN };
        let name = format!("{}: {numbers}", words.say(WATCHES));
        let pressed = chip(ui, view, &mut right, (mark, &numbers), &name);
        menu::under(&pressed, |ui| watched(ui, view, thread, orders));
    }
    if view.store.open.as_ref().is_some_and(|open| open.thread == thread.id && open.paused)
        && chip(ui, view, &mut right, (icon::PAUSE, words.say(PAUSED)), words.say(HELD)).clicked()
    {
        orders.push(Order::Panel(Wish::Show(Surface::Agents)));
    }
    if view.store.open.as_ref().is_some_and(|open| open.thread == thread.id && open.cut)
        && chip(ui, view, &mut right, (icon::PAUSE, words.say(PAUSED)), words.say(CUT)).clicked()
    {
        let mut linked = Linked::of(ui, thread.id);
        linked.is_open = true;
        linked.stay(ui, thread.id);
        orders.push(Order::Panel(Wish::Show(Surface::Messages)));
    }
    if follow::show(ui, view, thread, pos2(right - 17.0, MIDDLE), orders) {
        right -= 38.0;
    }
    right
}

fn chip(ui: &Ui, view: &View, right: &mut f32, (mark, text): (char, &str), name: &str) -> Response {
    let (set, theme) = (view.set, view.set.theme);
    let text = set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), 200.0);
    let mark = set.icon(mark, 13.0, theme.muted);
    let wide = text.size().x + 35.0;
    let place = Rect::from_min_size(pos2(*right - wide, MIDDLE - 13.0), vec2(wide, 26.0));
    let pressed = press(ui, Id::unique(("chip", view.shown.thread(), name)), place, name, Look::Bare, theme);
    ui.painter().galley(pos2(place.left() + 9.0, MIDDLE - mark.size().y / 2.0), mark, theme.muted);
    ui.painter().galley(pos2(place.left() + 27.0, MIDDLE - text.size().y / 2.0), text, theme.muted);
    *right = place.left() - 6.0;
    pressed.on_hover_text(name)
}

/// Each of them: how its checks go, and the end of the watch.
fn watched(ui: &mut Ui, view: &View, thread: &Thread, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    menu::head(ui, set, words.say(WATCHES));
    for PullRequestWatch { url, repository, number, seen, .. } in &thread.pull_request_watches {
        let checks = seen.as_ref().map(|seen| seen.checks);
        let checks = checks.map(|checks| words.checks_of(checks.total, checks.running, checks.failed));
        let about = [repository.clone()].into_iter().chain(checks).filter(|said| !said.is_empty()).collect::<Vec<_>>();
        if menu::told(ui, set, icon::PULL_OPEN, &words.fill(CHECKS, number), &about.join(", ")) {
            orders.push(Order::Visit(format!("{url}/checks")));
        }
        if menu::item(ui, set, icon::SQUARE, &words.fill(STOP, number)) {
            let params = WatchParams { thread_id: thread.id, url: Some(url.clone()) };
            orders.push(Order::tell::<Unwatch>(params));
        }
    }
}
