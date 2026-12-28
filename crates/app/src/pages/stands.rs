//! How a machine of the group stands, on its line of the page: whether it answers and since when it does not, its
//! version, its updates, and what a person can do about each.

use super::{machines::REMOVE, reach};
use crate::{
    app::{HOME, Machines, Order, Reached, Shown},
    form::{CONTROL, Form, sure_sign, sure_sign_wide},
    sheet::{Look, icon_button},
    sidebar::machines::{again, dot},
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
    updates::each::{Stand, stand},
};
use api::group::{Get, Machine, MachineParams, Remove};
use egui::{Rect, Role, Sense, WidgetInfo, pos2};

const LAST_SEEN: Text = Text("Last seen {}", "Dernière connexion {}");
const OPEN_IT: Text = Text("Open machine", "Ouvrir la machine");

/// How it is reached now. One that was added a moment ago is on its way.
fn reached(machines: Machines, one: &Machine) -> Reached {
    machines.seat(&one.core_id).map_or(Reached::Connecting, |seat| machines.reached(seat))
}

/// The words under its name.
pub fn under(form: &Form, one: &Machine, is_own: bool, place: Rect) {
    let (set, words, theme, all) = (form.view.set, form.view.set.words, form.view.set.theme, form.view.machines);
    let store = all.seat(&one.core_id).and_then(|seat| all.store(seat));
    let own = all.store(HOME).map_or("", |store| &*store.boite);
    let reached = if is_own { Reached::Ready } else { reached(all, one) };
    let said = if is_own {
        // Where others reach it is of a group: alone, nobody does.
        let is_grouped = form.view.store.facts.known::<Get>().is_some_and(Option::is_some);
        let place = is_grouped.then(|| reach::own(form, one)).flatten();
        vec![Some(words.say(reached.word()).to_string()), place]
    } else {
        let away = matches!(reached, Reached::Offline | Reached::Refused);
        let seen = one.last_seen_at.filter(|_| away).map(|at| words.fill(LAST_SEEN, words.moment(at)));
        // Most machines have the version of this one, which its own line says.
        let boite = store.map(|store| &*store.boite).filter(|boite| !boite.is_empty() && *boite != own);
        let boite = boite.map(|boite| format!("Boite {boite}"));
        vec![Some(words.say(reached.word()).into()), one.addresses.first().cloned(), seen, boite]
    };
    let said = said.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let ink = match reached {
        Reached::Refused => theme.live,
        Reached::Ready => theme.success,
        _ => theme.subtle,
    };
    let line = set.line(&*said, Theme::text(Face::Text, TEXT_META, ink), place.width() - 16.0);
    let at = pos2(place.left() + 14.0, place.top() + 6.0);
    dot(form.ui, theme, pos2(place.left() + 4.0, at.y + line.size().y / 2.0), reached);
    let heard =
        form.ui.interact(Rect::from_min_size(at, line.size()), form.ui.scope_id().with("under"), Sense::hover());
    heard.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    form.ui.painter().galley(at, line, ink);
    if let Some(store) = store.filter(|_| !matches!(reached, Reached::Ready | Reached::Connecting)) {
        heard.on_hover_text(store.away.say(words, form.view.machines.name(all.seat(&one.core_id).unwrap_or(HOME))));
    }
}

/// What a person can do with it, from the right. Says whether they ask for its updates.
pub fn ends(form: &mut Form, one: &Machine, (name, is_own): (&str, bool), place: Rect) -> bool {
    let (set, words, all) = (form.view.set, form.view.set.words, form.view.machines);
    let (mut right, middle) = (place.right(), place.center().y);
    if !is_own {
        let remove = (&*one.name, words.say(REMOVE));
        let wide = sure_sign_wide(form.ui, set, remove);
        if sure_sign(form.ui, set, place.with_min_x(right - wide), remove, icon::TRASH) {
            form.orders.push(Order::change::<Remove>(MachineParams { core_id: one.core_id.clone() }));
        }
        right -= wide + 4.0;
    }
    let reached = reached(all, one);
    let Some((seat, store)) = all.seat(&one.core_id).and_then(|seat| Some((seat, all.store(seat)?))) else {
        return false;
    };
    if let Some(remedy) = reached.remedy().filter(|_| !is_own) {
        let does = words.say(remedy);
        let pressed = form.end(&mut right, middle, (None, does), Look::Outline);
        pressed.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{does}: {name}")));
        if pressed.clicked() {
            form.orders.push(again(seat));
        }
        return false;
    }
    if reached != Reached::Ready {
        return false;
    }
    if !is_own {
        let (at, opens) = (pos2(right - CONTROL / 2.0, middle), format!("{}: {name}", words.say(OPEN_IT)));
        if icon_button(form.ui, set, at, icon::ARROW_RIGHT, 16.0, &opens, true) {
            form.orders.push(Order::Show(Shown::Nothing).on(seat));
        }
        right -= CONTROL + 4.0;
    }
    // One that has all of it says nothing here: its page of the updates does.
    let Some(stand) = stand(store).filter(|stand| *stand != Stand::Current) else { return false };
    let said = words.say(stand.word());
    let sign = if stand == Stand::Failed { icon::ALERT } else { icon::DOWNLOAD };
    let pressed = form.end(&mut right, middle, (Some(sign), said), Look::Bare);
    pressed.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{said}: {name}")));
    pressed.clicked()
}
