//! The head of a project: its tile, the sign of its machine, its name, then how many of its conversations wait, work,
//! are done or archived. The counts that the rows under it say already are not said twice.

use super::{
    Counts, Open, Pressed, actions, id,
    signs::{gone, is_renamed, label, rename, signs, work},
};
use crate::{
    app::{Order, Reached, View},
    menu,
    naming::Naming,
    order::{Card, State},
    phrases::Counted,
    sheet::{Look, Setter, meta, press},
    sidebar::{
        fold::{figures, tell},
        rollup::Rollup,
    },
    state,
    texts::{ACTIONS_OF, FAILED, NEEDS_YOU, Text, WORKING_WORD},
    theme::{Face, RADIUS_MD, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::{ProjectId, projects::Project};
use egui::{Color32, DragAndDrop, Galley, Id, Popup, Pos2, Rect, Ui, pos2, vec2};
use std::sync::Arc;

/// The room of the button at its end, which its counts leave free.
const MORE: f32 = 36.0;
/// The room of a figure of how many need the person.
const FIGURE: f32 = 7.5;
/// Of a sign in a count.
const SIGN: f32 = 16.0;
/// The least room of a name.
const LEAST: f32 = 44.0;

/// How much a list this wide has room for. What does not stand in the head has a line under it.
#[derive(Clone, Copy)]
pub struct Room(pub f32);

impl Room {
    /// Whether how many work stands beside how many need the person.
    pub fn has_working(self) -> bool {
        self.0 > 344.0
    }

    pub fn has_archived(self) -> bool {
        self.0 > 280.0
    }

    /// Whether a row says in words that it waits.
    fn has_words(self, french: bool) -> bool {
        self.0 >= if french { 256.0 } else { 236.0 }
    }
}

pub fn head(
    ui: &mut Ui,
    view: &View,
    (project, card): (&Project, &Card),
    (rect, counts, open): (Rect, &Counts, Open),
    naming: &mut Option<Naming>,
    orders: &mut Vec<Order>,
) -> Option<Pressed> {
    let (set, theme, middle) = (view.set, view.set.theme, rect.center().y);
    let (id, room) = (id(project.id), Room(rect.width() + 8.0));
    let away = view.machines.reached(view.seat) != Reached::Ready;
    let gone = project.missing == Some(true);
    let left = |ui: &Ui| signs(ui, view, (project, open, room), pos2(rect.left() + 5.0, middle));
    if is_renamed(project, naming) {
        let left = left(ui);
        rename(ui, set, rect.with_min_x(left), naming, orders);
        return None;
    }
    let pressed = press(ui, id, rect, &project.name, Look::Drawn, theme);
    menu::beside(ui, &pressed, |ui| actions(ui, view, (project, open), orders));
    let left = left(ui);

    let after = After::of(view, card, (counts, open, gone, away));
    let ink = if gone { theme.muted } else { theme.foreground };
    let name = |wide| set.line(&project.name, Theme::text(Face::Title, TEXT_TITLE, ink), wide);
    // A finger points at no sign to read which machine it stands for.
    let is_named = open.twin || crate::phone::is_on(ui.ctx()) && view.machines.tells(view.seat);
    let (whole, host) = (name(f32::INFINITY), is_named.then(|| meta(set, view.machines.name(view.seat), theme.muted)));
    let beside = host.as_ref().map_or(0.0, |host| 8.0 + host.size().x);
    let end = if room.0 < 240.0 { rect.right() } else { rect.right() - MORE };
    let mut pills = Pills { ui, view, project: project.id, right: end, middle, away, pressed: None };
    let free = end - 6.0 - left - whole.size().x - beside - after.wide;
    pills.show(&project.name, counts, (open, room), free);
    let (right, pill) = (pills.right, pills.pressed);

    let most = (right - 4.0 - left - after.wide).max(LEAST);
    let mut ends = left + whole.size().x.min(most);
    match host {
        Some(_) if whole.size().x + beside > most => {
            let host = set.line(view.machines.name(view.seat), Theme::text(Face::Text, TEXT_META, theme.muted), most);
            ends = ends.max(left + host.size().x);
            let name = name(most);
            ui.painter().galley(pos2(left, middle - 8.5 - name.size().y / 2.0), name, ink);
            ui.painter().galley(pos2(left, middle + 10.2 - host.size().y / 2.0), host, theme.muted);
        }
        host => {
            ui.painter().galley(pos2(left, middle - whole.size().y / 2.0), name(most), ink);
            if let Some(host) = host {
                let at = pos2(ends + 8.0, middle - host.size().y / 2.0);
                ends = at.x + host.size().x;
                ui.painter().galley(at, host, theme.muted);
            }
        }
    }
    after.show(ui, set, id, pos2(ends + 8.0, middle));
    if is_pointed(ui, id, rect) {
        more(ui, view, (project, open), pos2(rect.right() - 18.0, middle), orders);
    }
    if naming.is_none() && !pressed.dragged() {
        pressed.clone().on_hover_text(format!("{}\n{}", project.name, project.path));
    }
    pill.map(Pressed::Count).or(pressed.clicked().then_some(Pressed::Name))
}

/// What follows the name: the chevron, then how many conversations a folded one has and what they do.
struct After {
    folded: bool,
    total: Option<(Arc<Galley>, String)>,
    gone: bool,
    rollup: Option<Rollup>,
    wide: f32,
}

impl After {
    fn of(view: &View, card: &Card, (counts, open, gone, away): (&Counts, Open, bool, bool)) -> Self {
        let set = view.set;
        let total = open.folded.then(|| {
            let many = Text("{} conversations", "{} conversations");
            let one = Text("{} conversation", "{} conversation");
            let said = set.words.fill(if card.total == 1 { one } else { many }, card.total);
            (meta(set, card.total.to_string(), set.theme.muted), said)
        });
        let rollup = Rollup::of(card.rows.iter()).filter(|rollup| {
            let is_said = matches!(rollup.state, State::Waits | State::Failed);
            open.folded && !away && counts.working == 0 && !is_said
        });
        let wide = 24.0
            + total.as_ref().map_or(0.0, |(total, _)| 8.0 + total.size().x)
            + if gone { 21.0 } else { 0.0 }
            + rollup.map_or(0.0, |rollup| 8.0 + rollup.wide(set));
        Self { folded: open.folded, total, gone, rollup, wide }
    }

    fn show(self, ui: &Ui, set: &Setter, id: Id, at: Pos2) {
        let theme = set.theme;
        crate::sidebar::fold::caret(ui, set, (id, 16.0), at + vec2(8.0, 0.0), (!self.folded, theme.muted));
        let mut left = at.x + 24.0;
        if let Some((total, said)) = self.total {
            let place = Rect::from_min_size(pos2(left, at.y - total.size().y / 2.0), total.size());
            ui.painter().galley(place.min, total, theme.muted);
            label(ui, id.with("total"), place, &said);
            left = place.right() + 8.0;
        }
        if self.gone {
            gone(ui, set, id, pos2(left, at.y));
            left += 21.0;
        }
        if let Some(rollup) = self.rollup {
            rollup.show(ui, set, id.with("rollup"), pos2(left, at.y));
        }
    }
}

/// The button at its end. A list with no room to spare has it over the counts.
fn more(ui: &Ui, view: &View, (project, open): (&Project, Open), at: Pos2, orders: &mut Vec<Order>) {
    let set = view.set;
    ui.painter().rect_filled(Rect::from_center_size(at, vec2(32.0, 32.0)), RADIUS_MD, set.theme.card);
    let name = set.words.fill(ACTIONS_OF, &project.name);
    let more = menu::slight(ui, set, id(project.id).with("more"), at, (icon::MORE, 15.0), &name);
    menu::about(&more, &project.name, |ui| actions(ui, view, (project, open), orders));
}

/// Under the pointer, or once the keyboard is on the name or on its button. A finger points at nothing: a phone always has
/// it.
fn is_pointed(ui: &Ui, id: Id, rect: Rect) -> bool {
    let focused = ui.memory(|memory| memory.focused());
    // What takes a conversation has nothing to press.
    crate::phone::is_on(ui.ctx())
        || ui.rect_contains_pointer(rect) && !DragAndDrop::has_any_payload(ui.ctx())
        || focused.is_some_and(|focused| [id, id.with("more")].contains(&focused))
        || Popup::is_id_open(ui.ctx(), id.with("more").with("popup"))
        || menu::is_beside(ui, id)
}

/// The counts at the end of a head, drawn from its right to its left.
struct Pills<'a> {
    ui: &'a Ui,
    view: &'a View<'a>,
    project: ProjectId,
    right: f32,
    middle: f32,
    away: bool,
    pressed: Option<Counted>,
}

impl Pills<'_> {
    /// `free` is what the name leaves them: how many work loses its word first, then how many wait, then the name is cut.
    fn show(&mut self, name: &str, counts: &Counts, (open, room): (Open, Room), free: f32) {
        let words = self.view.set.words;
        let needs = counts.needs();
        let all = [
            (Counted::Archived, counts.archived, open.archived, open.folded || room.has_archived()),
            (Counted::Done, counts.done, open.done, true),
            (Counted::Working, counts.working, open.working && open.grouped, open.tells_working(needs, room)),
        ];
        let all = all.into_iter().filter(|(_, count, _, stands)| *count > 0 && *stands).collect::<Vec<_>>();
        let pad = if room.0 > 320.0 && all.len() + usize::from(needs > 0) < 2 { 8.0 } else { 4.0 };
        let ink = self.view.set.theme.muted;
        let least = all.iter().map(|(_, count, ..)| 21.0 + figures(*count) + 2.0 * pad + 2.0);
        let mut free = free - least.sum::<f32>();
        let fails = counts.waiting == 0;
        let waits = (needs > 0).then(|| {
            let ink = if fails { self.view.set.theme.danger } else { self.view.set.theme.live };
            let number = Theme::text(Face::Title, TEXT_META, ink);
            let number = self.view.set.line(needs.to_string(), number, f32::INFINITY);
            free -= 16.0 + number.size().x.max(FIGURE) + 2.0 * pad + 2.0;
            (number, ink)
        });
        let word = self.text(words.say(if fails { FAILED } else { NEEDS_YOU }), ink);
        let says = waits.is_some() && (open.folded || !room.has_words(words.french)) && free >= word.size().x + 2.0;
        free -= if says { word.size().x + 2.0 } else { 0.0 };
        for (what, count, on, _) in all {
            let said = words.counted(name, count, what);
            let word = (what == Counted::Working).then(|| words.say(WORKING_WORD));
            let word = word.filter(|word| free >= self.text(word, ink).size().x + 1.0);
            // The rows say how each works, so the count opens nothing but the part they are grouped in.
            let does = what != Counted::Working || open.grouped;
            self.pill((what, count, pad), (&said, word), (on && !open.folded, does));
        }
        if let Some(number) = waits {
            self.needs((name, counts, pad), number, says.then_some(word));
        }
    }

    /// How many need the person: the count is no button, since their rows are the first ones.
    fn needs(
        &mut self,
        (name, counts, pad): (&str, &Counts, f32),
        number: (Arc<Galley>, Color32),
        word: Option<Arc<Galley>>,
    ) {
        let (set, theme, middle, (number, ink)) = (self.view.set, self.view.set.theme, self.middle, number);
        // As wide as any figure, so that its mark stays in place when it changes.
        let wide = number.size().x.max(FIGURE * counts.needs().to_string().len() as f32);
        let mut left = self.right - pad - (wide + number.size().x) / 2.0;
        self.ui.painter().galley(pos2(left, middle - number.size().y / 2.0), number, ink);
        left = self.right - pad - wide - 4.0;
        if let Some(word) = word {
            left -= 2.0 + word.size().x;
            self.ui.painter().galley(pos2(left, middle - word.size().y / 2.0), word, theme.muted);
            left -= 4.0;
        }
        let (state, half) = if counts.waiting == 0 { (State::Failed, 6.0) } else { (State::Waits, 4.0) };
        state::mark(self.ui, set, state, pos2(left - half, middle));
        let place = Rect::from_min_max(pos2(left - 8.0 - pad, middle - 16.0), pos2(self.right, middle + 16.0));
        self.right = place.left() - 2.0;
        let words = set.words;
        let failed = || words.counted("", counts.failed, Counted::Failed);
        let said = match (counts.waiting, counts.failed) {
            (0, failed) => words.counted(name, failed, Counted::Failed),
            (waiting, 0) => words.counted(name, waiting, Counted::Waiting),
            (waiting, _) => {
                let waits = words.counted(name, waiting, Counted::Waiting);
                format!("{waits}, {}", failed().trim_start_matches([' ', ':']))
            }
        };
        label(self.ui, Id::unique(("needs", self.project)), place, &said);
    }

    fn text(&self, text: &str, ink: Color32) -> Arc<Galley> {
        meta(self.view.set, text, ink)
    }

    fn pill(
        &mut self,
        (what, count, pad): (Counted, usize, f32),
        (said, word): (&str, Option<&str>),
        (on, does): (bool, bool),
    ) {
        let (set, theme, middle) = (self.view.set, self.view.set.theme, self.middle);
        let ink = if on { theme.foreground } else { theme.muted };
        let word = word.map(|word| self.text(word, ink));
        let mark = word.as_ref().map_or(SIGN, |word| 15.0 + word.size().x);
        let wide = pad + mark + 5.0 + figures(count) + pad;
        let place = Rect::from_min_size(pos2(self.right - wide, middle - 16.0), vec2(wide, 32.0));
        if on {
            self.ui.painter().rect_filled(place, RADIUS_MD, theme.active);
        }
        let id = Id::unique((what as u8, self.project));
        if does {
            let pressed = press(self.ui, id, place, said, Look::Bare, theme);
            self.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(on));
            if pressed.on_hover_text(said).clicked() {
                self.pressed = Some(what);
            }
        } else {
            label(self.ui, id, place, said);
        }
        let left = place.left() + pad;
        match what {
            Counted::Working => {
                let at = pos2(left + if word.is_some() { 5.0 } else { 9.0 }, middle);
                work(self.ui, theme, at, self.away);
            }
            Counted::Done | Counted::Archived | Counted::Waiting | Counted::Failed => {
                let mark = set.icon(if what == Counted::Done { icon::CHECKS } else { icon::ARCHIVE }, SIGN, ink);
                self.ui.painter().galley(pos2(left, middle - mark.size().y / 2.0), mark, ink);
            }
        }
        if let Some(word) = word {
            self.ui.painter().galley(pos2(left + 15.0, middle - word.size().y / 2.0), word, ink);
        }
        tell(self.ui, set, count, pos2(left + mark + 5.0, middle), ink);
        self.right = place.left() - 2.0;
    }
}
