//! What is said in a conversation, laid out: a prompt in its bubble, an answer in its own, and between them what the
//! agent did, on the lines of its runs. With [`Experiment::Wave`](crate::experiments::Experiment::Wave) the wave above
//! the answer takes their place.

mod apart;
pub mod asked;
mod checked;
pub mod choices;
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
    tiles::{self},
    times::local,
    web::points::{self, Points},
};
use apart::{divider, event, unread, wrong};
use api::{
    MessageId, Time,
    hooks::Outcome,
    messages::{Part, Role},
    threads::Thread,
};
use egui::{Align2, Color32, CornerRadius, Galley, Pos2, Rect, Vec2, pos2, vec2};
pub use folded::{How, Shape, Shapes};
use foot::{end, name};
pub use going::going;
pub use hidden::Reads;
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::Arc,
};
pub use tail::tail;
use work::Work;

const EDIT: Text = Text("Edit and send again from here", "Modifier et renvoyer depuis ici");
const COMPACTED: Text =
    Text("Older messages summarized to make room", "Anciens messages résumés pour faire de la place");
/// Over the first message.
pub const TOP: f32 = 20.0;
/// Under a prompt, where its tools are, and under an answer, where its own are: those of the last one end the page.
const AFTER_PROMPT: f32 = 21.0;
/// How much further they go for a finger, each way.
const FINGER: f32 = 12.0;
/// Between two parts of an answer, and around the card of a team.
const GAP: f32 = 12.0;
const APART: f32 = 24.0;
/// What a thing that the agent made keeps free over it and under it, besides.
const AROUND: f32 = 10.0;
/// The line of the model over an answer.
const NAME: f32 = 28.0;
/// How far an answer stands in, and its words in their bubble.
const IN: f32 = 4.0;
const PAD: Vec2 = vec2(17.0, 13.0);

/// What a message is laid out from, besides itself.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub set: &'a Setter<'a>,
    pub store: &'a Store,
    pub open: &'a Conversation,
    pub width: f32,
    /// The conversation that gave this one its work, where that is told.
    pub parent: Option<&'a Thread>,
    pub folds: &'a HashSet<Fold>,
    /// What of it shows, and what a line stands for.
    pub shapes: &'a Shapes,
    /// What each turn did stands over its answer, and not in it.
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

/// What stands over a message: the room at the top of the page, a new day, and the team its agent put to work.
pub fn lead(scene: &Scene, item: usize) -> Sheet {
    let Scene { set, shapes, .. } = *scene;
    let messages = &scene.open.messages;
    let mut sheet = Sheet::default();
    sheet.size.y = if item == 0 { TOP } else { 0.0 };
    let Some(message) = messages.get(item) else {
        return sheet;
    };
    let day = |at: Time| local(at).date_naive();
    let at = shapes.time(scene.open, item);
    let begins = match shapes.before(item) {
        Some(before) => day(before) < day(at),
        None => day(Time::now()) != day(at),
    };
    if begins && shapes.shows(item) {
        let name = Theme::text(Face::Title, TEXT_META, set.theme.foreground);
        let name = set.line(set.words.day(at), name, f32::INFINITY);
        let middle = pos2(scene.width / 2.0, sheet.size.y + 21.0);
        let chip = Rect::from_center_size(middle, vec2(name.size().x + 26.0, 18.0));
        for (left, right) in [(0.0, chip.left() - GAP), (chip.right() + GAP, scene.width)] {
            let rule = Rect::from_min_max(pos2(left, middle.y), pos2(right, middle.y + 1.0));
            sheet.fill(rule, 0, set.theme.border, Color32::TRANSPARENT);
        }
        sheet.fill(chip, 9, set.theme.surface_2, set.theme.border);
        sheet.mark(Align2::CENTER_CENTER, middle, name);
        sheet.size.y = chip.bottom() + APART;
    }
    if scene.unread == Some(message.head.id) {
        sheet.place(&unread(set, scene.width), vec2(0.0, sheet.size.y));
        sheet.size.y += GAP;
    }
    agents::put(scene, item, &mut sheet, (GAP, APART));
    sheet
}

/// A message, under its lead and under the wave of its turn: what stands over it, then itself unless a line stands for it.
pub fn lay(scene: &Scene, item: usize, shape: Shape, laid: &mut Laid) -> Sheet {
    let message = &scene.open.messages[item];
    let mut sheet = Sheet::default();
    laid.over = 0.0;
    if shape == Shape::Gone {
        return sheet;
    }
    if let Shape::Warm(times) = shape {
        return went::warm(scene, message, times);
    }
    if let Some(change) = marker::switched(scene, message) {
        laid.over = change.size.y;
        sheet = change;
    }
    if let Shape::Quiet { open } = shape {
        let top = sheet.size.y;
        sheet.place(&checked::lines(scene, scene.shapes.rows(item)), vec2(0.0, top));
        sheet.size.y += GAP;
        if !open {
            return sheet;
        }
    }
    let failed = if let Shape::Failed(first) = shape { Some(first) } else { None };
    let whole = whole(&Scene { failed, ..*scene }, message, laid);
    if sheet.size.y == 0.0 {
        return whole;
    }
    let top = sheet.size.y;
    sheet.place(&whole, vec2(0.0, top));
    sheet.size.y = top + whole.size.y;
    sheet
}

fn whole(scene: &Scene, message: &Message, laid: &mut Laid) -> Sheet {
    let given = went::given(scene, message, scene.parent.filter(|_| given(scene.open, message)));
    let line = given.or_else(|| went::line(scene, message)).or_else(|| marker::wake(scene, message));
    let mut sheet = match (line, message.head.role) {
        (Some(line), _) => line,
        (None, Role::User) => went::told(scene, message, asked(scene, message)),
        (None, Role::Assistant | Role::System) => return answered(scene, message, laid),
    };
    // A turn that did something and said nothing has its line there.
    if let Some(foot) = foot::under(scene, message).filter(foot::Foot::opens) {
        foot.put(&mut sheet);
    }
    sheet
}

/// Whether a prompt is the work that another conversation gave.
fn given(open: &Conversation, message: &Message) -> bool {
    open.before.is_none() && open.messages.first().is_some_and(|first| first.head.id == message.head.id)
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

/// What the person said, in a bubble on their side, with what they sent under their words.
fn asked(scene: &Scene, message: &Message) -> Sheet {
    let Scene { set, open, width, wave, .. } = *scene;
    let theme = set.theme;
    let texts: Vec<_> =
        message.parts.iter().filter_map(|part| if let Part::Text(text) = part { Some(text) } else { None }).collect();
    let words = texts.iter().map(|text| points::shown(text)).collect::<Vec<_>>().join("\n");
    let room = room(set, width);
    let named = texts.first().map(|text| points::read(&text.more)).unwrap_or_default();
    let named = pinned::read(scene, message, named).with(sent::pictures(message).count());
    let galley = reads(set, &words, &named, room);
    let pins: Vec<_> = named.pins().collect();
    let mut within = Sheet::default();
    if !words.is_empty() {
        within.size = extent(&galley, room);
        within.text(Pos2::ZERO, galley.clone());
        sent::links(scene, message, &galley, &mut within);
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
    let finger = if phone::is_on(set.ctx) { FINGER } else { 0.0 };
    let middle = bubble.bottom() + 14.0 + finger;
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
    // Where no name comes under it, its room stays. Its tools may reach further.
    let size = vec2(width, bubble.bottom() + AFTER_PROMPT + 3.0 * finger + if wave { NAME } else { 0.0 });
    beside(set, &mut sheet, size, tools);
    sheet.size = size;
    sheet
}

/// Puts beside what is this large what a pointer over it shows.
fn beside(set: &Setter, sheet: &mut Sheet, size: Vec2, tools: Sheet) {
    sheet.tools(set, Rect::from_min_size(Pos2::ZERO, size), tools);
}

/// From one tool of a message to the next.
fn step(set: &Setter) -> f32 {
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
fn answered(scene: &Scene, message: &Message, laid: &mut Laid) -> Sheet {
    let Scene { width, wave, shapes, .. } = *scene;
    let pieces = runs::pieces(&message.parts, shapes.left(message.head.id), scene.store.reading.grouped);
    let said = spoken(scene, message, &pieces, laid);
    let after = said.iter().rposition(Option::is_some).map_or(0, |last| last + 1);
    let work = Work::of(scene, message, &pieces[after..]);
    let (mut sheet, mut gap) = (Sheet::default(), 0.0);
    for (piece, said) in pieces.iter().zip(said) {
        let (part, is_said) = match (piece, said) {
            (_, Some(said)) => (said, true),
            (Piece::Run(run), None) if !wave => (work.run(scene, message, run, laid), false),
            _ => continue,
        };
        if part.size.y > 0.0 {
            let at = vec2(IN, sheet.size.y + if sheet.size.y > 0.0 { GAP } else { 0.0 });
            if is_said {
                sheet.part(part, at)
            } else {
                sheet.beside(part, at)
            }
            gap = if is_said { GAP } else { runs::GAP };
        }
    }
    if let Some(now) = work.now(scene, message, width - IN).filter(|now| !wave && now.size.y > 0.0) {
        let top = sheet.size.y + gap;
        sheet.beside(Rc::new(now), vec2(IN, top));
    }
    for under in placed::others(scene, message).into_iter().chain(choices::note(scene, message)) {
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        sheet.place(&under, vec2(IN, top));
    }
    end(scene, message, &mut sheet);
    signed(scene, message, sheet)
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
fn signed(scene: &Scene, message: &Message, sheet: Sheet) -> Sheet {
    let under = scene.shapes.under(message.head.turn_id);
    let named = !scene.wave && under.is_some_and(|under| under.named == Some(message.head.id));
    if !named || sheet.size.y == 0.0 {
        return sheet;
    }
    let mut whole = Sheet::default();
    whole.place(&sheet, vec2(0.0, NAME));
    let name = name(scene, message);
    // A mochi signs what it says. Which model answers is only of interest to who looks, but a finger points at nothing.
    if phone::is_on(scene.set.ctx) || scene.store.mochis.iter().any(|mochi| mochi.thread == Some(scene.open.thread)) {
        whole.place(&name, Vec2::ZERO);
    } else {
        whole.aside(Rect::from_min_size(Pos2::ZERO, whole.size), name);
    }
    whole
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
    let Scene { set, open, wave, .. } = *scene;
    let (from, width) = ((message.head.id, index), scene.width - IN);
    Some(match &message.parts[index] {
        Part::Text(text) if message.head.role == Role::System && mail::is(&text.text) => {
            mail::cards(set, scene.store, open.thread, &text.text, width)
        }
        Part::Text(text) => words::words(scene, message, index, &text.text, bare, laid),
        part @ Part::Tool(_) => words::plan(scene, message, index, plan::of(part)?, laid),
        Part::Artifact(_) if wave && tiles::shows(open, from) => return None,
        part @ (Part::Image(_) | Part::File(_) | Part::Artifact(_)) => placed::made(scene, from, part)?,
        Part::Compaction { pre_tokens, post_tokens, .. } => {
            let [pre, post] = [pre_tokens, post_tokens].map(|count| count.map(|count| set.words.short(count)));
            let said = match (pre, post) {
                (Some(pre), Some(post)) => set.words.fill(FROM_TO, pre).replace("{to}", &post),
                (Some(pre), None) => set.words.fill(FROM, pre),
                _ => set.words.say(COMPACTED).into(),
            };
            divider(set, &said, width)
        }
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

const BLOCKED: Text = Text("A hook blocked this message: {}", "Un hook a bloqué ce message : {}");
const STOPPED: Text = Text("A hook stopped the turn: {}", "Un hook a arrêté le tour : {}");
const FROM_TO: Text = Text(
    "Older messages summarized to make room, {} to {to} tokens",
    "Anciens messages résumés pour faire de la place, de {} à {to} jetons",
);
const FROM: Text = Text(
    "Older messages summarized to make room, from {} tokens",
    "Anciens messages résumés pour faire de la place, depuis {} jetons",
);
const COUNCIL: Text = Text("Started a council about {}", "A réuni un conseil sur {}");
