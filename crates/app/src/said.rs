//! What is said in a conversation, laid out: a prompt in its bubble, an answer in its own, and between them what the
//! agent did, on the lines of its runs. With [`Experiment::Wave`](crate::experiments::Experiment::Wave) the wave above
//! the answer takes their place.

use crate::{
    agents,
    app::{Order, Shown},
    asks, captured, mail, markdown,
    runs::{self, Fold, Piece},
    sheet::{Act, Look, Setter, Sheet, Sign, extent, meta},
    shown::file,
    store::{Conversation, Message, Request, Store},
    team::Team,
    texts::{COPY, EFFORT, FORK_HERE, RESUME, Text},
    theme::{Face, LEADING_READING, RADIUS_BUBBLE, RADIUS_LG, TEXT_BODY, TEXT_META, TEXT_READING, Theme, icon},
    tiles::{self, tiles},
    times::local,
    tool,
};
use api::{
    Time,
    branches::{Fork, ForkParams, PointParams},
    hooks::Outcome,
    messages::{Part, Role},
    providers::Model,
    threads::Thread,
    turns::{Execution, Resume, ResumeParams, Turn, TurnStatus},
};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Vec2, pos2, vec2};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

const ERROR_TITLE: Text = Text("The agent couldn't continue", "L'agent n'a pas pu continuer");
const EDIT: Text = Text("Edit and send again from here", "Modifier et renvoyer depuis ici");
const AGAIN: Text = Text("Retry this answer", "Relancer cette réponse");
const FORK: Text = Text("Fork from here", "Bifurquer depuis ici");
const TAKEN: Text = Text("The rest of the conversation was taken back", "La suite de la conversation est retirée");
const PUT_BACK: Text = Text("Put it back", "La remettre");
const COMPACTED: Text =
    Text("Older messages summarized to make room", "Anciens messages résumés pour faire de la place");
const GIVEN_BY: Text = Text("Given by", "Confié par");
const WORKING: Text = Text("Working for", "Travaille depuis");
const FORK_WORKTREE: Text = Text("Fork into a new worktree", "Bifurquer dans un nouveau worktree");

/// Over the first message.
const TOP: f32 = 20.0;
/// Under a prompt, where its tools are, and under an answer, where its own are: those of the last one end the page.
const AFTER_PROMPT: f32 = 21.0;
const AFTER_ANSWER: f32 = 20.0;
const AFTER_LAST: f32 = 34.0;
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
    /// What each turn did stands over its answer, and not in it.
    pub wave: bool,
    /// Those it gave work to stand in a card.
    pub team: Option<&'a Team>,
}

/// What was laid out of a message and serves again while more words come.
#[derive(Default)]
pub struct Laid {
    prose: HashMap<usize, Vec<markdown::Block>>,
    /// By their first step, with what their turn had done by then.
    runs: HashMap<usize, (u64, Rc<Sheet>)>,
}

impl Laid {
    /// Something was opened, or closed.
    pub fn refold(&mut self) {
        self.runs.clear();
    }
}

/// What stands over a message: the room at the top of the page, a new day, and the team its agent put to work.
pub fn lead(scene: &Scene, item: usize) -> Sheet {
    let (set, messages) = (scene.set, &scene.open.messages);
    let mut sheet = Sheet::default();
    sheet.size.y = if item == 0 { TOP } else { 0.0 };
    let day = |message: &Message| local(message.head.created_at).date_naive();
    let Some(message) = messages.get(item) else {
        return sheet;
    };
    let before = messages[..item].iter().map(day).max().or_else(|| Some(local(Time::now()).date_naive()));
    if before.is_some_and(|before| if item == 0 { before != day(message) } else { before < day(message) }) {
        let name = Theme::text(Face::Title, 12.0, set.theme.foreground);
        let name = set.line(set.words.day(message.head.created_at), name, f32::INFINITY);
        let middle = pos2(scene.width / 2.0, sheet.size.y + 25.0);
        let chip = Rect::from_center_size(middle, name.size() + vec2(26.0, 8.0));
        for (left, right) in [(0.0, chip.left() - GAP), (chip.right() + GAP, scene.width)] {
            let rule = Rect::from_min_max(pos2(left, middle.y), pos2(right, middle.y + 1.0));
            sheet.fill(rule, 0, set.theme.border, Color32::TRANSPARENT);
        }
        sheet.fill(chip, 13, set.theme.surface_2, set.theme.border);
        sheet.mark(Align2::CENTER_CENTER, middle, name);
        sheet.size.y = chip.bottom() + APART;
    }
    let began = scene.team.and_then(|team| Some((team, agents::at(team)?)));
    let comes = |message: &Message, at: Time| message.head.created_at.0 > at.0;
    if let Some((team, at)) = began.filter(|(_, at)| comes(message, *at))
        && !messages[..item].iter().any(|before| comes(before, at))
    {
        together(scene, team, &mut sheet);
    }
    sheet
}

fn together(scene: &Scene, team: &Team, sheet: &mut Sheet) {
    let top = sheet.size.y + APART - GAP;
    sheet.place(&agents::card(scene, team), vec2(0.0, top));
    sheet.size.y += APART;
}

/// A message, under its lead and under the wave of its turn.
pub fn lay(scene: &Scene, message: &Message, laid: &mut Laid) -> Sheet {
    if let Some(parent) = scene.parent.filter(|_| given(scene.open, message)) {
        return entrusted(scene, message, parent);
    }
    match message.head.role {
        Role::User => asked(scene, message),
        Role::Assistant | Role::System => answered(scene, message, laid),
    }
}

/// Whether a prompt is the work that another conversation gave.
fn given(open: &Conversation, message: &Message) -> bool {
    open.before.is_none() && open.messages.first().is_some_and(|first| first.head.id == message.head.id)
}

/// Who gave the work, and the work itself: nobody said it here, so it is no bubble.
fn entrusted(scene: &Scene, message: &Message, parent: &Thread) -> Sheet {
    let Scene { set, width, .. } = *scene;
    let theme = set.theme;
    let mut sheet = Sheet::default();
    let text = |face, ink| Theme::text(face, TEXT_BODY, ink);
    let from = set.line(set.words.say(GIVEN_BY), text(Face::Text, theme.foreground), width);
    let name = set.line(&parent.title, text(Face::Title, theme.foreground), width - from.size().x - 120.0);
    let time = meta(set, set.words.moment(message.head.created_at), theme.suggestion);
    sheet.mark(Align2::CENTER_CENTER, pos2(8.0, 14.0), set.icon(icon::TEAM, 16.0, theme.suggestion));
    let place = Rect::from_min_size(pos2(30.0 + from.size().x, 4.0), name.size());
    sheet.text(pos2(25.0, 14.0 - from.size().y / 2.0), from);
    sheet.mark(Align2::LEFT_CENTER, pos2(place.right() + 9.0, 14.0), time);
    sheet.press(place, &parent.title, Look::Link, Order::Show(Shown::Thread(parent.id)));
    sheet.mark(Align2::LEFT_CENTER, pos2(place.left(), 14.0), name);
    let words =
        message.parts.iter().filter_map(|part| if let Part::Text(text) = part { Some(&*text.text) } else { None });
    let words = words.collect::<Vec<_>>().join("\n");
    // What the core tells every subagent comes first, and is not the work.
    let work = words.split_once("supplied as JSON data:\n").and_then(|(_, work)| serde_json::from_str(work).ok());
    let task = markdown::prose(set, &work.unwrap_or(words), width - 32.0, theme.foreground, &mut Vec::new());
    let card = Rect::from_min_size(pos2(0.0, 42.0), vec2(width, task.size.y + 24.0));
    sheet.fill(card, RADIUS_LG, theme.card, Color32::TRANSPARENT);
    sheet.place(&task, vec2(16.0, card.top() + 12.0));
    sheet.size = vec2(width, card.bottom() + APART);
    sheet
}

/// What the person said, in a bubble on their side.
fn asked(scene: &Scene, message: &Message) -> Sheet {
    let Scene { set, open, width, wave, .. } = *scene;
    let theme = set.theme;
    let mut sheet = Sheet::default();
    let mut words = Vec::new();
    for (index, part) in message.parts.iter().enumerate() {
        if let Part::Text(text) = part {
            words.push(&*text.text);
        } else if let Some(file) = file(scene, message.head.id, index, part, vec2(300.0, 220.0)) {
            let top = sheet.size.y;
            sheet.place(&file, vec2(width - file.size.x, top));
            sheet.size.y += 8.0;
        }
    }
    let words = words.join("\n");
    let mut format = Theme::text(Face::Text, TEXT_READING, theme.foreground);
    format.line_height = Some(LEADING_READING);
    let room = (width * 0.85).min(720.0) - PAD.x * 2.0;
    let galley = set.text(words.clone(), format, room);
    let size = extent(&galley, room) + PAD * 2.0;
    let bubble = Rect::from_min_size(pos2(width - size.x, sheet.size.y), size);
    let corners = CornerRadius { se: 6, ..CornerRadius::same(RADIUS_BUBBLE) };
    sheet.fill(bubble, corners, theme.said, theme.accent_edge);
    sheet.text(bubble.min + PAD, galley);

    let mut tools = Sheet::default();
    let middle = bubble.bottom() + 14.0;
    let time = meta(set, set.words.moment(message.head.created_at), theme.muted);
    let left = width - time.size().x - 6.0;
    tools.mark(Align2::LEFT_CENTER, pos2(left, middle), time);
    let edit = (icon::PENCIL, set.words.say(EDIT), Order::Edit(message.head.id));
    let copy = (icon::COPY, set.words.say(COPY), Order::Copy(words));
    // What a turn at work was asked cannot be taken back.
    let running = open.running().is_some_and(|turn| turn.id == message.head.turn_id);
    for (nth, (mark, name, order)) in [edit, copy].into_iter().skip(usize::from(running)).enumerate() {
        tools.tool(set, pos2(left - 21.0 - nth as f32 * 32.0, middle), mark, name, Act::Does(order));
    }
    // Where no name comes under it, its room stays. Its tools may reach further.
    let size = vec2(width, bubble.bottom() + AFTER_PROMPT + if wave { NAME } else { 0.0 });
    sheet.aside(Rect::from_min_size(Pos2::ZERO, size), tools);
    sheet.size = size;
    sheet
}

/// What the agent said, and what it did in between.
fn answered(scene: &Scene, message: &Message, laid: &mut Laid) -> Sheet {
    let Scene { open, width, wave, .. } = *scene;
    let turn = message.head.turn_id;
    let of_turn = || open.messages.iter().filter(|other| other.head.turn_id == turn && other.head.role != Role::User);
    let named = !wave && of_turn().next().is_some_and(|first| first.head.id == message.head.id);
    let done = of_turn().map(|message| message.done).max().unwrap_or_default();
    let pieces = runs::pieces(&message.parts);
    // Its last words are the answer. Those before a step, and those that still come, only accompany the work.
    let worked = pieces.iter().rposition(|piece| matches!(piece, Piece::Run(_)));
    let follows = of_turn().skip_while(|other| other.head.id != message.head.id).skip(1);
    let on = message.streams() || follows.flat_map(|other| &other.parts).any(|part| matches!(part, Part::Tool(_)));
    let mut sheet = Sheet::default();
    for (nth, piece) in pieces.iter().enumerate() {
        let part = match piece {
            Piece::Run(_) if wave => continue,
            Piece::Run(run) => {
                let known = laid.runs.get(&run[0]).filter(|(at, _)| *at == done).map(|(_, sheet)| sheet.clone());
                let known = known.unwrap_or_else(|| Rc::new(runs::run(scene, message, run, width - IN)));
                laid.runs.insert(run[0], (done, known.clone()));
                known
            }
            Piece::Part(index) => {
                let bare = on || worked.is_some_and(|worked| nth < worked);
                Rc::new(said(scene, message, *index, bare, laid).unwrap_or_default())
            }
        };
        if part.size.y > 0.0 {
            let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
            sheet.place(&part, vec2(IN, top));
        }
    }
    end(scene, message, &mut sheet);
    if !named || sheet.size.y == 0.0 {
        return sheet;
    }
    let mut whole = Sheet::default();
    whole.place(&sheet, vec2(0.0, NAME));
    let name = name(scene, message);
    // A mochi signs what it says. Which model answers is only of interest to who looks.
    if scene.store.mochis.iter().any(|mochi| mochi.thread == Some(open.thread)) {
        whole.place(&name, Vec2::ZERO);
    } else {
        whole.aside(Rect::from_min_size(Pos2::ZERO, whole.size), name);
    }
    whole
}

/// One thing that was said. `bare` words have no bubble: they are not the answer.
fn said(scene: &Scene, message: &Message, index: usize, bare: bool, laid: &mut Laid) -> Option<Sheet> {
    let Scene { set, open, wave, .. } = *scene;
    let (from, width) = ((message.head.id, index), scene.width - IN);
    Some(match &message.parts[index] {
        Part::Text(text) if message.head.role == Role::System && mail::is(&text.text) => {
            mail::cards(set, scene.store, open.thread, &text.text, width)
        }
        Part::Text(text) => {
            let ink = if bare { set.theme.muted } else { set.theme.foreground };
            let known = laid.prose.entry(index).or_default();
            let words = markdown::prose(set, &text.text, width - PAD.x * 2.0, ink, known);
            let mut sheet = Sheet::default();
            let bubble = Rect::from_min_size(Pos2::ZERO, words.size + PAD * 2.0);
            if !bare {
                let corners = CornerRadius { sw: 6, ..CornerRadius::same(RADIUS_BUBBLE) };
                sheet.fill(bubble, corners, set.theme.surface_2, set.theme.frame_edge);
            }
            sheet.place(&words, PAD);
            sheet.size = bubble.size();
            sheet
        }
        Part::Artifact(_) if wave && tiles::shows(open, from) => return None,
        part @ (Part::Image(_) | Part::File(_) | Part::Artifact(_)) => {
            let mut sheet = Sheet::default();
            sheet.place(&file(scene, message.head.id, index, part, vec2(width.min(560.0), 480.0))?, vec2(0.0, AROUND));
            sheet.size.y += AROUND;
            sheet
        }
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
        Part::Question { answer: Some(_), .. } => {
            let about = tool::about(set.words, &message.parts, index);
            event(set, &format!("{} {}", about.name, about.detail), width)
        }
        // What waits has its own card.
        _ => return None,
    })
}

/// Who answers: a mochi by its face, or the model by the mark of its agent.
fn name(scene: &Scene, message: &Message) -> Sheet {
    let Scene { set, store, open, .. } = *scene;
    let mut sheet = Sheet::default();
    let (name, sign) = if let Some(mochi) = store.mochis.iter().find(|mochi| mochi.thread == Some(open.thread)) {
        (mochi.name.clone(), Sign::Mochi(mochi.portrait.clone()))
    } else {
        let turn = open.turns.iter().find(|turn| turn.id == message.head.turn_id).map(|turn| &turn.execution);
        let provider = turn.map(|turn| &*turn.provider_id);
        let Some(provider) = provider.or_else(|| Some(&*store.thread(open.thread)?.provider_id)) else {
            return sheet;
        };
        let agent = store.agent(provider);
        let models = store.provider(provider).map_or(&[][..], |provider| &provider.models);
        let model = model(store, provider, turn).filter(|_| models.len() > 1);
        (model.map_or(agent, |model| &model.name).to_string(), Sign::Agent(provider.into(), agent.into()))
    };
    sheet.sign(pos2(11.0, 10.0), sign);
    sheet.mark(Align2::LEFT_CENTER, pos2(24.0, 10.0), meta(set, name, set.theme.muted));
    sheet
}

/// The model a turn ran on, or the one its agent takes when none was asked for.
fn model<'a>(store: &'a Store, provider: &str, turn: Option<&Execution>) -> Option<&'a Model> {
    let asked = turn.and_then(|turn| turn.effective_model.as_ref().or(turn.model.as_ref()));
    store.provider(provider)?.models.iter().find(|model| asked.map_or(model.default, |id| *id == model.id))
}

/// All there is to know of a turn, a line each: what it ran on, how hard it thought, what it used and what that costs.
fn details(scene: &Scene, turn: &Turn) -> String {
    let (words, on) = (scene.set.words, &turn.execution);
    let model = model(scene.store, &on.provider_id, Some(on));
    let name = model.map_or_else(|| on.model.clone(), |model| Some(model.name.clone()));
    let agent = scene.store.agent(&on.provider_id);
    let runs = name.filter(|name| name != agent).map_or_else(|| agent.into(), |name| format!("{agent}, {name}"));
    let level = on.effort.as_ref().map(|effort| {
        let known = model.and_then(|model| model.effort.as_ref()?.levels.iter().find(|level| level.id == *effort));
        words.set_to(words.say(EFFORT), known.map_or(&**effort, |level| words.level(level)))
    });
    let times = turn.started_at.zip(turn.finished_at);
    let worked = times.map(|(from, to)| words.worked(turn.status, (to.0 - from.0) as f32 / 1000.0));
    let used = turn.usage.iter().flat_map(|usage| words.used(usage));
    let cost = turn.usage.as_ref().and_then(|usage| usage.cost_usd_equivalent).map(|cost| words.cost(cost));
    let lines = [Some(runs), level, worked].into_iter().flatten().chain(used).chain(cost);
    lines.collect::<Vec<_>>().join("\n")
}

/// What the last message of a turn ends with: why it failed, how long it worked and what can be done with it.
fn end(scene: &Scene, message: &Message, sheet: &mut Sheet) {
    let Scene { open, width, wave, .. } = *scene;
    let turn = open.turns.iter().find(|turn| turn.id == message.head.turn_id);
    let last = open.messages.iter().rfind(|other| other.head.turn_id == message.head.turn_id);
    let last = last.is_some_and(|last| last.head.id == message.head.id);
    if !last || message.streams() || turn.is_some_and(|turn| turn.finished_at.is_none()) {
        sheet.size.y += if sheet.size.y > 0.0 { GAP } else { 0.0 };
        return;
    }
    let told = message.parts.iter().any(|part| matches!(part, Part::Error { .. }));
    if let Some(turn) = turn.filter(|turn| turn.status == TurnStatus::Error && !told) {
        let why = wrong(scene, message, turn.error.as_deref().unwrap_or_default());
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        sheet.place(&why, vec2(IN, top));
    }
    let ends = open.messages.last().is_some_and(|last| last.head.id == message.head.id);
    if ends && wave {
        let tiles = tiles(scene, message.head.turn_id);
        let gap = if sheet.size.y > 0.0 && tiles.size.y > 0.0 { 22.0 } else { 0.0 };
        sheet.place(&tiles, vec2(0.0, sheet.size.y + gap));
    }
    let (middle, after) = if ends { (22.0, AFTER_LAST) } else { (AFTER_ANSWER / 2.0, AFTER_ANSWER) };
    let bottom = sheet.size.y;
    foot(scene, message, turn, pos2(IN, bottom + middle), ends, sheet);
    sheet.size = vec2(width, bottom + after);
}

/// How long a turn worked and what can be done with its answer. An old one that went well says it under the pointer.
fn foot(scene: &Scene, message: &Message, turn: Option<&Turn>, at: Pos2, ends: bool, sheet: &mut Sheet) {
    let Scene { set, .. } = *scene;
    let (mut line, mut more) = (Sheet::default(), Sheet::default());
    let mut left = at.x;
    let times = turn.and_then(|turn| Some((turn.status, turn.started_at?, turn.finished_at?)));
    if let Some((status, from, to)) = times {
        let cut = matches!(status, TurnStatus::Error | TurnStatus::Stopped);
        let worked = set.words.worked(status, (to.0 - from.0) as f32 / 1000.0);
        let worked = meta(set, worked, set.theme.muted);
        let ended = meta(set, format!(" · {}", set.words.ended(status, to)), set.theme.muted);
        let middle = left + worked.size().x;
        left = middle + ended.size().x + 31.0;
        let top = at.y - worked.size().y / 2.0;
        (if cut || ends { &mut line } else { &mut more }).text(pos2(at.x, top), worked);
        (if cut { &mut line } else { &mut more }).mark(Align2::LEFT_CENTER, pos2(middle, at.y), ended);
    }
    let words = message.parts.iter().filter_map(|part| match part {
        Part::Text(text) if !text.text.trim().is_empty() => Some(&*text.text),
        _ => None,
    });
    let words = words.collect::<Vec<_>>().join("\n\n");
    let said = !words.is_empty();
    let does = |mark, name: &str, act| Some((mark, name.to_string(), act));
    let copy = does(icon::COPY, set.words.say(COPY), Act::Does(Order::Copy(words))).filter(|_| said);
    let again = does(icon::AGAIN, set.words.say(AGAIN), Act::Does(Order::Again(message.head.turn_id))).filter(|_| ends);
    let fork = |worktree| {
        let point = PointParams { thread_id: message.head.thread_id, message_id: message.head.id };
        Order::fork::<Fork>(ForkParams { point, worktree })
    };
    let ways =
        [(icon::FORK, set.words.say(FORK_HERE), fork(false)), (icon::BRANCH, set.words.say(FORK_WORKTREE), fork(true))];
    let fork = does(icon::FORK, set.words.say(FORK), Act::Offers(ways.into()));
    let tells = turn.and_then(|turn| does(icon::INFO, &details(scene, turn), Act::Tells));
    for (mark, name, act) in [copy, again, fork, tells].into_iter().flatten() {
        more.tool(set, pos2(left, at.y), mark, name, act);
        left += 32.0;
    }
    sheet.place(&line, Vec2::ZERO);
    sheet.aside(Rect::from_min_size(Pos2::ZERO, vec2(scene.width, at.y + 14.0)), more);
}

const BLOCKED: Text = Text("A hook blocked this message: {}", "Un hook a bloqué ce message : {}");
const STOPPED: Text = Text("A hook stopped the turn: {}", "Un hook a arrêté le tour : {}");
const FROM_TO: Text = Text(
    "Older messages summarized to make room, from {} to {to} tokens",
    "Anciens messages résumés pour faire de la place, de {} à {to} jetons",
);
const FROM: Text = Text(
    "Older messages summarized to make room, from {} tokens",
    "Anciens messages résumés pour faire de la place, depuis {} jetons",
);
const COUNCIL: Text = Text("Started a council about {}", "A réuni un conseil sur {}");

/// A line across the conversation that says what became of the messages above it.
fn divider(set: &Setter, text: &str, width: f32) -> Sheet {
    let mut sheet = Sheet::default();
    let said = set.line(text, Theme::text(Face::Text, TEXT_META, set.theme.muted), width - 60.0);
    let (middle, room) = (12.0, (width - said.size().x) / 2.0 - 14.0);
    for left in [0.0, width - room] {
        let line = Rect::from_min_size(pos2(left, middle), vec2(room, 1.0));
        sheet.fill(line, 0, set.theme.border, Color32::TRANSPARENT);
    }
    sheet.text(pos2(width / 2.0, middle) - said.size() / 2.0, said);
    sheet.size.y = middle * 2.0;
    sheet
}

/// Something that happened, on a line.
fn event(set: &Setter, text: &str, width: f32) -> Sheet {
    let mut sheet = Sheet::default();
    sheet.text(pos2(0.0, 3.0), set.text(text, Theme::text(Face::Text, TEXT_BODY, set.theme.suggestion), width));
    sheet.size.y += 3.0;
    sheet
}

/// Why the agent stopped, and how it goes on.
fn wrong(scene: &Scene, message: &Message, why: &str) -> Sheet {
    let Scene { set, open, .. } = *scene;
    let (theme, width) = (set.theme, scene.width - IN);
    let mut sheet = Sheet::default();
    let last = open.turns.iter().rfind(|turn| turn.started_at.is_some());
    let resumes = last.is_some_and(|turn| turn.id == message.head.turn_id && turn.status == TurnStatus::Error);
    let room = width - if resumes { 200.0 } else { 54.0 };
    let title = set.line(set.words.say(ERROR_TITLE), Theme::text(Face::Title, TEXT_META, theme.foreground), room);
    let why = set.text(why, Theme::text(Face::Text, TEXT_META, theme.muted), room);
    let ground = Rect::from_min_size(Pos2::ZERO, vec2(width, why.size().y + 41.0));
    sheet.fill(ground, RADIUS_LG, theme.surface_2.lerp_to_gamma(theme.danger, 0.1), Color32::TRANSPARENT);
    sheet.mark(Align2::CENTER_CENTER, pos2(20.0, 19.0), set.icon(icon::ALERT, 16.0, theme.danger));
    let right = 38.0 + title.size().x.max(extent(&why, room).x) + 10.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(38.0, 19.0), title);
    sheet.text(pos2(38.0, 30.0), why);
    if resumes {
        let name = meta(set, set.words.say(RESUME), theme.muted);
        let button = Rect::from_min_size(pos2(right, 6.0), vec2(name.size().x + 42.0, 26.0));
        let resume = ResumeParams {
            thread_id: open.thread,
            turn_id: message.head.turn_id,
            model: None,
            effort: None,
            expected_selection_version: None,
        };
        sheet.press(button, set.words.say(RESUME), Look::Outline, Order::tell::<Resume>(resume));
        let mark = set.icon(icon::AGAIN, 13.0, theme.muted);
        sheet.mark(Align2::CENTER_CENTER, button.left_center() + vec2(18.0, 0.0), mark);
        sheet.mark(Align2::LEFT_CENTER, button.left_center() + vec2(31.0, 0.0), name);
    }
    sheet
}

/// What follows the last message: those at work, since when the turn goes on, what waits on the person, and what they
/// took back. `phase` is what an agent that does nothing yet is at.
pub fn tail(scene: &Scene, phase: Option<&str>) -> Sheet {
    let Scene { set, store, open, width, .. } = *scene;
    let mut sheet = Sheet::default();
    let began = scene.team.and_then(|team| Some((team, agents::at(team)?)));
    if let Some((team, at)) = began
        && open.messages.iter().all(|message| message.head.created_at.0 <= at.0)
    {
        together(scene, team, &mut sheet);
    }
    let runs =
        |message: &Message| message.parts.iter().any(|part| matches!(part, Part::Tool(call) if tool::runs(call)));
    let turn = open.running().filter(|_| !scene.wave && !open.waits());
    if let Some((turn, from)) = turn.and_then(|turn| Some((turn, turn.started_at?)))
        && !open.messages.iter().any(|message| message.head.turn_id == turn.id && runs(message))
    {
        let middle = sheet.size.y + 10.0;
        let said = meta(set, phase.unwrap_or(set.words.say(WORKING)), set.theme.muted);
        let right = IN + said.size().x + 4.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(IN, middle), said);
        sheet.clock(set, Align2::LEFT_CENTER, pos2(right, middle), from, false);
        sheet.size.y += GAP;
    }
    // The one that was asked first is on top.
    for asked in store.requests.iter().rev().filter(|asked| store.root(asked.thread()) == open.thread) {
        let card = match asked {
            Request::Permission(asked) => asks::permission(set, asked, width),
            Request::Window(thread, asked) => {
                let agent = store.thread(*thread).map_or("", |thread| store.agent(&thread.provider_id));
                asks::window(set, agent, *thread, asked, width)
            }
            Request::Question(_) => continue,
        };
        let top = sheet.size.y;
        sheet.place(&card, vec2(0.0, top));
        sheet.size.y += 12.0;
    }
    if let Some(back) = open.taken {
        let middle = sheet.size.y + 16.0;
        let said = set.line(set.words.say(TAKEN), Theme::text(Face::Text, TEXT_BODY, set.theme.suggestion), width);
        let right = said.size().x + 40.0 + 90.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(0.0, middle), said);
        sheet.button(set, right, middle, set.words.say(PUT_BACK), Look::Bare, Order::PutBack(back));
        sheet.size.y += 16.0;
    }
    sheet
}
