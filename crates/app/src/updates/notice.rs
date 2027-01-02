//! The button at the foot of the list that lights up for a release, and the card it opens: what each machine has to
//! bring, how far it is, and that it is done.

use super::{
    ALL, At, BUSY, DESKTOP, OWN, Part, SERVER, TITLE, UNSEEN, all_of, asks, brings, each, known, look, next, offer,
    parts,
    rows::{Row, Rows, Stands},
    that_answer,
};
use crate::{
    app::{HOME, Machines, Order, Reached, Seat, View},
    desk::update::{self as own, Step},
    facts::Mark,
    logo,
    motion::{breathes, is_still},
    pages::{
        roster::sign_of,
        versions::{AT, BLOCKED, CURRENT, LOOK},
    },
    popover::{full, hang, meter, settles, tallest},
    sheet::{Look, Setter, ink, press, turn},
    store::Store,
    texts::{FAILED, LOOKS, RETRY, Text, UPDATE},
    theme::{Face, Ground, RADIUS_MD, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    installs::{self, UpdateState},
    update::{self, AppPhase, Phase, Status},
};
use egui::{
    Frame, Galley, Id, Margin, Popup, Pos2, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use std::sync::Arc;

const WIDE: f32 = 336.0;
/// Around the rows, around what is in the card, and from the sign of a row to its name.
const SIDE: f32 = 6.0;
const INSET: f32 = 14.0;
const NAME: f32 = 34.0;
/// A line of a row, and what is between two of them.
const LINE: f32 = 20.0;
const GAP: f32 = 3.0;
const TRACK: f32 = 3.0;
const TILE: f32 = 32.0;
const BUTTON: f32 = 26.0;
const FOOT: f32 = BUTTON + 20.0;
/// How long two versions are together to stand side by side in a row, in letters.
const BOTH: usize = 26;

const TRIGGER: Text = Text("Updates available", "Mises à jour disponibles");
const ONE: Text = Text("1 update", "1 mise à jour");
const SOME: Text = Text("{} updates", "{} mises à jour");
const ALL_DONE: Text = Text("Everything is up to date", "Tout est à jour");
const FINISH: Text = Text("Boite is ready: restart it to finish.", "Boite est prête\u{a0}: redémarrez pour finir.");
const PROGRESS: Text = Text("Download of {}", "Téléchargement de {}");
/// When that was not today.
const PAST: Text = Text("Checked {}", "Vérifié {}");
const AFTER: Text = Text(
    "Boite downloads its release, then asks to restart. Conversations resume where they were.",
    "Boite télécharge sa version, puis demande à redémarrer. Les conversations reprennent où elles en étaient.",
);
const MOVED: Text = Text("Boite is out in Release!", "Boite sort en Release !");
const MOVED_ABOUT: Text = Text(
    "Your app now follows the Release channel, moved there automatically. Nightly builds are for developers and testers from now on; you can switch back in Settings, Machines and updates.",
    "Votre application suit maintenant le canal Release, où elle est passée toute seule. Les versions Nightly s'adressent désormais aux développeurs et aux testeurs ; vous pouvez y revenir dans Réglages, Machines et mises à jour.",
);
const MOVED_BLOCKED: Text = Text(
    "The move finishes with the next Release, the first one that can read your data.",
    "Le passage se termine avec la prochaine Release, la première qui sait lire vos données.",
);
const LATER: Text = Text("Remind me later", "Me le rappeler plus tard");
const SEEN: Text = Text("Got it", "Compris");

/// What all the rows come down to.
struct Sum {
    /// A machine did not answer yet to what was asked of it.
    asked: bool,
    /// This program, where it is one of them.
    app: Option<At>,
    /// Somebody looks for what is newer on one of the machines.
    looks: bool,
    /// Whether one of them can be asked to.
    can_look: bool,
    /// This program does, and neither brings nor installs anything until then.
    own_looks: bool,
    /// So does one that has something to bring, this program or a server. An agent brings it right after.
    holds: bool,
    /// How many of them wait for a button.
    count: usize,
    /// Whether one of them is not this program, and how many of those a button begins failed before.
    others: bool,
    begins: usize,
    failed: usize,
    /// Of one of them nobody knows, as its machine could not look.
    unseen: bool,
    goes_on: bool,
    /// Something comes by the second.
    moves: bool,
    /// What was begun here is done, but for the restart.
    finished: bool,
    /// Nothing is left, and all of it is done.
    over: bool,
    /// Nothing is left, and not all of it is done: there is nothing to say of that.
    gone: bool,
}

impl Sum {
    fn of(rows: &Rows, asked: bool, looks: bool, can_look: bool) -> Self {
        let left = || rows.left();
        let looked_at = || rows.all.iter().filter(|row| row.looks);
        let holds = |row: &Row| row.part.at.begins() && [OWN, SERVER].contains(&&*row.part.id);
        let app = left().find(|part| part.id == OWN).map(|part| part.at);
        let begins = left().filter(|part| part.at.begins()).count();
        let is_ready = |part: &Part| matches!(part.at, At::Ready(_));
        let (is_empty, lost) = (!asked && left().next().is_none(), rows.lost);
        Self {
            asked,
            app,
            looks,
            can_look,
            own_looks: looked_at().any(|row| row.part.id == OWN),
            holds: looked_at().any(holds),
            count: begins + left().filter(|part| is_ready(part)).count(),
            others: left().any(|part| part.id != OWN && part.at.begins()),
            begins,
            failed: left().filter(|part| part.at == At::Failed).count(),
            unseen: left().any(|part| part.at == At::Unseen),
            goes_on: asked || left().any(|part| part.at.goes_on()),
            moves: asked || rows.all.iter().any(Row::moves),
            finished: rows.follows && !asked && left().all(is_ready) && !(is_empty && lost),
            over: is_empty && !lost,
            gone: is_empty && lost,
        }
    }

    fn says(&self, words: &Words) -> String {
        match self.count {
            _ if self.over => words.say(ALL_DONE).into(),
            _ if self.finished => words.say(FINISH).into(),
            _ if self.goes_on => words.say(BUSY).into(),
            _ if self.looks => words.say(LOOKS).into(),
            // Only what no button brings.
            0 => words.say(if self.unseen { UNSEEN } else { FAILED }).into(),
            1 => words.say(ONE).into(),
            count => words.fill(SOME, count),
        }
    }

    const fn is_ready(&self) -> bool {
        matches!(self.app, Some(At::Ready(_)))
    }

    /// Whether there may be more than what it says, for somebody to look for.
    const fn may_look(&self) -> bool {
        (self.can_look || self.looks) && !self.over && !self.finished
    }

    /// Whether all that is offered can be asked for: none of it would be refused, or left out without a word.
    const fn may_bring(&self) -> bool {
        self.others && !self.asked && !self.holds
    }

    /// What the button that brings the most of it says.
    fn brings(&self) -> Text {
        match self.begins {
            _ if self.asked || !self.others => BUSY,
            begins if begins == self.failed => RETRY,
            1 => UPDATE,
            _ => ALL,
        }
    }
}

/// How a machine stands with a part that it says nothing of. One that answers again does so after a moment.
fn stands(all: Machines, seat: Seat, part: &Part) -> Stands {
    let Some(store) = all.store(seat) else { return Stands::Gone };
    if part.id == OWN {
        // No core has a say in that.
        let looks = store.update.as_ref().is_some_and(|own| own.phase == own::Phase::Checking);
        return if looks && !part.at.goes_on() { Stands::Looks } else { Stands::There };
    }
    let told = store.facts.of::<update::Get>().is_some() && store.facts.of::<installs::Updates>().is_some();
    if told && all.reached(seat) == Reached::Ready { stands_on(store, part) } else { Stands::Away }
}

/// The same with the part of a machine that answers.
fn stands_on(store: &Store, part: &Part) -> Stands {
    let (boite, agents) = known(store);
    let agent = agents.iter().find(|agent| agent.provider_id == part.id);
    let is_looked_at = match &*part.id {
        SERVER => boite.is_some_and(|boite| boite.phase == Phase::Checking),
        _ => agent.is_some_and(|agent| agent.state == UpdateState::Checking),
    };
    // What went on is done all the same.
    if is_looked_at && !part.at.goes_on() {
        return Stands::Looks;
    }
    // It can be the first look of the one that was brought that failed.
    let failed = |boite: &&Status| part.id == SERVER && look::failed(boite) && boite.current_version != part.to;
    if let Some(boite) = boite.filter(failed) {
        return Stands::Unseen(boite.error.clone());
    }
    let failed = |agent: &&installs::AgentUpdate| {
        agent.state == UpdateState::Failed && agent.failed_phase == Some(installs::Phase::Install)
    };
    if let Some(agent) = agent.filter(failed) {
        return Stands::Dropped(agent.message.clone());
    }
    // The window of another computer closes to install, and looks for what is newer before it says anything: only the
    // version it has then says that it is done.
    match store.facts.known::<update::GetApp>().and_then(Option::as_ref) {
        _ if part.id != DESKTOP => Stands::There,
        Some(app) if app.current_version == part.to => Stands::There,
        Some(app) if matches!(app.phase, AppPhase::Idle | AppPhase::Checking) => Stands::Away,
        None if part.at != At::Waits => Stands::Away,
        _ => Stands::Gone,
    }
}

/// The button, whose middle is there, when there is something to say, and its card, `beside` the list where it is in it.
/// Says whether there is.
pub fn show(ui: &Ui, view: &View, center: Pos2, beside: bool, orders: &mut Vec<Order>) -> bool {
    let (set, theme, words, all) = (view.set, view.set.theme, view.set.words, view.machines);
    let (now, id) = (ui.input(|input| input.time), Id::unique("updates rows"));
    let mut there: Vec<_> = that_answer(all).collect();
    there.sort_by_key(|(seat, _)| *seat != HOME);
    let of = |(seat, store): &(Seat, &Store)| {
        let seat = *seat;
        parts(store, words).into_iter().map(move |part| (seat, part))
    };
    let plan: Vec<_> = there.iter().flat_map(of).collect();
    let moved = all.store(HOME).and_then(|store| store.update.as_ref()).filter(|state| state.moved.is_some());
    let kept = ui.data_mut(|data| data.remove_temp::<Rows>(id));
    if plan.is_empty() && moved.is_none() && kept.is_none() {
        return false;
    }
    let mut rows = kept.unwrap_or_default();
    rows.take(plan, |seat, part| stands(all, seat, part), now);
    let has_answered = |seat, mark| all.store(seat).is_none_or(|store: &Store| store.facts.taken(mark).is_some());
    let asked = rows.waits(has_answered, |seat| all.store(seat).is_some_and(look::is_on), now);
    let any = |is_so: fn(&Store) -> bool| there.iter().any(|(_, store)| is_so(store));
    let sum = Sum::of(&rows, asked, any(look::is_on), any(look::can));
    let is_listed = !rows.all.is_empty() && !sum.gone || sum.finished;
    if !is_listed && moved.is_none() {
        return false;
    }

    let left = rows.all.iter().filter(|row| row.done.is_none());
    let offers: Vec<_> = left.filter_map(|row| offer::of(all.store(row.seat)?, &row.part)).collect();
    let fresh = offer::fresh(view.store, &offers);
    let name = words.say(match moved {
        _ if sum.goes_on => BUSY,
        Some(_) if !is_listed => MOVED,
        _ => TRIGGER,
    });
    let place = Rect::from_center_size(center, Vec2::splat(32.0));
    let pressed = press(ui, Id::unique("updates"), place, name, Look::Bare, theme);
    let is_lit = !fresh.is_empty() || sum.finished || moved.is_some();
    let ink = if is_lit || pressed.hovered() { theme.foreground } else { theme.muted };
    let mark = set.icon(icon::DOWNLOAD, 16.0, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    if is_lit || sum.goes_on || sum.is_ready() {
        let dot = center + vec2(10.0, -10.0);
        ui.painter().circle_filled(dot, 5.0, theme.seen(ui.ctx(), Ground::Frame, center));
        let seen = if sum.moves { breathes(ui.ctx(), 1.4, 0.35) } else { 1.0 };
        ui.painter().circle_filled(dot, 3.0, theme.foreground.gamma_multiply(seen));
    }
    let more = if sum.goes_on { held(all, &there) } else { sum.says(words) };
    let pressed = pressed.on_hover_text(match &*more {
        more if more.is_empty() || !is_listed => name.into(),
        more => format!("{name}\n{more}"),
    });

    offer::comes(ui, view.store, &pressed, fresh, moved.is_some());
    let popup = Popup::default_response_id(&pressed);
    if rows.ends(rows.follows && sum.over, now) {
        rows.follows = false;
        Popup::close_id(ui.ctx(), popup);
    }
    hang(&pressed, WIDE, beside, |ui, above| {
        ui.set_width(WIDE);
        ui.set_max_height(tallest(above));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if let Some(state) = moved {
            left_nightly(ui, view, state, is_listed, orders);
        }
        if is_listed {
            match head(ui, view, &sum) {
                Some(Head::Later) => {
                    orders.extend((!offers.is_empty()).then(|| offer::later(view.store, offers)));
                    rows.follows = false;
                    ui.close();
                }
                Some(Head::Look) => orders.extend(look::everywhere(all)),
                None => {}
            }
            let mut foot = Foot { asked: Vec::new(), begins: false, wants: Vec::new() };
            let under = foot.tall(view, &sum);
            let most = tallest(above) - ui.min_rect().height() - under;
            list(ui, view, &rows, most, now, orders);
            foot.show(ui, view, (&sum, &rows), under);
            // Who goes on from the card that says it has seen it.
            orders.extend((moved.is_some() && !foot.wants.is_empty()).then(|| asks(Step::Seen)));
            orders.append(&mut foot.wants);
            if foot.begins {
                (rows.follows, rows.lost) = (true, false);
            }
            foot.asked.into_iter().for_each(|(seat, mark)| rows.asks(seat, mark, now));
        }
        settles(ui);
    });
    let is_open = Popup::is_id_open(ui.ctx(), popup);
    // Whoever put the card away that said it has seen it.
    if moved.is_some() && !is_open && rows.moved {
        orders.push(asks(Step::Seen));
    }
    rows.moved = moved.is_some() && is_open;
    // What failed for good was read, too.
    if !is_open && (sum.finished || sum.count == 0 && !sum.goes_on) {
        rows.follows = false;
    }
    if let Some(next) = rows.next(now) {
        ui.ctx().request_repaint_after_secs(next as f32);
    }
    ui.data_mut(|data| data.insert_temp(id, rows));
    true
}

/// The conversations that updates wait for, each with its machine.
fn held(all: Machines, there: &[(Seat, &Store)]) -> String {
    let of = |(seat, store): &(Seat, &Store)| {
        let titles = known(store).1.iter().flat_map(|agent| each::held(store, agent));
        titles.map(|(_, title)| format!("{} · {title}", all.name(*seat))).collect::<Vec<_>>()
    };
    there.iter().flat_map(of).collect::<Vec<_>>().join(" · ")
}

/// A sign on a tile of its own, as large as the two lines beside it.
fn tile(ui: &Ui, set: &Setter, at: Pos2, (mark, size): (char, f32), is_done: bool, seen: f32) {
    let theme = set.theme;
    let (ground, ink) =
        if is_done { (theme.success.gamma_multiply(0.16), theme.success) } else { (theme.active, theme.foreground) };
    let place = Rect::from_min_size(at, Vec2::splat(TILE));
    ui.painter().rect_filled(place, RADIUS_MD, ground);
    let ink = ink.gamma_multiply(seen);
    let mark = set.icon(mark, size, ink);
    ui.painter().galley(place.center() - mark.size() / 2.0, mark, ink);
}

/// The buttons of its head.
enum Head {
    /// Has every machine look for what is newer.
    Look,
    /// Puts it off.
    Later,
}

/// What the card is about, how it stands and when that was last looked at. Says which of its buttons was pressed.
fn head(ui: &mut Ui, view: &View, sum: &Sum) -> Option<Head> {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let buttons = if sum.may_look() { 2.0 } else { 1.0 };
    let wide = WIDE - 2.0 * INSET - TILE - 10.0 - BUTTON * buttons;
    let title = set.line(words.say(TITLE), Theme::text(Face::Title, TEXT_META, theme.foreground), wide);
    let under = set.line(sum.says(words), Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let tall = (title.size().y + 1.0 + under.size().y).max(TILE);
    let room = ui.allocate_exact_size(vec2(WIDE, tall + 22.0), Sense::hover()).0;
    let (top, left) = (room.top() + 12.0, room.left() + INSET);
    let mark = if sum.over { icon::CHECK } else { icon::DOWNLOAD };
    let seen = if sum.moves { breathes(ui.ctx(), 2.4, 0.45) } else { 1.0 };
    tile(ui, set, pos2(left, top + (tall - TILE) / 2.0), (mark, 18.0), sum.over, seen);
    let at = pos2(left + TILE + 10.0, top + (tall - title.size().y - 1.0 - under.size().y) / 2.0);
    let below = at + vec2(0.0, title.size().y + 1.0);
    let said = ui.interact(Rect::from_min_size(below, under.size()), ui.scope_id().with("stands"), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, under.text()));
    ui.painter().galley(at, title, theme.foreground);
    let after = below + vec2(under.size().x + 8.0, 0.0);
    ui.painter().galley(below, under, theme.muted);
    let last = look::last(view.machines).filter(|_| sum.may_look() && !sum.looks && !sum.goes_on);
    if let Some(last) = last {
        let is_today = words.moment(last) == words.clock(last);
        let last = if is_today { words.fill(AT, words.clock(last)) } else { words.fill(PAST, words.past(last)) };
        let last = set.line(last, Theme::text(Face::Text, TEXT_META, theme.subtle), below.x + wide - after.x);
        let said = ui.interact(Rect::from_min_size(after, last.size()), ui.scope_id().with("last"), Sense::hover());
        said.widget_info(|| WidgetInfo::labeled(Role::Label, true, last.text()));
        ui.painter().galley(after, last, theme.subtle);
    }
    let place = Rect::from_min_size(pos2(room.right() - INSET - BUTTON, top), Vec2::splat(BUTTON));
    let button = |place: Rect, sign, name| {
        let pressed = press(ui, ui.scope_id().with(words.say(name)), place, words.say(name), Look::Bare, theme);
        let ink = ink(ui, &pressed, theme);
        (pressed.on_hover_text(words.say(name)), set.icon(sign, 14.0, ink), ink)
    };
    let still =
        |place: Rect, sign: Arc<Galley>, ink| ui.painter().galley(place.center() - sign.size() / 2.0, sign, ink);
    let (later, sign, ink) = button(place, icon::CLOSE, LATER);
    still(place, sign, ink);
    if later.clicked() {
        return Some(Head::Later);
    }
    if !sum.may_look() {
        return None;
    }
    let place = place.translate(vec2(-BUTTON, 0.0));
    let (again, sign, ink) = button(place, icon::REFRESH, LOOK);
    if sum.looks {
        turn(ui, &again, sign, ink);
        return None;
    }
    still(place, sign, ink);
    again.clicked().then_some(Head::Look)
}

/// What each machine has to bring, in this height at most.
fn list(ui: &mut Ui, view: &View, rows: &Rows, most: f32, now: f64, orders: &mut Vec<Order>) {
    let all = view.machines;
    let mut seats: Vec<Seat> = Vec::new();
    for row in &rows.all {
        if !seats.contains(&row.seat) {
            seats.push(row.seat);
        }
    }
    if seats.is_empty() {
        return;
    }
    let around = Margin { left: SIDE as i8, right: SIDE as i8, top: 0, bottom: 4 };
    Frame::new().inner_margin(around).show(ui, |ui| {
        ScrollArea::vertical().max_height((most - 4.0).max(LINE * 3.0)).show(ui, |ui| {
            for (nth, seat) in seats.iter().enumerate() {
                let own = || rows.all.iter().filter(|row| row.seat == *seat);
                ui.push_id(seat, |ui| {
                    if *seat != HOME || seats.len() > 1 {
                        let above = if nth > 0 { 6.0 } else { 0.0 };
                        // It goes with the last of its rows.
                        let left = own().map(|row| row.fold(now)).fold(0.0, f32::max);
                        machine(ui, view.set, (sign_of(all, *seat), all.name(*seat)), above, left);
                    }
                    view.on(*seat, orders, |view, orders| {
                        for row in own() {
                            line(ui, view, row, all.reached(*seat), now);
                            let agent = known(view.store).1.iter().find(|agent| agent.provider_id == row.part.id);
                            let agent = agent.filter(|_| row.done.is_none());
                            agent.into_iter().for_each(|agent| each::waits(ui, view, agent, orders));
                        }
                    });
                });
            }
        });
    });
}

/// The name of a machine over what it has to bring.
fn machine(ui: &mut Ui, set: &Setter, (sign, name): (char, &str), above: f32, left: f32) {
    let ink = set.theme.muted;
    let room = ui.allocate_exact_size(vec2(WIDE - 2.0 * SIDE, (above + 27.0) * left), Sense::hover()).1;
    room.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
    let (room, painter) = (room.rect, ui.painter_at(room.rect));
    let middle = room.top() + above + 6.0 + 9.5;
    let mark = set.icon(sign, 12.0, ink);
    painter.galley(pos2(room.left() + 8.0, middle - mark.size().y / 2.0), mark, ink);
    let name = set.line(name, Theme::text(Face::Medium, TEXT_META, ink), room.width() - 34.0);
    painter.galley(pos2(room.left() + 26.0, middle - name.size().y / 2.0), name, ink);
}

/// A part: its versions, what it is at under its name, and how much of it is here.
fn line(ui: &mut Ui, view: &View, row: &Row, reached: Reached, now: f64) {
    let (set, theme, words, part) = (view.set, view.set.theme, view.set.words, &row.part);
    let (is_done, wide) = (row.done.is_some(), WIDE - 2.0 * SIDE);
    // One that restarts is expected to be away.
    let is_lost = row.away.is_some() && reached != Reached::Ready && part.at != At::Restarts;
    let state = match part.at.says(words) {
        _ if is_done => Some(words.say(CURRENT).to_string()),
        _ if is_lost => Some(words.say(reached.word()).to_string()),
        state => state,
    };
    let comes = if let (At::Comes(share), false) = (part.at, is_done || is_lost) { Some(share) } else { None };
    let mut tall = 10.0 + LINE;
    tall += if state.is_some() { GAP + LINE } else { 0.0 };
    tall += if comes.is_some() { GAP + TRACK } else { 0.0 };
    let room = ui.allocate_exact_size(vec2(wide, tall * row.fold(now)), Sense::hover()).0;

    let from = part.from.as_ref().filter(|from| **from != part.to);
    let versions = from.map_or_else(|| part.to.clone(), |from| format!("{from} → {}", part.to));
    let full: Vec<_> = [&*part.name, &versions].into_iter().chain(state.as_deref()).collect();
    let said = ui.interact(room, ui.scope_id().with(("update", &part.id)), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, full.join(" · ")));
    if let Some(why) = &part.why {
        said.on_hover_text(words.kept(why));
    }

    let clip = ui.clip_rect().intersect(room);
    let builder = UiBuilder::new().max_rect(room).id_salt(("part", &part.id));
    let mut inside = ui.new_child(builder);
    inside.set_clip_rect(clip);
    let (ui, left, top) = (&inside, room.left() + NAME, room.top() + 5.0);
    let middle = top + LINE / 2.0;
    let provider = if part.is_agent() { &*part.id } else { "boite" };
    logo::show(ui, set, provider, &part.name, pos2(room.left() + 17.0, middle), 16.0);
    let mono = |text: &str, ink| set.line(text, Theme::text(Face::Mono, TEXT_META, ink), wide - NAME - 60.0);
    let to = mono(&part.to, if is_done { theme.subtle } else { theme.foreground });
    let mut right = room.right() - 8.0 - to.size().x;
    ui.painter().galley(pos2(right, middle - to.size().y / 2.0), to, theme.foreground);
    let mut before = |galley: Arc<Galley>, ink| {
        right -= 4.0 + galley.size().x;
        ui.painter().galley(pos2(right, middle - galley.size().y / 2.0), galley, ink);
    };
    if is_done {
        before(set.icon(icon::CHECK, 13.0, theme.success), theme.success);
    } else if let Some(from) = from.filter(|from| from.len() + part.to.len() <= BOTH) {
        before(set.icon(icon::ARROW_RIGHT, 11.0, theme.subtle), theme.subtle);
        before(mono(from, theme.subtle), theme.subtle);
    }
    let ink = if is_done { theme.subtle } else { theme.foreground };
    let name = set.line(&*part.name, Theme::text(Face::Text, TEXT_META, ink), right - 8.0 - left);
    ui.painter().galley(pos2(left, middle - name.size().y / 2.0), name, ink);
    if let Some(state) = state {
        let ink = match part.at {
            _ if is_done => theme.success,
            At::Failed | At::Dropped | At::Unseen => theme.danger,
            At::Ready(_) => theme.success,
            _ => theme.muted,
        };
        let state = set.line(state, Theme::text(Face::Text, TEXT_META, ink), room.right() - 8.0 - left);
        let middle = top + LINE + GAP + LINE / 2.0;
        ui.painter().galley(pos2(left, middle - state.size().y / 2.0), state, ink);
    }
    if let Some(share) = comes {
        let top = top + 2.0 * (LINE + GAP);
        let track = Rect::from_min_max(pos2(left, top), pos2(room.right() - 8.0, top + TRACK));
        match share {
            Some(share) => {
                meter(ui, theme, track, share / 100.0, theme.accent, &words.fill(PROGRESS, &part.name));
            }
            None => slides(ui, theme, track),
        }
    }
}

/// A track that says that something comes, and not how much of it is here.
fn slides(ui: &Ui, theme: &Theme, track: Rect) {
    full(ui, track, 0.0, (theme.surface_3, theme.accent));
    let wide = track.width() * 0.4;
    let mut left = track.left();
    if !is_still(ui.ctx()) {
        let share = (ui.input(|input| input.time) / 1.2).fract() as f32;
        left += wide * (share * share * (3.0 - 2.0 * share) * 3.6 - 1.0);
        ui.ctx().request_repaint_after_secs(1.0 / 60.0);
    }
    let part = Rect::from_min_size(pos2(left, track.top()), vec2(wide, track.height()));
    let painter = ui.painter_at(track.intersect(ui.clip_rect()));
    painter.rect_filled(part, 2.0, theme.accent.gamma_multiply(0.5));
}

/// What the buttons of the card began.
struct Foot {
    asked: Vec<(Seat, Mark)>,
    begins: bool,
    wants: Vec<Order>,
}

impl Foot {
    fn has_note(sum: &Sum) -> bool {
        sum.app.is_some() && !sum.finished && !sum.goes_on
    }

    /// The buttons: this program's own, and the one for all the rest.
    fn buttons(sum: &Sum) -> (Option<(Text, Step)>, bool) {
        (sum.app.and_then(next), sum.others || sum.app.is_none() && sum.goes_on)
    }

    fn note(view: &View) -> Arc<Galley> {
        let (set, ink) = (view.set, view.set.theme.subtle);
        set.text(set.words.say(AFTER), Theme::text(Face::Text, TEXT_META, ink), WIDE - 2.0 * INSET)
    }

    fn tall(&self, view: &View, sum: &Sum) -> f32 {
        let note = if Self::has_note(sum) { Self::note(view).size().y + 4.0 } else { 0.0 };
        note + match Self::buttons(sum) {
            (None, false) => 8.0,
            _ => FOOT,
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, (sum, rows): (&Sum, &Rows), tall: f32) {
        let (set, theme) = (view.set, view.set.theme);
        let room = ui.allocate_exact_size(vec2(WIDE, tall), Sense::hover()).0;
        if Self::has_note(sum) {
            let note = Self::note(view);
            let place = Rect::from_min_size(room.min + vec2(INSET, 4.0), note.size());
            let said = ui.interact(place, ui.scope_id().with("note"), Sense::hover());
            said.widget_info(|| WidgetInfo::labeled(Role::Label, true, note.text()));
            ui.painter().galley(place.min, note, theme.subtle);
        }
        let (own, others) = Self::buttons(sum);
        let mut at = pos2(room.right() - 10.0, room.bottom() - 10.0);
        let own_too = own.filter(|(_, step)| *step == Step::Bring);
        if others && small(ui, set, &mut at, set.words.say(sum.brings()), Look::Primary, sum.may_bring()) {
            self.wants.extend(own_too.map(|(_, step)| asks(step)));
            for (seat, _) in that_answer(view.machines) {
                if let Some(all) = all_of(&rows.left_of(seat)) {
                    let mark = Mark::next();
                    self.wants.push(brings(mark, all).on(seat));
                    self.asked.push((seat, mark));
                }
            }
            self.begins = true;
        }
        if let Some((name, step)) = own {
            let look = if others { Look::Outline } else { Look::Primary };
            let may = !sum.asked && !sum.own_looks && sum.app != Some(At::Ready(false));
            if small(ui, set, &mut at, set.words.say(name), look, may) {
                self.wants.push(asks(step));
                self.begins |= step == Step::Bring;
            }
        }
    }
}

/// A small button that ends there, at its lower right corner. The next one ends before it.
fn small(ui: &mut Ui, set: &Setter, at: &mut Pos2, name: &str, look: Look, may: bool) -> bool {
    let ink = if look == Look::Primary { set.theme.accent_ink } else { set.theme.foreground };
    let said = set.line(name, Theme::text(Face::Medium, TEXT_META, ink), f32::INFINITY);
    let place = Rect::from_min_max(*at - vec2(said.size().x + 20.0, BUTTON), *at);
    at.x = place.left() - 6.0;
    let builder = UiBuilder::new().max_rect(place).id_salt(("small", name));
    let inside = ui.new_child(if may { builder } else { builder.disabled() });
    let pressed = press(&inside, inside.scope_id().with(name), place, name, look, set.theme);
    inside.painter().galley(place.center() - said.size() / 2.0, said, ink);
    pressed.clicked()
}

/// It follows another channel than the one it was installed from, and says so once.
fn left_nightly(ui: &mut Ui, view: &View, state: &own::State, is_listed: bool, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let wide = WIDE - 2.0 * INSET - TILE - 10.0;
    let title = set.line(words.say(MOVED), Theme::text(Face::Title, TEXT_META, theme.foreground), wide);
    let version = state.version.as_ref().filter(|_| state.phase == own::Phase::Blocked);
    let blocked = version.map(|version| format!("{} {}", words.fill(BLOCKED, version), words.say(MOVED_BLOCKED)));
    let about = words.say(MOVED_ABOUT).to_string();
    let said = [Some((about, theme.muted)), blocked.map(|text| (text, theme.foreground))].into_iter().flatten();
    let said: Vec<_> =
        said.map(|(text, ink)| (set.text(text, Theme::text(Face::Text, TEXT_META, ink), wide), ink)).collect();
    let tall: f32 = said.iter().map(|(text, _)| text.size().y + 4.0).sum();
    let room = ui.allocate_exact_size(vec2(WIDE, INSET + title.size().y + tall + 10.0 + BUTTON + 12.0), Sense::hover());
    let at = room.0.min + vec2(INSET, INSET);
    tile(ui, set, at, (icon::SPARKLES, 18.0), true, 1.0);
    let mut at = at + vec2(TILE + 10.0, 0.0);
    let under = title.size().y;
    ui.painter().galley(at, title, theme.foreground);
    at.y += under;
    for (nth, (text, ink)) in said.into_iter().enumerate() {
        let place = Rect::from_min_size(at + vec2(0.0, 4.0), text.size());
        let label = ui.interact(place, ui.scope_id().with(("moved", nth)), Sense::hover());
        label.widget_info(|| WidgetInfo::labeled(Role::Label, true, text.text()));
        at.y = place.bottom();
        ui.painter().galley(place.min, text, ink);
    }
    let name = words.say(SEEN);
    let wide = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.foreground), f32::INFINITY).size().x + 20.0;
    let mut end = at + vec2(wide, 10.0 + BUTTON);
    if small(ui, set, &mut end, name, Look::Outline, true) {
        orders.push(asks(Step::Seen));
        if !is_listed {
            ui.close();
        }
    }
    if is_listed {
        ui.painter().hline(room.0.x_range(), room.0.bottom(), Theme::hairline(theme.border));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Fact;
    use serde_json::json;

    #[test]
    fn the_head_says_that_all_is_done_only_when_it_is() {
        let part = |at| {
            let (id, name, to) = ("claude".into(), "Claude".into(), "1.1".into());
            (HOME, Part { id, name, from: None, to, at, why: None })
        };
        for (stands, says) in [
            (Stands::There, Some("Everything is up to date")),
            (Stands::Dropped(None), Some("Failed")),
            (Stands::Away, Some("Updating")),
            (Stands::Gone, None),
        ] {
            let mut rows = Rows { follows: true, ..Rows::default() };
            rows.take(vec![part(At::Updating)], |_, _| Stands::There, 0.0);
            rows.take(vec![], |_, _| stands.clone(), 1.0);
            let sum = Sum::of(&rows, false, false, true);
            assert_eq!((!sum.gone).then(|| sum.says(Words::of("en"))).as_deref(), says, "{stands:?}");
            assert_eq!(sum.over, stands == Stands::There);
        }
    }

    #[test]
    fn a_server_that_has_what_was_brought_is_done_also_when_its_first_look_fails() {
        let status = |phase: &str, current: &str, error: Option<&str>| {
            serde_json::from_value::<Status>(json!({
                "mode": "systemd", "phase": phase, "currentVersion": current, "version": null, "channel": "stable",
                "choosesChannel": true, "movedToRelease": null, "pendingMove": null, "publishedAt": null,
                "checkedAt": 0, "received": 0, "total": null, "error": error,
            }))
        };
        let part = |at| Part::boite(SERVER, "1.0", "1.1", at, None);
        let unseen = Stands::Unseen(Some("No network.".into()));
        for (phase, current, error, at, stands) in [
            ("error", "1.1", Some("No network."), At::Restarts, Stands::There),
            ("error", "1.0", Some("No network."), At::Offered, unseen),
            ("checking", "1.0", None, At::Offered, Stands::Looks),
            ("checking", "1.1", None, At::Restarts, Stands::There),
        ] {
            let mut store = Store::default();
            store.facts.keep(Fact::of::<update::Get>(Ok(status(phase, current, error).unwrap())));
            assert_eq!(stands_on(&store, &part(at)), stands, "{phase} {current}");
        }
    }

    #[test]
    fn what_is_offered_can_be_asked_for_while_its_machine_looks_unless_that_would_be_refused() {
        let part = |id: &str| {
            let (id, name, to) = (id.into(), "Boite".into(), "1.1".into());
            (HOME, Part { id, name, from: None, to, at: At::Offered, why: None })
        };
        for (id, holds) in [("claude", false), (SERVER, true), (OWN, true)] {
            let mut rows = Rows::default();
            rows.take(vec![part(id)], |_, _| Stands::There, 0.0);
            rows.take(vec![], |_, _| Stands::Looks, 1.0);
            let sum = Sum::of(&rows, false, true, true);
            assert_eq!((sum.holds, sum.count, sum.gone, sum.over), (holds, 1, false, false), "{id}");
            assert_eq!(sum.says(Words::of("en")), "Checking for updates");
            assert_eq!(all_of(&rows.left_of(HOME)).is_some(), id != OWN);
            // This program would be left out, and the core refuses a release that it looks after.
            rows.take(vec![part("codex")], |_, _| Stands::Looks, 2.0);
            assert_eq!(Sum::of(&rows, false, true, true).may_bring(), id == "claude", "{id}");
            // One that could not look has nothing to bring, and holds nobody up as it looks again.
            rows.all[0].part.at = At::Unseen;
            assert!(Sum::of(&rows, false, true, true).may_bring(), "{id}");
            // One that is here waits for that all the same, to restart.
            rows.all[0].part.at = At::Ready(true);
            assert_eq!(Sum::of(&rows, false, true, true).own_looks, id == OWN, "{id}");
        }
    }

    #[test]
    fn nobody_is_told_to_look_where_no_machine_can() {
        let mut rows = Rows::default();
        rows.take(vec![(HOME, Part::boite(SERVER, "1.0", "1.1", At::Offered, None))], |_, _| Stands::There, 0.0);
        for (looks, can_look, may) in [(false, true, true), (true, false, true), (false, false, false)] {
            assert_eq!(Sum::of(&rows, false, looks, can_look).may_look(), may);
        }
    }
}
