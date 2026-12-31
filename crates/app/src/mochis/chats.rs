//! The mochis on a phone, one under the other as a messenger has the people one talks with: the face, the name, and under
//! it what it does, what it asks or the last thing it said.

use super::{Mochi, builtin, card, face, moves};
use crate::{
    app::{Order, Reached, Seat, View},
    order::State,
    pages::roster::sign_of,
    portraits::Stand,
    sheet::{Look, Setter, meta, press},
    state,
    texts::{ARCHIVED, Text},
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_META, TEXT_READING, Theme, icon},
    times::elapsed,
};
use api::{Time, mochis::Get};
use egui::{Align, Galley, Id, Pos2, Rect, Sense, Ui, pos2, text::LayoutJob, vec2};
use std::{borrow::Cow, cmp::Reverse, sync::Arc};

const NO_MATCH: Text = Text("Nothing matches", "Aucun résultat");
pub const ON_COMPUTER: Text = Text(
    "New mochis are created on the computer running Boite. To change one from here, ask it in its conversation.",
    "Les nouveaux mochis se créent sur l'ordinateur qui fait tourner Boite. Pour en modifier un d'ici, demandez-le-lui dans sa conversation.",
);

/// The least a row is, how far its face reaches, and how much is around them.
const ROW: f32 = 60.0;
const FACE: f32 = 17.0;
const PAD: f32 = 4.0;
/// Where the words begin, and how tall a name and a line under it are.
const TEXT: f32 = 62.0;
const NAME: f32 = 20.0;
const LINE: f32 = 18.0;
/// Of what it says when it failed: that names the way out.
const WHOLE: usize = 4;

/// Those of these machines that have `sought` in their name: the ones with a pin first, then the last that spoke. Who
/// looks for one is also shown those that were put away.
pub fn show(ui: &mut Ui, view: &View, seats: &[Seat], sought: &str, orders: &mut Vec<Order>) {
    let sought = sought.trim().to_lowercase();
    let stores = || seats.iter().filter_map(|seat| Some((*seat, view.machines.store(*seat)?)));
    let mut all: Vec<_> =
        stores().flat_map(|(seat, store)| store.mochis.iter().map(move |one| (seat, Cow::Borrowed(one)))).collect();
    let mut away = Vec::new();
    if !sought.is_empty() {
        let known = stores().filter_map(|(seat, store)| Some((seat, store.facts.known::<Get>()?)));
        away.extend(
            known.flat_map(|(seat, known)| super::all(known, true).into_iter().map(move |one| (seat, Cow::Owned(one)))),
        );
        for group in [&mut all, &mut away] {
            group.retain(|(_, mochi): &(Seat, Cow<Mochi>)| mochi.name.to_lowercase().contains(&sought));
        }
    }
    let order = |(_, mochi): &(Seat, Cow<Mochi>)| {
        (!mochi.pinned, Reverse(mochi.last.as_ref().map(|(at, _)| *at)), mochi.name.clone())
    };
    all.sort_by_cached_key(order);
    if all.is_empty() && away.is_empty() {
        ui.add_space(16.0);
        return tell(ui, view, NO_MATCH, (14.0, Align::Min));
    }
    card(ui, view, &all, false, orders);
    if view.store.guest && sought.is_empty() {
        ui.add_space(10.0);
        tell(ui, view, ON_COMPUTER, (12.0, Align::Min));
    }
    if !all.is_empty() && !away.is_empty() {
        ui.add_space(12.0);
    }
    card(ui, view, &away, true, orders);
}

/// A line of its own, which begins where the names do or stands in the middle.
pub fn tell(ui: &mut Ui, view: &View, says: Text, (size, align): (f32, Align)) {
    let (ink, wide) = (view.set.theme.muted, ui.available_width() - 12.0);
    let mut format = Theme::text(Face::Text, size, ink);
    format.line_height = Some(size * 1.5);
    let mut job = LayoutJob::single_section(view.set.words.say(says).into(), format);
    (job.wrap.max_width, job.halign) = (wide, align);
    let said = view.set.job(job);
    let place = ui.allocate_response(vec2(ui.available_width(), said.size().y + 12.0), Sense::hover()).rect;
    let left = if align == Align::Center { place.center().x } else { place.left() + 6.0 };
    ui.painter().galley(pos2(left, place.top()), said, ink);
}

fn card(ui: &mut Ui, view: &View, all: &[(Seat, Cow<Mochi>)], away: bool, orders: &mut Vec<Order>) {
    if all.is_empty() {
        return;
    }
    // Its sides are nearer to those of the screen than what the list has elsewhere.
    let wide = ui.available_width() + 2.0 * PAD;
    let rows: Vec<_> =
        all.iter().filter_map(|(seat, mochi)| Some(Row::of(&view.at(*seat)?, mochi, away, wide - 2.0 * PAD))).collect();
    let tall = 2.0 * PAD + rows.iter().map(|row| row.tall).sum::<f32>();
    let place = ui.allocate_response(vec2(wide - 2.0 * PAD, tall), Sense::hover()).rect.expand2(vec2(PAD, 0.0));
    // What scrolls ends where the list does elsewhere.
    ui.set_clip_rect(ui.clip_rect().expand2(vec2(PAD, 0.0)));
    let theme = view.set.theme;
    ui.painter().rect_filled(place, RADIUS_LG, if theme.dark { theme.card } else { theme.surface_2 });
    let mut top = place.top() + PAD;
    for ((seat, mochi), row) in all.iter().zip(rows) {
        let at = Rect::from_min_size(pos2(place.left() + PAD, top), vec2(wide - 2.0 * PAD, row.tall));
        top = at.bottom();
        if ui.is_rect_visible(at) {
            view.on(*seat, orders, |view, orders| row.show(ui, view, mochi, at, orders));
        }
    }
}

/// What is laid out of one before it is drawn.
struct Row {
    tall: f32,
    name: Arc<Galley>,
    line: Arc<Galley>,
    /// Where it goes once its turn is over.
    leaves: Option<Arc<Galley>>,
    away: bool,
    /// What leads the line: the mark of a state is drawn, the rest is a sign.
    marked: bool,
    sign: Option<char>,
    /// Its machine, when that is not the one of this page.
    machine: Option<char>,
    end: Option<Arc<Galley>>,
    unread: Option<Arc<Galley>>,
}

impl Row {
    fn of(view: &View, mochi: &Mochi, away: bool, wide: f32) -> Self {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let unread = card::unread(view, mochi);
        let reached = view.machines.reached(view.seat);
        let machine = view.machines.tells(view.seat).then(|| sign_of(view.machines, view.seat));
        let small = |said: String| meta(set, said, theme.subtle);
        let since = mochi.thread.filter(|_| mochi.state == State::Works);
        let since = since.and_then(|thread| view.store.thread(thread)?.running_since);
        let end = if reached != Reached::Ready {
            Some(small(format!("{} · {}", view.machines.name(view.seat), words.say(reached.word()))))
        } else if let Some(since) = since {
            set.ctx.request_repaint_after_secs(1.0);
            Some(small(elapsed(words, since, Time::now())))
        } else {
            mochi.last.as_ref().filter(|_| unread == 0).map(|(at, _)| small(words.ago(*at)))
        };
        let unread = (unread > 0 && since.is_none()).then(|| {
            let count = if unread > 99 { "99+".into() } else { unread.to_string() };
            set.line(count, Theme::text(Face::Title, TEXT_META, theme.background), 60.0)
        });
        let sides = 12.0
            + end.as_ref().map_or(0.0, |end| end.size().x + 8.0)
            + unread.as_ref().map_or(0.0, |count| pill(count) + 8.0)
            + if mochi.pinned { 20.0 } else { 0.0 };
        let left = TEXT + if machine.is_some() { 22.0 } else { 0.0 };
        let badge = if mochi.builtin { builtin::width(set) + 6.0 } else { 0.0 };
        let is_new = unread.is_some();
        let ink = if mochi.asleep { theme.muted } else { theme.foreground };
        let name = Theme::text(if is_new { Face::Title } else { Face::Medium }, TEXT_READING, ink);
        let name = set.line(&mochi.name, name, (wide - left - sides - badge).max(24.0));
        let marked = matches!(mochi.state, State::Works | State::Waits | State::Failed);
        let sign = match mochi.state {
            State::Queued => Some(icon::HOURGLASS),
            State::New | State::Rests if mochi.asleep => Some(icon::MOON),
            _ => None,
        };
        let room = wide - left - 12.0 - if marked || sign.is_some() { 18.0 } else { 0.0 };
        let rests = matches!(mochi.state, State::New | State::Rests);
        let (face, ink) = if is_new && rests { (Face::Medium, theme.foreground) } else { (Face::Text, theme.subtle) };
        let mut format = Theme::text(face, TEXT_META, ink);
        format.line_height = Some(LINE);
        let mut line = LayoutJob::single_section(
            if away { words.say(ARCHIVED).into() } else { says(view, mochi).replace('\n', " ") },
            format,
        );
        let rows = if mochi.state == State::Failed { WHOLE } else { 1 };
        (line.wrap.max_width, line.wrap.max_rows) = (room, rows);
        let line = set.job(line);
        let status =
            view.store.facts.known::<Get>().and_then(|known| known.status.iter().find(|it| it.agent_id == mochi.id));
        let leaves = status.and_then(|status| status.leaving.as_ref()).map(|leaving| {
            set.line(moves::leaves(view, leaving), Theme::text(Face::Text, 12.0, theme.muted), wide - left - 30.0)
        });
        let under = if leaves.is_some() { LINE } else { 0.0 };
        let tall = (NAME + 2.0 + line.rows.len() as f32 * LINE + under + 20.0).max(ROW);
        Self { tall, name, line, leaves, away, marked, sign, machine, end, unread }
    }

    fn show(self, ui: &Ui, view: &View, mochi: &Mochi, place: Rect, orders: &mut Vec<Order>) {
        let (set, theme) = (view.set, view.set.theme);
        let on = card::is_on(view, mochi);
        if on {
            ui.painter().rect_filled(place, RADIUS_MD, theme.active);
        }
        let id = Id::unique(("mochi", view.seat, mochi.id));
        let pressed = press(ui, id, place, &super::said(view, mochi).join(", "), Look::Bare, theme);
        let (mut left, middle) = (place.left() + 10.0, place.center().y);
        if let Some(sign) = self.machine {
            let is_away = view.machines.reached(view.seat) != Reached::Ready;
            let ink = if is_away { theme.danger } else { theme.muted };
            let sign = set.icon(sign, 14.0, ink);
            ui.painter().galley(pos2(left, middle - sign.size().y / 2.0), sign, ink);
            left += 22.0;
        }
        let lit = on || mochi.state != State::Rests;
        let stand = Stand { state: mochi.state, asleep: mochi.asleep, lit, round: FACE };
        orders.extend(mochi.portrait.show(ui, set, pos2(left + 20.0, middle), stand).map(Order::Portrait));
        left += TEXT - 10.0;
        let words = self.line.size().y;
        let top = middle - (NAME + 2.0 + words + if self.leaves.is_some() { LINE } else { 0.0 }) / 2.0;
        self.ends(ui, set, mochi.pinned, pos2(place.right() - 12.0, top + NAME / 2.0));
        let after = pos2(left + self.name.size().x + 6.0, top + NAME / 2.0);
        ui.painter().galley(pos2(left, top + (NAME - self.name.size().y) / 2.0), self.name, theme.foreground);
        if mochi.builtin {
            builtin::sign(ui, set, after);
        }
        let under = pos2(left, top + NAME + 2.0);
        let mark = under + vec2(6.5, LINE / 2.0);
        if self.marked {
            state::mark(ui, set, mochi.state, mark);
        } else if let Some(sign) = self.sign {
            let sign = set.icon(sign, 13.0, theme.subtle);
            ui.painter().galley(mark - sign.size() / 2.0, sign, theme.subtle);
        }
        let step = if self.marked || self.sign.is_some() { 18.0 } else { 0.0 };
        ui.painter().galley(under + vec2(step, 0.0), self.line, theme.subtle);
        if let Some(leaves) = self.leaves {
            let at = under + vec2(0.0, words + LINE / 2.0);
            let sign = set.icon(icon::MOVE, 12.0, theme.muted);
            ui.painter().galley(at - vec2(0.0, sign.size().y / 2.0), sign, theme.muted);
            ui.painter().galley(at + vec2(18.0, -leaves.size().y / 2.0), leaves, theme.muted);
        }
        if pressed.clicked() {
            orders.push(face::open(mochi));
        }
        if !self.away {
            face::menu(ui, view, mochi, &pressed, orders);
        }
    }

    /// Its pin, then how many of its answers were not read or when it last spoke, up to `right`.
    fn ends(&self, ui: &Ui, set: &Setter, pinned: bool, right: Pos2) {
        let (theme, mut left) = (set.theme, right.x);
        if let Some(count) = &self.unread {
            let place = Rect::from_min_max(pos2(left - pill(count), right.y - 9.0), pos2(left, right.y + 9.0));
            ui.painter().rect_filled(place, 9, theme.foreground);
            ui.painter().galley(place.center() - count.size() / 2.0, count.clone(), theme.background);
            left = place.left() - 8.0;
        }
        if let Some(end) = &self.end {
            left -= end.size().x;
            ui.painter().galley(pos2(left, right.y - end.size().y / 2.0), end.clone(), theme.subtle);
            left -= 8.0;
        }
        if pinned {
            let pin = set.icon(icon::PIN, 12.0, theme.muted);
            ui.painter().galley(pos2(left - 12.0, right.y - pin.size().y / 2.0), pin, theme.muted);
        }
    }
}

fn pill(count: &Galley) -> f32 {
    (count.size().x + 10.0).max(18.0)
}

/// What stands under its name. At rest: what it said that nobody read, else when it wakes, else the last it said.
fn says(view: &View, mochi: &Mochi) -> String {
    let rests = matches!(mochi.state, State::New | State::Rests) && !mochi.asleep;
    let last = || mochi.last.as_ref().map(|(_, said)| said.clone()).filter(|said| !said.is_empty());
    let wake = || mochi.wake.as_ref().map(|wake| view.set.words.next_wake(wake.at, &wake.label));
    let is_new = card::unread(view, mochi) > 0;
    let said = if is_new { last().or_else(wake) } else { wake().or_else(last) };
    said.filter(|_| rests).unwrap_or_else(|| card::line(view, mochi).0)
}

/// The beginning of a message on one line, without the marks of Markdown.
pub fn preview(text: &str) -> String {
    let end = text.char_indices().nth(400).map_or(text.len(), |(at, _)| at);
    let (mut rest, mut said) = (&text[..end], String::new());
    while let Some(letter) = rest.chars().next() {
        if let Some(code) = rest.strip_prefix("```") {
            rest = code.split_once('\n').map_or("", |(_, code)| code);
            said.push(' ');
        } else if let Some((name, after)) = link(rest.strip_prefix('!').unwrap_or(rest)) {
            said.push_str(name);
            rest = after;
        } else {
            let run = rest.len() - rest.trim_start_matches(letter).len();
            let (marks, after) = rest.split_at(run);
            let begins = said.trim_end_matches(' ').chars().next_back().is_none_or(|last| last == '\n');
            let [before, next] = [said.chars().next_back(), after.chars().next()];
            let between = |is: fn(char) -> bool| before.is_some_and(is) && next.is_some_and(is);
            let is_mark = match letter {
                '`' | '|' => true,
                '#' => begins && next == Some(' '),
                '>' => begins,
                '~' => run > 1,
                // As a name has it, or a product.
                '*' | '_' => run > 1 || !between(char::is_alphanumeric) && !between(char::is_whitespace),
                _ => false,
            };
            said.push_str(if is_mark { "" } else { marks });
            rest = after;
        }
    }
    said.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name of the link that a text begins with, and what comes after it.
fn link(text: &str) -> Option<(&str, &str)> {
    let (name, after) = text.strip_prefix('[')?.split_once("](")?;
    let (_, after) = after.split_once(')')?;
    (!name.contains([']', '\n'])).then_some((name, after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_told_on_one_line() {
        let said = "## Done\n\nThe **export** is in [the file](a/b.csv), not in [x].\n```rust\nlet a = 1;\n```\n> Good";
        assert_eq!(preview(said), "Done The export is in the file, not in [x]. let a = 1; Good");
        assert_eq!(preview(&"é".repeat(900)).chars().count(), 400);
        let said = "PR #17 moves `~/a_file.rs`, _not_ (*yet*) 2 * 3 -> __6__";
        assert_eq!(preview(said), "PR #17 moves ~/a_file.rs, not (yet) 2 * 3 -> 6");
    }
}
