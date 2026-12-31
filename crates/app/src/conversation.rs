//! The conversation on screen. Only the messages in view are laid out: of the others it knows a height, measured the last
//! time or guessed.

mod bar;
mod finger;
mod marks;
mod opening;
mod place;
mod room;
mod shown;
mod unread;

use crate::{
    agents,
    app::Order,
    edits, lit,
    mochis::Here,
    motion::{Arrival, arrive, entered},
    phone,
    rail::{Rail, WIDE},
    runs::Fold,
    said::{self, How, Reads, Scene, Shapes},
    score::Score,
    sheet::{Setter, Sheet, ring},
    store::{Conversation, Store},
    strip::{Open, Stage, Strip},
    texts::Text,
    theme::{FRAME_GAP, Theme},
    tool,
};
use api::{MessageId, ThreadId, TurnId, threads::Phase};
use egui::{Context, Event, EventFilter, Id, Key, Pos2, Rect, Role::Label, Sense, Ui, WidgetInfo, pos2, vec2};
use finger::Finger;
use marks::{Marks, Spots};
use place::{Place, arrange};
use room::Room;
use shown::{Shown, scored};
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
};
use unread::Unread;

const LAST: Text = Text("Latest message", "Dernier message");
const BOTTOM: f32 = 27.0;
/// How far an arrow goes.
const STEP: f32 = 40.0;
/// Older messages are asked for when the first known one is this near.
const NEAR: usize = 8;

pub use marks::Reading;
pub use opening::NotOpened;

/// What has the keyboard when it comes to what was said.
pub fn landing() -> Id {
    Id::unique("last message")
}

/// What a hand lights as one: all that is said in it.
fn own(thread: ThreadId) -> Id {
    Id::unique(("said", thread))
}

/// How wide what is said is, in a view.
fn wide(ui: &Ui, view: Rect) -> f32 {
    // A phone has no rail.
    let beside = if phone::is_on(ui.ctx()) { 27.0 } else { WIDE + 4.0 };
    (view.width() - 2.0 * beside).min(Theme::column(ui.ctx()))
}

/// Since when what the person just sent is on its way, if something is.
fn goes(ctx: &Context, store: &Store) -> Option<f64> {
    Some(entered(ctx, Id::unique(("goes", &store.going.first()?.id))))
}

#[derive(Default)]
pub struct Timeline {
    thread: Option<ThreadId>,
    place: Place,
    /// The first item in view, and where it was drawn.
    first: (usize, f32),
    laid: HashMap<MessageId, Laid>,
    /// What was done in each turn.
    strips: HashMap<TurnId, Strip>,
    /// Whether each turn has its wave, and a team its score. What was done is on the lines of the answer otherwise.
    pub wave: bool,
    pub score: Option<Score>,
    folds: HashSet<Fold>,
    /// Another number each time one opens, or closes.
    folded: u64,
    /// How the messages show, and what that was read from.
    shapes: (u64, Shapes),
    rail: Rail,
    /// The oldest message known when older ones were asked for.
    asked: Option<MessageId>,
    /// They did not come: they are asked for again once the person does something for it.
    missed: bool,
    /// Whether what waits for the person is out of sight.
    pub away: bool,
    /// Whether the cards of all those at work are in view.
    pub crew: bool,
    /// How far a page in an answer was scrolled past its end: the pointer over it is not ours.
    pushed: f32,
    finger: Finger,
    /// How many older messages came since it was drawn.
    older: usize,
    /// The words that a person looks for in it.
    marks: Marks,
    /// The conversation that was not there the last time, and since when.
    waits: Option<(ThreadId, f64)>,
    /// The conversation that could not be read, and why.
    pub refused: Option<(ThreadId, NotOpened)>,
    unread: Unread,
    /// The last message of the frame before, and those that came since a moment ago, which rise into their place.
    last: Option<MessageId>,
    came: Vec<(MessageId, f64)>,
    /// Since when what the person just sent is on its way under them all.
    goes: Option<f64>,
    room: Room,
    /// The messages whose turn had all of its changes asked for, and what was done by then.
    whole: HashMap<MessageId, u64>,
    /// The message to show, once it is known.
    pub goal: Option<MessageId>,
    /// What everything was laid out for: the width, the density, the palette, the language, and the state of the font atlas.
    ground: (u32, u32, (u64, usize), u32),
    atlas: u32,
}

#[derive(Default)]
struct Laid {
    known: Known,
    /// With the wave of its turn.
    height: f32,
    lead: Sheet,
    /// Gone once it is far from the screen: the height stays.
    sheet: Option<Sheet>,
    /// Where the words that are looked for are in it.
    spots: Spots,
    parts: said::Laid,
}

/// What a message was laid out from: itself, what its turn did, how its team is, whether it is the last one, whether its
/// conversation has a parent, how it shows, and whether nobody read from there on.
type Known = (u64, u64, u64, bool, bool, u64, bool);

impl Timeline {
    /// Opens a turn, or folds it.
    pub fn unfold(&mut self, turn: TurnId, open: Open) {
        self.strips.entry(turn).or_default().open = open;
        self.stay();
    }

    /// Scrolls it further at the next frame.
    pub fn push(&mut self, by: f32) {
        self.pushed += by;
    }

    /// Opens something, or closes it.
    pub fn fold(&mut self, fold: Fold) {
        let is_open = self.folds.contains(&fold);
        // Those of a series open and fold as one, by whichever comes first once older ones are there.
        let all = if let Fold::Series(turn) = fold { self.shapes.1.members(turn) } else { &[] };
        for fold in all.iter().map(|turn| Fold::Series(*turn)).chain([fold]) {
            if is_open {
                self.folds.remove(&fold)
            } else {
                self.folds.insert(fold)
            };
        }
        self.marks.leaves(fold);
        if let Fold::Output(step) = fold {
            self.strips.values_mut().for_each(|strip| strip.fold(step));
        }
        self.renew();
        self.stay();
    }

    /// Lays everything out again: not what was said, but what was done.
    pub fn renew(&mut self) {
        self.folded += 1;
        for laid in self.laid.values_mut() {
            laid.known = Known::default();
            laid.parts.refold();
        }
    }

    /// The person goes to another machine, where a conversation can have the same id.
    pub const fn leave(&mut self) {
        self.thread = None;
    }

    /// Lays everything out again for a person who reads it otherwise now.
    pub fn reread(&mut self) {
        self.folds.retain(|fold| !matches!(fold, Fold::Step(_) | Fold::Diff(_)));
        self.laid.values_mut().for_each(|laid| {
            laid.known = Known::default();
            laid.parts.forget();
        });
    }

    /// Asks for what the turns in view changed, which is open: a page may only have light copies of it.
    fn unfolded(&mut self, open: &Conversation, seen: &[(usize, f32)], orders: &mut Vec<Order>) {
        for message in seen.iter().filter_map(|(item, _)| open.messages.get(*item)) {
            if self.whole.insert(message.head.id, message.done) != Some(message.done) {
                let steps = edits::changers(open, Fold::Diff(message.head.turn_id)).into_iter();
                orders.extend(
                    steps.filter(|step| open.part(step.0, step.1).is_some_and(tool::is_light)).map(Order::Whole),
                );
            }
        }
    }

    /// Shows a turn as its wave, and a team as its score, or no longer does.
    pub fn try_out(&mut self, wave: bool, score: bool) {
        self.wave = wave;
        self.score = score.then(Score::default);
        self.strips.clear();
        self.renew();
    }

    /// What is in view keeps its place while something under it opens.
    fn stay(&mut self) {
        self.place = Place::At(self.first.0, self.first.1);
    }

    /// Also in a conversation that did not come yet: it opens there then, not at what nobody read.
    pub fn go_to_end(&mut self) {
        (self.place, self.unread.first, self.goal) = (Place::End, None, None);
    }

    /// The same for a person who asks for it, also where a prompt had the page to itself.
    pub fn leaves_for_end(&mut self) {
        self.room.ends();
        self.go_to_end();
    }

    /// The person sent a prompt, which begins a turn after all that this conversation has.
    pub fn sends(&mut self, open: Option<&Conversation>) {
        self.go_to_end();
        self.room.sends(open);
    }

    /// It is back in the box.
    pub fn returns(&mut self) {
        self.room.returns();
    }

    /// It is over the box.
    pub fn waits(&mut self) {
        self.room.waits();
    }

    /// Older messages came before the known ones: the person stays where they are.
    pub fn shifted(&mut self, by: usize) {
        if let Place::At(item, _) = &mut self.place {
            *item += by;
        }
        self.older += by;
        // What was the first message no longer is, and is laid out for it.
        self.laid.values_mut().for_each(|laid| laid.known = Known::default());
    }

    pub fn show(&mut self, ui: &mut Ui, set: &Setter, store: &Store, orders: &mut Vec<Order>) {
        let Some(open) = &store.open else { return };
        self.waits = None;
        let view = ui.max_rect();
        let width = wide(ui, view);
        if self.thread != Some(open.thread) {
            let score = self.score.as_ref().map(|_| Score::default());
            let (atlas, wave, goal) = (self.atlas, self.wave, self.goal);
            let unread = std::mem::take(&mut self.unread);
            // What a person opened of a turn is open when they come back.
            let folds = std::mem::take(&mut self.folds).into_iter();
            let folds =
                folds.filter(|fold| matches!(fold, Fold::Steps(_) | Fold::Quiet(_) | Fold::Series(_))).collect();
            *self = Self { thread: Some(open.thread), atlas, wave, score, goal, unread, folds, ..Self::default() };
        }
        let ground = (width.to_bits(), ui.pixels_per_point().to_bits(), set.number(), self.atlas);
        if self.ground != ground {
            self.ground = ground;
            self.folded += 1;
            self.laid.values_mut().for_each(|laid| {
                laid.known = Known::default();
                laid.parts.forget();
            });
            self.strips.values_mut().for_each(Strip::forget);
        }

        self.shape(store, open);
        self.reach(store, open, orders);
        if self.uncover(open) {
            self.shape(store, open);
        }
        self.count(store, open);

        let phase = store.thread(open.thread).and_then(|thread| thread.progress.as_ref());
        let phase = phase.and_then(|progress| match progress.phase {
            Phase::Starting | Phase::Compacting | Phase::Retrying => set.words.phase(progress.phase),
            Phase::Thinking | Phase::Tool | Phase::Waiting | Phase::Working => None,
        });
        let parent = store.thread(open.thread).filter(|_| self.score.is_some());
        let parent = parent.and_then(|thread| store.thread(thread.parent_thread_id?));
        // They are lent for as long as it takes to draw.
        let (folds, shapes) = (std::mem::take(&mut self.folds), std::mem::take(&mut self.shapes.1));
        let team = open.team.as_ref().filter(|team| !team.members.is_empty());
        let score = team.filter(|team| self.score.is_some() && scored(open, team));
        let cards = agents::cards(open, team.filter(|_| score.is_none()));
        let unread = self.unread.first.and_then(|first| shapes.first(open, first));
        let (wave, failed) = (self.wave, None);
        let scene = Scene {
            set,
            store,
            open,
            width,
            parent,
            folds: &folds,
            shapes: &shapes,
            wave,
            cards: &cards,
            failed,
            unread,
        };
        let (tail, over) = said::tail(&scene, phase);
        let shown = Shown { scene, score, phase, tail, over };
        let count = open.messages.len() + 1;
        lit::shifted(ui.ctx(), own(open.thread), std::mem::take(&mut self.older));
        let moved = self.moved(ui, view);
        self.reserve(store, open);
        self.make_room(&shown, view.height());
        self.turn_to(&shown, view.height());
        let was = self.place;
        self.meet(ui, open);
        self.goes = goes(ui.ctx(), store);
        let mut place = was;
        let seen = arrange(&mut place, moved, count, view.height(), |item| self.height(&shown, item));
        self.place = place;
        // At either end it goes nowhere.
        #[cfg(any(test, target_os = "android"))]
        crate::heard::went(ui, if place == was { 0.0 } else { moved });
        self.saw(&seen);
        if store.reading.diffs && !self.wave {
            self.unfolded(open, &seen, orders);
        }
        if self.read(open, &seen, moved, was) {
            ui.ctx().request_repaint();
        }
        self.first = seen.first().copied().unwrap_or_default();
        // It is under the last message.
        self.away = seen.last().is_none_or(|(item, top)| item + 1 < count || top + 40.0 > view.height());
        #[cfg(any(test, target_os = "android"))]
        crate::heard::pages(ui, view, open.before.is_some() || self.first.0 > 0 || self.first.1 < 0.0, self.away);

        self.crew = self.sees(&shown, &seen, view.height());
        let left = view.center().x - width / 2.0;
        let page = |item, from| lit::Page { id: own(open.thread), shown: view, item: Some((item, from)) };
        for (item, top) in &seen {
            let from = pos2(left, view.top() + top);
            lit::page(ui.ctx(), page(*item, from), || self.draw(ui, &shown, *item, from, orders));
        }
        if let Some((first, last)) = lit::gathered(ui, own(open.thread)) {
            let hidden = |item: &usize| !seen.iter().any(|(other, _)| other == item);
            for item in (first..=last.min(count - 1)).filter(hidden) {
                self.height(&shown, item);
                lit::page(ui.ctx(), page(item, Pos2::ZERO), || self.tell(ui, open, item));
            }
        }
        (self.folds, self.shapes.1) = (folds, shapes);
        self.held(ui, set, open, &seen, Rect::from_x_y_ranges(left..=left + width, view.y_range()));
        self.forget(open, &seen);
        self.bar(ui, view, open, &seen);
        self.jump(ui, set, view, open);
        if moved != 0.0 {
            self.retry();
            // Whoever goes elsewhere meanwhile is not taken there. The end of an earlier turn of the wheel is no such move.
            let is_hand =
                |event: &Event| matches!(event, Event::MouseWheel { .. } | Event::Key { .. } | Event::Touch { .. });
            if ui.input(|input| input.events.iter().any(is_hand)) {
                self.goal = None;
            }
        }
        let given = store.thread(open.thread).is_some_and(|thread| thread.parent_thread_id.is_some());
        // A finger pulls that edge of a phone to go back.
        if left - view.left() > WIDE
            && !phone::is_on(ui.ctx())
            && let Some(prompt) = self.rail.show(ui, set, view, open, (self.reads(open, &seen), self.goal, given))
        {
            self.goal = Some(prompt);
            ui.ctx().request_repaint();
        }
        if seen.first().is_some_and(|(first, _)| self.shapes.1.is_near(*first, NEAR)) || self.lacks(open) {
            self.further(open, orders);
        }
        // What is laid out points into the atlas of glyphs, which egui empties at the next frame once it is this full.
        if ui.fonts(|fonts| fonts.font_atlas_fill_ratio()) > 0.8 {
            self.atlas += 1;
        }
    }

    /// The last message, with a ring, while it has the keyboard.
    fn held(&self, ui: &Ui, set: &Setter, open: &Conversation, seen: &[(usize, f32)], view: Rect) {
        let id = landing();
        if !ui.memory(|memory| memory.has_focus(id)) {
            return;
        }
        // Its steps may be what a turn ends on: they are out of sight.
        let last = (0..open.messages.len()).rfind(|item| self.shapes.1.shows(*item)).unwrap_or_default();
        let top = seen.iter().find(|(item, _)| *item == last).map(|(_, top)| view.top() + top);
        let tall =
            open.messages.get(last).and_then(|last| self.laid.get(&last.head.id)).map_or(0.0, |laid| laid.height);
        // It keeps the keyboard when it is out of sight.
        let place = view.with_min_y(top.unwrap_or(view.bottom())).with_max_y(top.unwrap_or(view.bottom()) + tall);
        let held = ui.interact(place, id, Sense::focusable_noninteractive());
        held.widget_info(|| WidgetInfo::labeled(Label, true, set.words.say(LAST)));
        let vertical_arrows = true;
        ui.memory_mut(|memory| memory.set_focus_lock_filter(id, EventFilter { vertical_arrows, ..<_>::default() }));
        if top.is_some() {
            ring(ui, place.expand2(vec2(8.0, 4.0)), set.theme);
        }
    }

    /// Whether an answer names something that stands before all that was read of its turn.
    fn lacks(&self, open: &Conversation) -> bool {
        let first = open.messages.first().filter(|_| open.before.is_some());
        first.is_some_and(|first| self.shapes.1.placing(open, first.head.turn_id).lacks())
    }

    /// Reads how the messages show, when more was said than words.
    fn shape(&mut self, store: &Store, open: &Conversation) {
        let mochi = store.thread(open.thread).is_some_and(|thread| thread.agent_session_id.is_some());
        let reads = Reads { mochi, grouped: store.reading.grouped };
        let pass = Here::of(store, open.thread).and_then(|here| here.status?.memory.as_ref());
        let ends = [open.messages.first(), open.messages.last()].map(|message| message.map(|message| message.head.id));
        let made = open.messages.iter().map(|message| message.made).max();
        // How long each worked, and how long the next goes on with, is known once it began and once it ended.
        let turns = open.turns.iter().fold((0, 0), |(began, ended), turn| {
            (began + usize::from(turn.started_at.is_some()), ended + usize::from(turn.finished_at.is_some()))
        });
        let mut known = DefaultHasher::new();
        (self.wave, self.folded, reads, open.messages.len(), ends, made, open.turns.len(), turns).hash(&mut known);
        pass.map(|pass| (pass.at.0, std::mem::discriminant(&pass.status))).hash(&mut known);
        let known = known.finish();
        if self.shapes.0 != known {
            let how = How { reads, folds: &self.folds, pass, wave: self.wave };
            let was = std::mem::take(&mut self.shapes.1);
            self.shapes = (known, Shapes::of(open, &how, was));
        }
    }

    /// Goes to the message that is looked for, through the older ones when it is among them.
    fn reach(&mut self, store: &Store, open: &Conversation, orders: &mut Vec<Order>) {
        let Some(goal) = self.goal else { return };
        if let Some(item) = open.item(goal) {
            (self.goal, self.place) = (None, Place::At(item, FRAME_GAP));
            // Who opens a conversation at what nobody read did not ask for more than what shows.
            let folds = self.shapes.1.over(open, item, None);
            if self.unread.first != Some(goal) && !folds.is_empty() {
                self.folds.extend(folds);
                self.renew();
                self.shape(store, open);
            }
        } else if open.before.is_some() {
            self.retry();
            self.further(open, orders);
        } else if !open.messages.is_empty() {
            self.goal = None;
        }
    }

    fn draw(&mut self, ui: &Ui, shown: &Shown, item: usize, mut at: Pos2, orders: &mut Vec<Order>) {
        let Shown { scene: Scene { set, open, width, .. }, tail, .. } = shown;
        let laid = open.messages.get(item).and_then(|message| Some((message, self.laid.get(&message.head.id)?)));
        if let Some((message, laid)) = laid {
            laid.lead.draw(ui, Id::unique(message.head.id).with("lead"), at, orders);
            at.y += laid.lead.size.y;
            let over = shown.turn(item).and_then(|turn| self.strips.get(&turn.id));
            at.y += over.map_or(0.0, |strip| strip.tall);
            if let Some(sheet) = &laid.sheet {
                let id = message.head.id;
                let mut draw = || {
                    sheet.draw(ui, Id::unique(id), at, orders);
                    self.mark(ui, set.theme, id, (sheet, &laid.spots), at);
                };
                // What stands over it may have been there before it came: that stays.
                match self.came.iter().find(|(came, _)| *came == id) {
                    Some((_, since)) => arrive((ui.ctx(), ui.layer_id()), Arrival::SAID, *since, draw),
                    None => draw(),
                }
            }
            at.y -= over.map_or(0.0, |strip| strip.tall);
        }
        if let Some(turn) = shown.turn(item) {
            let strip = self.strips.entry(turn.id).or_default();
            let stage = Stage { ui, set, turn: &turn, at, width: *width };
            match self.score.as_mut().zip(turn.team).filter(|_| strip.open == Open::Folded) {
                Some((score, team)) => score.fold(&stage, &strip.work.steps, team, orders),
                None => strip.show(&stage, orders),
            }
            at.y += strip.tall;
        }
        if laid.is_none() {
            let mut draw = || tail.draw(ui, ui.scope_id().with("tail"), at, orders);
            match self.goes {
                Some(since) => arrive((ui.ctx(), ui.layer_id()), Arrival::SAID, since, draw),
                None => draw(),
            }
        }
    }

    /// Hands over what a message that is out of sight says, for a copy that goes over it.
    fn tell(&self, ui: &Ui, open: &Conversation, item: usize) {
        let laid =
            open.messages.get(item).and_then(|message| Some((message.head.id, self.laid.get(&message.head.id)?)));
        let Some((id, laid)) = laid else { return };
        laid.lead.read(ui, Id::unique(id).with("lead"), Pos2::ZERO);
        let under = pos2(0.0, laid.lead.size.y);
        laid.sheet.iter().for_each(|sheet| sheet.read(ui, Id::unique(id), under));
    }

    /// What was said since the last frame rises, for a person who is at the end to see it come. What a page of history
    /// brings, or a scroll, was there.
    fn meet(&mut self, ui: &Ui, open: &Conversation) {
        let last = open.messages.last().map(|last| last.head.id);
        if self.last == last {
            return;
        }
        let now = ui.input(|input| input.time);
        let known = self.last.and_then(|known| open.messages.iter().rposition(|one| one.head.id == known));
        self.last = last;
        self.came.retain(|(_, since)| now - since < 1.0);
        if let Some(known) = known.filter(|_| self.place == Place::End) {
            // What the person said rose as it left the box, and does not a second time.
            let now = self.goes.unwrap_or(now);
            self.came.extend(open.messages[known + 1..].iter().map(|one| (one.head.id, now)));
        }
    }

    /// The item a person reads: the one at the top, or the last one at the end.
    fn reads(&self, open: &Conversation, seen: &[(usize, f32)]) -> usize {
        if self.place == Place::End { open.messages.len() } else { place::top(seen) }
    }

    /// Whether the head of each card of those at work is in view: what is over the box does not say it again.
    fn sees(&self, shown: &Shown, seen: &[(usize, f32)], tall: f32) -> bool {
        let open = shown.scene.open;
        let mut cards = shown.scene.cards.iter().filter(|card| card.goes_on()).peekable();
        cards.peek().is_some()
            && cards.all(|card| {
                let top = seen.iter().find(|(item, _)| *item == card.item).map(|(_, top)| *top);
                let lead = open.messages.get(card.item).and_then(|message| self.laid.get(&message.head.id));
                // Over a message, the card ends what stands over it. After the last one, it begins it.
                let place = lead.map_or(0.0, |laid| (laid.lead.size.y - agents::HEAD).max(0.0));
                top.is_some_and(|top| top + place > 0.0 && top + place + agents::HEAD < tall)
            })
    }

    /// How far a person scrolled since the last frame.
    fn moved(&mut self, ui: &Ui, view: Rect) -> f32 {
        let pulled = self.thread.map_or(0.0, |thread| lit::pulls(ui, own(thread)));
        let (page, pushed) = (view.height() - 60.0, std::mem::take(&mut self.pushed) + pulled);
        let held = if ui.memory(|memory| memory.has_focus(landing())) { STEP } else { 0.0 };
        if held > 0.0 && ui.input(|input| input.key_pressed(Key::Home)) {
            (self.place, self.goal) = (Place::At(0, 0.0), None);
        }
        if held > 0.0 && ui.input(|input| input.key_pressed(Key::End)) {
            self.leaves_for_end();
        }
        let taken = self.thread.map_or(0.0, |thread| self.finger.takes(ui, view, own(thread)));
        let pushed = pushed + taken;
        #[cfg(any(test, target_os = "android"))]
        let pushed = {
            let up = crate::heard::moves(ui, view.height());
            self.goal.take_if(|_| up != 0.0);
            pushed + up
        };
        let keyed = crate::wheel::keyed(ui.ctx());
        let mut goes = taken != 0.0;
        let moved = ui.input(|input| {
            let keys = input.num_presses(Key::PageUp) as f32 - input.num_presses(Key::PageDown) as f32;
            let lines = input.num_presses(Key::ArrowUp) as f32 - input.num_presses(Key::ArrowDown) as f32;
            let (over, by) = (input.pointer.hover_pos().filter(|at| view.contains(*at)), input.smooth_scroll_delta.y);
            let taken = over.is_some_and(|at| self.strips.values_mut().any(|strip| strip.scroll(at, by)));
            // The wheel took them where the pointer is over a page.
            let own = if over.is_some() && keyed { 0.0 } else { keys * page + lines * held };
            goes |= over.is_some() && !taken && by != 0.0;
            pushed + own + if over.is_some() && !taken { by } else { 0.0 }
        });
        if goes {
            crate::pan::moved(ui);
        }
        moved
    }

    fn height(&mut self, shown: &Shown, item: usize) -> f32 {
        let scene = &shown.scene;
        let mut height = 0.0;
        if let Some(turn) = shown.turn(item) {
            let strip = self.strips.entry(turn.id).or_default();
            strip.read(scene.set, &turn);
            height += match self.score.as_mut().zip(turn.team).filter(|_| strip.open == Open::Folded) {
                Some((score, team)) => {
                    strip.tall = score.height(team);
                    strip.tall
                }
                None => strip.height(scene.set, &turn, scene.width),
            };
        }
        let Some(message) = scene.open.messages.get(item) else {
            return height + shown.tail.size.y + BOTTOM + self.room.tall;
        };
        let id = message.head.id;
        let laid = self.laid.entry(id).or_default();
        let of_turn = scene.open.messages.iter().filter(|other| other.head.turn_id == message.head.turn_id);
        let done = of_turn.map(|message| message.done).max().unwrap_or_default();
        // Both are numbers of one series that only goes up: the higher one is another at each change of either.
        let looks = || scene.open.team.as_ref().map_or(0, |team| team.looks).max(scene.open.flows);
        let known = || looks() * 2 + u64::from(scene.store.connected);
        let team = if scene.cards.iter().any(|card| card.item == item) { known() } else { 0 };
        let last = item + 1 == scene.open.messages.len();
        let shows = scene.shapes.key(scene.open, item);
        let known = (message.revision, done, team, last, scene.parent.is_some(), shows, scene.unread == Some(id));
        if laid.known != known || laid.sheet.is_none() {
            laid.lead = said::lead(scene, item);
            laid.sheet = Some(said::lay(scene, item, scene.shapes.shape(item), &mut laid.parts));
            laid.known = known;
            laid.spots = <_>::default();
        }
        laid.height = height + laid.lead.size.y + laid.sheet.as_ref().map_or(0.0, |sheet| sheet.size.y);
        laid.height
    }

    /// Keeps the sheets around the screen, for a small move to cost nothing.
    fn forget(&mut self, open: &Conversation, seen: &[(usize, f32)]) {
        if self.laid.values().filter(|laid| laid.sheet.is_some()).count() < seen.len() + 24 {
            return;
        }
        let near: HashSet<MessageId> =
            seen.iter().filter_map(|(item, _)| Some(open.messages.get(*item)?.head.id)).collect();
        for (_, laid) in self.laid.iter_mut().filter(|(id, _)| !near.contains(id)) {
            (laid.sheet, laid.spots) = <_>::default();
            laid.parts.forget();
        }
        let turns: HashSet<_> =
            seen.iter().filter_map(|(item, _)| Some(open.messages.get(*item)?.head.turn_id)).collect();
        self.strips.iter_mut().filter(|(id, _)| !turns.contains(id)).for_each(|(_, strip)| strip.forget());
    }
}
