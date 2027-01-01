//! What is said in a conversation, laid out: a prompt in its bubble, an answer in its own, and between them what the
//! agent did, on the lines of its runs. With [`Experiment::Wave`](crate::experiments::Experiment::Wave) the wave under
//! the answer takes their place.

mod apart;
pub mod asked;
mod checked;
pub mod choices;
pub mod compacts;
mod folded;
mod foot;
mod going;
mod hidden;
mod line;
mod marker;
mod opener;
mod pinned;
mod placed;
mod sent;
mod spent;
mod stack;
mod tail;
#[cfg(test)]
pub mod talk;
mod went;
mod woken;
mod words;
mod work;

use crate::{
    agents,
    app::Order,
    asks, captured, mail, markdown, phone, plan,
    runs::{self, Fold, Piece},
    secret,
    sheet::{Act, Setter, Sheet, extent, meta},
    store::{Conversation, Message, Store},
    texts::{COPY, Text},
    theme::{COLUMN, Face, LEADING_READING, RADIUS_BUBBLE, TEXT_META, TEXT_READING, Theme, icon},
    times::local,
    web::points::{self, Points},
};
use apart::{event, unread, wrong};
use api::{
    MessageId, Time,
    hooks::Outcome,
    messages::{Part, Role},
};
use egui::{Align2, Color32, CornerRadius, Galley, Pos2, Rect, Vec2, pos2, vec2};
pub use folded::{How, Shape, Shapes};
pub use foot::{DOT, tools};
use foot::{end, name};
pub use going::going;
pub use hidden::Reads;
pub use stack::{Column, Kind, Stack};
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::Arc,
};
pub use tail::tail;
use work::Work;

const EDIT: Text = Text("Edit and send again from here", "Modifier et renvoyer depuis ici");
/// Over the first message.
pub const TOP: f32 = 24.0;
/// How far under a bubble, or over it, the middle of the line is that shows under the pointer, and how high a line is that
/// a finger reaches for.
const NEAR: f32 = 14.0;
const FINGER: f32 = 44.0;
/// How high the line is that says who speaks, with what is under it.
const NAME: f32 = 28.0;
/// Around the words of a bubble.
const PAD: Vec2 = vec2(18.0, 14.0);

/// What a message is laid out from, besides itself.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub set: &'a Setter<'a>,
    pub store: &'a Store,
    pub open: &'a Conversation,
    pub width: f32,
    pub folds: &'a HashSet<Fold>,
    /// What of it shows, and what a line stands for.
    pub shapes: &'a Shapes,
    /// What each turn did stands under its answer, and not in it.
    pub wave: bool,
    /// The cards of those it gave work to.
    pub cards: &'a [agents::Stands<'a>],
    /// The first item of the attempts that failed up to the message laid out.
    pub failed: Option<usize>,
    /// The first message that nobody read.
    pub unread: Option<MessageId>,
}

/// What was laid out of a message and serves again while more words come.
#[derive(Default)]
pub struct Laid {
    prose: HashMap<usize, Vec<markdown::Block>>,
    /// What no word more changes, by its first part, with what it was laid out from.
    kept: HashMap<usize, (u64, Rc<Sheet>)>,
    /// How far down its sheet the message itself begins, under what its turn runs on since.
    pub over: f32,
}

impl Laid {
    /// What was laid out from the same, or that again.
    fn keep(&mut self, first: usize, from: u64, lay: impl FnOnce(&mut Self) -> Sheet) -> Rc<Sheet> {
        if let Some((_, known)) = self.kept.get(&first).filter(|(of, _)| *of == from) {
            return known.clone();
        }
        let sheet = Rc::new(lay(self));
        self.kept.insert(first, (from, sheet.clone()));
        sheet
    }

    /// Something was opened, or closed.
    pub fn refold(&mut self) {
        self.kept.clear();
    }

    /// Everything is laid out again. Which words were there stays known: they do not come a second time.
    pub fn forget(&mut self) {
        self.kept.clear();
        self.prose.values_mut().for_each(|blocks| *blocks = Vec::new());
    }
}

/// What stands over a message: a new day, and the team its agent put to work.
pub fn lead(scene: &Scene, item: usize) -> Stack {
    let Scene { set, open, shapes, width, .. } = *scene;
    let mut stack = Stack::default();
    let day = |at: Time| local(at).date_naive();
    let at = shapes.time(open, item);
    let begins = match shapes.before(item) {
        Some(before) => day(before) < day(at),
        None => day(Time::now()) != day(at),
    };
    if begins && shapes.shows(item) {
        let name = Theme::text(Face::Title, TEXT_META, set.theme.foreground);
        let name = set.line(set.words.day(at), name, f32::INFINITY);
        let chip = Rect::from_center_size(pos2(width / 2.0, 11.0), vec2(name.size().x + 28.0, 22.0));
        let mut sheet = Sheet::default();
        for (left, right) in [(0.0, chip.left() - 14.0), (chip.right() + 14.0, width)] {
            let rule = Rect::from_min_max(pos2(left, chip.center().y), pos2(right, chip.center().y + 1.0));
            sheet.fill(rule, 0, set.theme.border, Color32::TRANSPARENT);
        }
        sheet.fill(chip, 11, set.theme.surface_2, set.theme.border);
        sheet.mark(Align2::CENTER_CENTER, chip.center(), name);
        stack.put(Kind::Event, &sheet);
    }
    if scene.unread == Some(open.messages[item].head.id) {
        stack.put(Kind::Event, &unread(set, width));
    }
    agents::put(scene, item, &mut stack);
    stack
}

/// A message, under its lead: what stands over it, then itself unless a line stands for it.
pub fn lay(scene: &Scene, item: usize, shape: Shape, laid: &mut Laid) -> Stack {
    let message = &scene.open.messages[item];
    let mut stack = Stack::default();
    laid.over = 0.0;
    match shape {
        Shape::Gone => return stack,
        Shape::Warm(times) => return Stack::of(Kind::Event, went::warm(scene, message, times)),
        Shape::Summed => return compacts::ended(scene, message),
        Shape::Whole | Shape::Failed(_) | Shape::Quiet { .. } => {}
    }
    stack.under(&marker::switched(scene, message).map(|change| Stack::of(Kind::Event, change)).unwrap_or_default());
    if let Shape::Quiet { open } = shape {
        checked::lines(scene, scene.shapes.rows(item), &mut stack);
        if !open {
            return stack;
        }
    }
    let failed = if let Shape::Failed(first) = shape { Some(first) } else { None };
    let whole = whole(&Scene { failed, ..*scene }, message, laid);
    laid.over = stack.under(&whole);
    stack
}

fn whole(scene: &Scene, message: &Message, laid: &mut Laid) -> Stack {
    let given = went::given(scene, message);
    let line = given.or_else(|| went::line(scene, message)).or_else(|| marker::wake(scene, message));
    let mut stack = match (line, message.head.role) {
        (Some(line), _) => line,
        (None, Role::User) => {
            let mut stack = went::told(scene, message);
            stack.put(Kind::Prompt, &asked(scene, message));
            stack
        }
        (None, Role::Assistant | Role::System) => return answered(scene, message, laid),
    };
    // A turn that did something and said nothing has its line there.
    if let Some(foot) = foot::under(scene, message).filter(foot::Foot::opens) {
        foot.put(&mut stack);
    }
    stack
}

/// How wide the words of a prompt are at most.
fn room(set: &Setter, width: f32) -> f32 {
    (width * 0.85).min(prose(Theme::column(set.ctx))) - PAD.x * 2.0
}

/// The words of a prompt, with what they name.
fn reads(set: &Setter, words: &str, named: &Points, room: f32) -> Arc<Galley> {
    let mut format = Theme::text(Face::Text, TEXT_READING, set.theme.foreground);
    format.line_height = Some(LEADING_READING);
    let mut job = points::paint(words, named, &format, set.theme.accent_text, room);
    if points::command(words).is_some() {
        job.sections[0].format.font_id.family = Face::Title.into();
    }
    set.job(job)
}

/// The bubble of the person around this, and where it is.
fn bubble(theme: &Theme, within: &Sheet, width: f32) -> (Sheet, Rect) {
    let size = within.size + PAD * 2.0;
    let place = Rect::from_min_size(pos2(width - size.x, 0.0), size);
    let corners = CornerRadius { se: 6, ..CornerRadius::same(RADIUS_BUBBLE) };
    let mut sheet = Sheet::default();
    sheet.shape(theme.rest(place, corners));
    sheet.fill(place, corners, theme.said, theme.accent_edge);
    sheet.place(within, place.min.to_vec2() + PAD);
    (sheet, place)
}

/// Whether the command sent a prompt with nobody at a terminal.
pub fn is_by_script(message: &Message) -> bool {
    let is_it = |part: &Part| matches!(part, Part::Text(text) if text.sent_from.as_ref().is_some_and(|from| from.client == "script"));
    message.parts.iter().any(is_it)
}

/// A small line, which says the whole of it where it is cut.
fn line(set: &Setter, said: &str, room: f32) -> Sheet {
    let line = set.line(said, Theme::text(Face::Text, TEXT_META, set.theme.muted), room);
    let mut sheet = Sheet::default();
    sheet.size = line.size();
    sheet.text(Pos2::ZERO, line.clone());
    if line.elided {
        sheet.told(Rect::from_min_size(Pos2::ZERO, sheet.size), said, true);
    }
    sheet
}

/// The words of a bubble, under such a line.
fn under(mut line: Sheet, within: &Sheet) -> Sheet {
    let size = line.size;
    line.place(within, vec2(0.0, size.y + 6.0));
    line.size = vec2(size.x.max(within.size.x), size.y + 6.0 + within.size.y);
    line
}

/// What the person said, in a bubble on their side, with what they sent under their words.
fn asked(scene: &Scene, message: &Message) -> Sheet {
    let Scene { set, open, width, .. } = *scene;
    let theme = set.theme;
    let texts: Vec<_> =
        message.parts.iter().filter_map(|part| if let Part::Text(text) = part { Some(text) } else { None }).collect();
    let words = texts.iter().map(|text| points::shown(text)).collect::<Vec<_>>().join("\n");
    let room = room(set, width);
    let named = texts.first().map(|text| points::read(&text.more)).unwrap_or_default();
    let named = pinned::read(scene, message, named).with(sent::pictures(message).count());
    let (question, said) = asked::answers(open, &words).map_or((None, &*words), |(asked, said)| (Some(asked), said));
    let galley = reads(set, said, &named, room);
    let pins: Vec<_> = named.pins().collect();
    let mut within = Sheet::default();
    if !said.is_empty() {
        within.size = extent(&galley, room);
        within.text(Pos2::ZERO, galley.clone());
        sent::links(scene, message, &galley, &mut within);
    }
    if let Some(question) = question {
        // It was asked further up: one line of it says which one this answers.
        within = under(line(set, question, room), &within);
    }
    if is_by_script(message) {
        within = under(line(set, set.words.say(BY_SCRIPT), room), &within);
    }
    let below = [sent::files(scene, message, room), pinned::chips(scene, &pins, room), sent::row(scene, message, room)];
    for part in below.iter().filter(|part| part.size.y > 0.0) {
        let top = within.size.y + if within.size.y > 0.0 { 8.0 } else { 0.0 };
        let wide = within.size.x.max(part.size.x);
        within.place(part, vec2(0.0, top));
        within.size = vec2(wide, top + part.size.y);
    }
    let (mut sheet, bubble) = bubble(theme, &within, width);

    let mut tools = Sheet::default();
    let finger = phone::is_on(set.ctx);
    let middle = bubble.bottom() + if finger { FINGER / 2.0 } else { NEAR };
    let time = meta(set, set.words.moment(message.head.created_at), theme.muted);
    let left = width - time.size().x - 6.0;
    tools.mark(Align2::LEFT_CENTER, pos2(left, middle), time);
    let edit = (icon::PENCIL, set.words.say(EDIT), Order::Edit(message.head.id));
    let copy = (icon::COPY, set.words.say(COPY), Order::Copy(pinned::copied(&words, &pins)));
    // What a turn at work was asked cannot be taken back.
    let running = open.running().is_some_and(|turn| turn.id == message.head.turn_id);
    for (nth, (mark, name, order)) in [edit, copy].into_iter().skip(usize::from(running)).enumerate() {
        tools.tool(set, pos2(left - 21.0 - nth as f32 * step(set), middle), mark, name, Act::Does(order));
    }
    beside(set, &mut sheet, vec2(width, middle + NEAR), tools);
    // They have the room under the bubble. A finger points at nothing: they always show there, and need more of it.
    sheet.size = vec2(width, bubble.bottom() + if finger { 16.0 } else { 0.0 });
    sheet
}

/// Puts beside what is this large what a pointer over it shows.
fn beside(set: &Setter, sheet: &mut Sheet, size: Vec2, tools: Sheet) {
    sheet.tools(set, Rect::from_min_size(Pos2::ZERO, size), tools);
}

/// From one tool of a message to the next.
pub fn step(set: &Setter) -> f32 {
    if phone::is_on(set.ctx) { 44.0 } else { 32.0 }
}

/// How wide a prompt is at most, in a conversation this wide: words are read in shorter lines than the rest.
fn prose(column: f32) -> f32 {
    match column {
        column if column.is_infinite() => column,
        column if column > COLUMN => 1040.0,
        _ => 720.0,
    }
}

/// What the agent said, and what it did in between.
fn answered(scene: &Scene, message: &Message, laid: &mut Laid) -> Stack {
    let Scene { wave, shapes, .. } = *scene;
    let pieces = runs::pieces(&message.parts, shapes.left(message.head.id), scene.store.reading.grouped);
    let said = spoken(scene, message, &pieces, laid);
    let after = said.iter().rposition(Option::is_some).map_or(0, |last| last + 1);
    let work = Work::of(scene, message, &pieces[after..]);
    let mut stack = Stack::default();
    let did = |stack: &mut Stack, step: Rc<Sheet>| {
        stack.add(Kind::Step, step.size.y, |all, top| all.beside(step, vec2(0.0, top)));
    };
    for (piece, said) in pieces.iter().zip(said) {
        match (piece, said) {
            (_, Some(said)) => stack.add(kind(message, piece), said.size.y, |all, top| all.part(said, vec2(0.0, top))),
            (Piece::Run(run), None) if !wave => did(&mut stack, work.run(scene, message, run, laid)),
            _ => {}
        }
    }
    if let Some(now) = work.now(scene, message, scene.width).filter(|_| !wave) {
        did(&mut stack, Rc::new(now));
    }
    for under in placed::others(scene, message).into_iter().chain(choices::note(scene, message)) {
        stack.put(Kind::Answer, &under);
    }
    end(scene, message, &mut stack);
    signed(scene, message, stack)
}

/// What a part of an answer is, for the room around it.
fn kind(message: &Message, piece: &Piece) -> Kind {
    let Piece::Part(index) = *piece else { return Kind::Step };
    match &message.parts[index] {
        Part::Text(text) if message.head.role == Role::System && mail::is(&text.text) => Kind::Prompt,
        Part::Compaction { .. } => Kind::Event,
        Part::Error { .. } => Kind::Card,
        Part::Notice { .. }
        | Part::Hook { .. }
        | Part::WindowConsent(_)
        | Part::Council { .. }
        | Part::Question { .. }
        | Part::SecretRequest { .. } => Kind::Step,
        _ => Kind::Answer,
    }
}

/// What a message says, by the place of each among its pieces.
fn spoken(scene: &Scene, message: &Message, pieces: &[Piece], laid: &mut Laid) -> Vec<Option<Rc<Sheet>>> {
    // A page stands elsewhere than its message does, and so does a file that the answer names.
    if placed::is_elsewhere(scene, message) {
        return pieces.iter().map(|_| None).collect();
    }
    // Its last words are the answer. Those before a step, and those that still come, only accompany the work.
    let worked = pieces.iter().rposition(|piece| matches!(piece, Piece::Run(_)));
    let on = message.streams() || goes_on(scene, message);
    let late = hidden::late(scene.open, message);
    let say = |(nth, piece): (usize, &Piece)| {
        let Piece::Part(index) = *piece else { return None };
        let comes = message.streams() && index + 1 == message.parts.len();
        let accompanies = on || worked.is_some_and(|worked| nth < worked);
        let bare = if late == Some(index) { comes } else { accompanies };
        let said = match &message.parts[index] {
            // All that was said before the words that come: there may be much of it.
            Part::Text(text) if message.streams() && !comes && !placed::is_within(scene, message, index) => {
                let mut from = DefaultHasher::new();
                (&text.text, bare).hash(&mut from);
                let lay = |laid: &mut Laid| words::words(scene, message, index, &text.text, bare, laid);
                laid.keep(index, from.finish(), lay)
            }
            _ => Rc::new(said(scene, message, index, bare, laid)?),
        };
        Some(said).filter(|said| said.size.y > 0.0)
    };
    pieces.iter().enumerate().map(say).collect()
}

/// Puts who speaks over a message, when that is told there.
fn signed(scene: &Scene, message: &Message, mut stack: Stack) -> Stack {
    let under = scene.shapes.under(message.head.turn_id);
    let named = under.is_some_and(|under| under.named == Some(message.head.id));
    if !named || stack.is_empty() {
        return stack;
    }
    let name = name(scene, message);
    // A mochi signs what it says. Which model answers is only of interest to who looks, but a finger points at nothing.
    if phone::is_on(scene.set.ctx) || scene.store.mochis.iter().any(|mochi| mochi.thread == Some(scene.open.thread)) {
        return stack.headed(&name, NAME);
    }
    // In the room over it.
    let place = Rect::from_min_max(pos2(0.0, -NAME), pos2(scene.width, stack.sheet.size.y));
    let mut over = Sheet::default();
    over.place(&name, place.min.to_vec2());
    stack.within(|sheet| sheet.aside(place, over));
    stack.named();
    stack
}

/// Whether the agent did more after a message, as far as it shows. What it did after a person wrote again is for them: the
/// words before that were its answer.
fn goes_on(scene: &Scene, message: &Message) -> bool {
    let Scene { open, shapes, .. } = *scene;
    let after = open.messages.iter().enumerate().skip_while(|(_, other)| other.head.id != message.head.id).skip(1);
    let after = after.take_while(|(_, other)| other.head.role != Role::User);
    after.filter(|(_, other)| other.head.turn_id == message.head.turn_id).any(|(item, other)| {
        let does = |(part, _): (usize, &Part)| shapes.draws(open, item, part);
        other.parts.iter().enumerate().filter(|(_, part)| matches!(part, Part::Tool(_))).any(does)
    })
}

/// One thing that was said. `bare` words have no bubble: they are not the answer.
fn said(scene: &Scene, message: &Message, index: usize, bare: bool, laid: &mut Laid) -> Option<Sheet> {
    let Scene { set, open, .. } = *scene;
    let (from, width) = ((message.head.id, index), scene.width);
    Some(match &message.parts[index] {
        Part::Text(text) if message.head.role == Role::System && mail::is(&text.text) => {
            mail::cards(set, scene.store, open.thread, &text.text, width)
        }
        Part::Text(text) => words::words(scene, message, index, &text.text, bare, laid),
        part @ Part::Tool(_) => words::plan(scene, message, index, plan::of(part)?, laid),
        part @ (Part::Image(_) | Part::File(_) | Part::Artifact(_)) => placed::made(scene, from, part)?,
        Part::Compaction { pre_tokens, post_tokens, .. } => compacts::made(set, [*pre_tokens, *post_tokens], width),
        Part::Notice { detail, .. } => event(set, detail, width),
        Part::Hook { outcome, message: why, .. } => {
            let said = set.words.fill(if *outcome == Outcome::Blocked { BLOCKED } else { STOPPED }, why);
            event(set, said.trim_end_matches([' ', ':']), width)
        }
        Part::Error { message: why } => wrong(scene, message, why),
        Part::WindowConsent(asked) => event(set, &asks::looked(set.words, asked)?, width),
        Part::WindowCapture(taken) => captured::card(set, taken, from, width),
        Part::Council { topic, .. } => event(set, &set.words.fill(COUNCIL, topic), width),
        Part::Question { .. } => asked::question(scene, message, index, width, laid)?,
        part @ Part::SecretRequest { .. } => secret::line(set, scene.store, part, width)?,
        // What waits has its own card.
        _ => return None,
    })
}

/// Above a prompt that the command sent with nobody at a terminal.
pub const BY_SCRIPT: Text = Text("Sent by a script", "Envoyé par un script");
const BLOCKED: Text = Text("A hook blocked this message: {}", "Un hook a bloqué ce message : {}");
const STOPPED: Text = Text("A hook stopped the turn: {}", "Un hook a arrêté le tour : {}");
const COUNCIL: Text = Text("Started a council about {}", "A réuni un conseil sur {}");
