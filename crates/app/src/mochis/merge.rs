//! Several mochis made into one. What goes where is said before it is done, and it can be undone after.

mod boxes;
mod lines;
pub mod plan;

use boxes::UNMERGE;

use crate::{
    app::{Order, View},
    desk::sure::Sure,
    facts::Mark,
    folders::{room, whole},
    form::{self, Written},
    menu,
    sheet::{Look, icon_button},
    texts::{CLOSE, Text, WEIGHS},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    MochiId, RequestId,
    merges::{
        Block, Candidate, Merge, MergeParams, Merged, Origins, Preview, PreviewParams, Previewed, Undo, UndoParams,
    },
    mochis::{Get, Profile, Snapshot, Standing, State},
};
use egui::{Align2, Area, Frame, Id, Margin, Order as Layer, Rect, Sense, Ui, WidgetInfo};
use egui::{accesskit::Role, pos2, vec2};

const ITEM: Text = Text("Merge into one", "Regrouper dans un seul");
const NEEDS_TWO: Text = Text("A merge takes two mochis or more", "Un regroupement demande au moins deux mochis");
const TITLE: Text = Text("Merge mochis", "Regrouper des mochis");
const INTRO: Text = Text(
    "Check the ones that go together: they become one mochi. Its memory stays light: a short map, and a notebook per domain it opens only when the subject comes up.",
    "Cochez ceux qui vont ensemble\u{a0}: ils deviennent un seul mochi. Sa mémoire reste légère\u{a0}: une carte courte, et un carnet par domaine qu'il n'ouvre que quand le sujet arrive.",
);
const UNDO_IT: Text = Text("Undo the merge", "Défaire le regroupement");
const UNDO_SURE: Text = Text("Undo the merge of {}?", "Défaire le regroupement de {}\u{a0}?");
const TO_MERGE: Text = Text("Back to the merge", "Revenir au regroupement");
/// How long a name can be.
const LONGEST: usize = 80;
const WIDE: f32 = 860.0;
const TALL: f32 = 620.0;
const NARROW: f32 = 560.0;

/// The dialog while it is open.
pub struct Merging {
    /// The one whose menu opened it: the merged one takes its face.
    into: MochiId,
    checked: Vec<MochiId>,
    /// Those that were checked and cannot join for now. They are checked again once they can.
    away: Vec<MochiId>,
    /// Nothing until the core said what the first one is called.
    name: Option<String>,
    written: Written,
    /// What would come of it is asked, for these.
    asked: Option<Mark>,
    /// What the core said last, or why it said nothing.
    said: Option<Previewed>,
    problem: Option<String>,
    /// How they all stood when it was asked.
    moment: Moment,
    /// It is being merged, or unmerged.
    merges: Option<Mark>,
    undoes: Option<Mark>,
    /// The same request again makes no second mochi.
    request: Option<(Vec<MochiId>, String, String)>,
    refusal: Option<String>,
    done: Option<Done>,
    /// The person went to the conversation of one of them, and comes back.
    aside: bool,
    /// The first line took the keyboard.
    held: bool,
}

/// One that was just made, how many there were, and those there are.
struct Done {
    merged: Merged,
    before: usize,
    asked: Mark,
    after: Option<Vec<Candidate>>,
}

/// What changes who can be merged: how each stands, and what it is.
type Moment = Vec<(MochiId, u64, Option<State>)>;

fn moment(known: Option<&Snapshot>) -> Moment {
    let Some(known) = known else { return Moment::new() };
    let state = |id| known.status.iter().find(|status| status.agent_id == id).map(|status| status.state);
    known.profiles.iter().map(|profile| (profile.id, profile.revision, state(profile.id))).collect()
}

/// The lines of the menu of a mochi that open it, and that undo one. One that comes with Boite has none.
pub fn items(ui: &mut Ui, view: &View, profile: &Profile, orders: &mut Vec<Order>) {
    if profile.builtin.is_some() || view.store.features.get("botMerge") != Some(&true.into()) {
        return;
    }
    let known = view.store.facts.known::<Get>();
    let one = |profile: &&Profile| profile.builtin.is_none() && profile.own.status != Standing::Archived;
    let may = known.is_some_and(|known| known.profiles.iter().filter(one).count() > 1);
    let words = view.set.words;
    ui.add_enabled_ui(may, |ui| {
        let chosen = match may {
            true => menu::item(ui, view.set, icon::MERGE, words.say(ITEM)),
            false => menu::told(ui, view.set, icon::MERGE, words.say(ITEM), words.say(NEEDS_TWO)),
        };
        orders.extend(chosen.then_some(Order::Merge(profile.id)));
    });
    let status = known.and_then(|known| known.status.iter().find(|status| status.agent_id == profile.id));
    let Some(made) = status.and_then(|status| status.merged.as_ref()) else { return };
    ui.add_enabled_ui(made.undo.is_none(), |ui| {
        let chosen = match made.undo {
            None => menu::item(ui, view.set, icon::UNDO, words.say(UNDO_IT)),
            Some(why) => menu::told(ui, view.set, icon::UNDO, words.say(UNDO_IT), words.say(plan::kept(why))),
        };
        orders.extend(chosen.then(|| undoes(words, profile, made)));
    });
}

/// Asks before it brings back those that one was made of.
fn undoes(words: &Words, profile: &Profile, made: &Origins) -> Order {
    let name = &profile.own.name;
    let names = made.from.iter().map(|old| &*old.name).collect::<Vec<_>>().join(", ");
    let body = words.either(
        format!("{names} come back as they were, with their routines, triggers and desk. {name} is archived with what it learned."),
        format!("{names} reviennent comme avant, avec leurs routines, déclencheurs et bureau. {name} est archivé avec ce qu'il a appris."),
    );
    let request_id = Some(RequestId::new().to_string());
    let order = Order::tell::<Undo>(UndoParams { agent_id: profile.id, request_id });
    Order::Sure(Box::new(Sure::of(words.fill(UNDO_SURE, name), body, UNMERGE, order)))
}

impl Merging {
    pub fn of(into: MochiId) -> Self {
        Self {
            into,
            checked: vec![into],
            away: Vec::new(),
            name: None,
            written: Written::new(),
            asked: None,
            said: None,
            problem: None,
            moment: Moment::new(),
            merges: None,
            undoes: None,
            request: None,
            refusal: None,
            done: None,
            aside: false,
            held: false,
        }
    }

    /// Draws it over the window, or only the way back to it. Says whether it stays.
    pub fn show(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        self.hear(view, orders);
        if self.aside {
            return self.waits(ui, view);
        }
        let theme = view.set.theme;
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(20)).fill(theme.overlay());
        let room = room(ui.ctx());
        // One side is under the other where both have no room beside it.
        let is_narrow = room.x < NARROW;
        let size = vec2(room.x.min(WIDE), room.y.clamp(if is_narrow { 520.0 } else { 300.0 }, TALL));
        let shown = whole(ui, Id::unique("merge"), frame, |ui| {
            let place = ui.allocate_response(size, Sense::hover()).rect;
            let (shuts, under) = self.head(ui, view, place);
            let rest = place.with_min_y(under.max(place.top() + 76.0));
            let (left, right) = if is_narrow {
                rest.split_top_bottom_at_fraction(0.42)
            } else {
                rest.split_left_right_at_x(rest.left() + (rest.width() - 16.0) * 0.46)
            };
            let right = if is_narrow { right } else { right.with_min_x(right.left() + 16.0) };
            self.left(ui, view, left, orders);
            self.right(ui, view, right, orders);
            shuts
        });
        // What is on its way says here what came of it.
        self.is_sent() || !(shown.inner || shown.should_close())
    }

    fn is_sent(&self) -> bool {
        self.merges.is_some() || self.undoes.is_some()
    }

    /// Says whether it is closed, and where what follows begins.
    fn head(&self, ui: &mut Ui, view: &View, place: Rect) -> (bool, f32) {
        let (set, theme) = (view.set, view.set.theme);
        let wide = place.width() - 48.0;
        let title = set.line(set.words.say(TITLE), Theme::text(Face::Title, TEXT_BODY + 2.0, theme.foreground), wide);
        let intro = set.text(set.words.say(INTRO), Theme::text(Face::Text, TEXT_META, theme.muted), wide);
        let under = place.top() + 28.0 + intro.size().y + 12.0;
        for (at, said) in [(place.min, title), (place.min + vec2(0.0, 28.0), intro)] {
            let read =
                ui.interact(Rect::from_min_size(at, said.size()), Id::unique(("merge", said.text())), Sense::hover());
            read.widget_info(|| WidgetInfo::labeled(Role::Label, true, said.text()));
            ui.painter().galley(at, said, theme.foreground);
        }
        let close = pos2(place.right() - 14.0, place.top() + 12.0);
        (icon_button(ui, set, close, icon::CLOSE, 16.0, set.words.say(CLOSE), true), under)
    }

    /// Only a bar while the person reads or answers one of them. Coming back asks again who can be merged.
    fn waits(&mut self, ui: &Ui, view: &View) -> bool {
        let set = view.set;
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(8));
        let area = Area::new(Id::unique("merge aside")).order(Layer::Foreground);
        let shown = area.anchor(Align2::CENTER_TOP, vec2(0.0, 56.0)).show(ui.ctx(), |ui| {
            let does = set.words.say(TO_MERGE);
            let inside = |ui: &mut Ui| {
                let wide = form::button_wide(set, does);
                let place = ui.allocate_response(vec2(wide + 44.0, form::CONTROL), Sense::hover()).rect;
                let back = form::button(ui, set, place.with_max_x(place.left() + wide), ("", does), Look::Primary);
                let close = pos2(place.right() - 16.0, place.center().y);
                (back, icon_button(ui, set, close, icon::CLOSE, 14.0, set.words.say(CLOSE), true))
            };
            frame.show(ui, inside).inner
        });
        let (back, shuts) = shown.inner;
        if back {
            self.aside = false;
            self.again();
        }
        !shuts
    }

    /// The core changed something of the mochis: one may be free that was at work, which its own state does not say. An
    /// answer that is on its way may be of before.
    pub fn doubts(&mut self) {
        let mut candidates = self.said.iter().flat_map(|said| &said.candidates);
        if self.asked.is_some() || candidates.any(|one| one.blocked == Some(Block::Busy)) {
            self.moment.clear();
        }
    }

    /// Asks once more, at the next frame.
    fn again(&mut self) {
        (self.asked, self.moment, self.problem) = (None, Moment::new(), None);
        self.said = self.said.take().map(|said| Previewed { plan: None, ..said });
    }

    /// Takes what the core answered, and asks what is no longer known.
    fn hear(&mut self, view: &View, orders: &mut Vec<Order>) {
        let facts = &view.store.facts;
        if let Some(answer) = self.merges.and_then(|mark| facts.to::<Merge>(mark)) {
            self.merges = None;
            match answer {
                Ok(merged) => {
                    let before = self.said.as_ref().map_or(0, |said| said.candidates.len());
                    let asked = Mark::next();
                    orders.push(Order::learn_to::<Preview>(asked, PreviewParams { agent_ids: Vec::new(), into: None }));
                    self.done = Some(Done { merged: merged.clone(), before, asked, after: None });
                }
                Err(why) => self.refusal = Some(why.into()),
            }
        }
        if let Some(answer) = self.undoes.and_then(|mark| facts.to::<Undo>(mark)) {
            self.undoes = None;
            match answer {
                Ok(_) => {
                    // As it was before, with the same ones checked.
                    (self.done, self.request) = (None, None);
                    self.again();
                }
                Err(why) => self.refusal = Some(why.into()),
            }
        }
        if let Some(done) = &mut self.done {
            if let Some(Ok(said)) = done.after.is_none().then(|| facts.to::<Preview>(done.asked)).flatten() {
                done.after = Some(said.candidates.clone());
            }
            return;
        }
        if let Some(answer) = self.asked.and_then(|mark| facts.to::<Preview>(mark)) {
            self.asked = None;
            match answer {
                Ok(said) => self.learn(said),
                Err(why) => self.problem = Some(why.into()),
            }
        }
        let now = moment(facts.known::<Get>());
        if !self.aside && !self.is_sent() && self.moment != now {
            self.moment = now;
            self.ask(orders);
        }
    }

    fn ask(&mut self, orders: &mut Vec<Order>) {
        let mark = Mark::next();
        let params = PreviewParams { agent_ids: self.checked.clone(), into: Some(self.into) };
        (self.asked, self.problem) = (Some(mark), None);
        orders.push(Order::learn_to::<Preview>(mark, params));
    }

    /// One that cannot join for now is not checked meanwhile, and what comes of the others is asked.
    fn learn(&mut self, said: &Previewed) {
        let find = |id: &MochiId| said.candidates.iter().find(|one| one.agent_id == *id);
        if self.name.is_none() {
            self.name = find(&self.into).map(|one| one.name.clone());
        }
        let is_free = |id: &MochiId| find(id).is_some_and(|one| one.blocked.is_none());
        let all: Vec<_> = self.checked.iter().chain(&self.away).copied().collect();
        let before = std::mem::take(&mut self.checked);
        (self.checked, self.away) = all.into_iter().partition(is_free);
        if self.checked != before {
            self.moment.clear();
        }
        self.said = Some(said.clone());
    }

    fn toggle(&mut self, id: MochiId, orders: &mut Vec<Order>) {
        let before = self.checked.len();
        self.checked.retain(|other| *other != id);
        if self.checked.len() == before {
            self.checked.push(id);
        }
        self.refusal = None;
        self.ask(orders);
    }

    /// What the core said of those that are checked now, and of no others.
    fn plan(&self) -> Option<&api::merges::Plan> {
        let plan = self.said.as_ref()?.plan.as_ref()?;
        let is_same = plan.agent_ids.len() == self.checked.len();
        (is_same && self.checked.iter().all(|id| plan.agent_ids.contains(id))).then_some(plan)
    }

    fn called(&self) -> &str {
        self.name.as_deref().unwrap_or_default().trim()
    }

    /// The plan is that of this moment, and nothing keeps it from being done.
    fn is_ready(&self) -> bool {
        let is_known = self.asked.is_none() && self.problem.is_none() && !self.is_sent();
        is_known && !self.called().is_empty() && self.plan().is_some_and(|plan| plan.problems.is_empty())
    }

    fn submit(&mut self, orders: &mut Vec<Order>) {
        let Some(plan) = self.plan().filter(|_| self.is_ready()) else { return };
        let (agent_ids, into, name) = (plan.agent_ids.clone(), plan.into, self.called().to_string());
        // After a line that broke, the same request says what came of it.
        let same = self.request.take().filter(|(ids, called, _)| *ids == agent_ids && *called == name);
        let request = same.unwrap_or_else(|| (agent_ids.clone(), name.clone(), RequestId::new().to_string()));
        let params = MergeParams { agent_ids, into, name, request_id: Some(request.2.clone()) };
        let mark = Mark::next();
        (self.merges, self.request, self.refusal) = (Some(mark), Some(request), None);
        orders.push(Order::learn_to::<Merge>(mark, params));
    }

    fn undo(&mut self, id: MochiId, orders: &mut Vec<Order>) {
        let mark = Mark::next();
        (self.undoes, self.refusal) = (Some(mark), None);
        let request_id = Some(RequestId::new().to_string());
        orders.push(Order::learn_to::<Undo>(mark, UndoParams { agent_id: id, request_id }));
    }
}

/// What it does, on one line, and how much it remembers.
fn sub(words: &Words, one: &Candidate) -> String {
    let size = words.fill(WEIGHS, words.short(one.memory as u64));
    match one.domain.trim().lines().next() {
        Some(domain) if !domain.is_empty() => format!("{domain} · {size}"),
        _ => size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_while_it_asks_is_asked_about_again() {
        let asks = |asked| {
            let known = vec![(MochiId::new(), 1, None)];
            let mut merging = Merging { asked, moment: known, ..Merging::of(MochiId::new()) };
            merging.doubts();
            merging.moment.is_empty()
        };
        assert!(asks(Some(Mark::next())), "the answer that comes may be of before");
        assert!(!asks(None), "nobody was at work");
    }
}
