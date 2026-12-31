//! What waits on a person: a permission, as a card in the conversation, and a question, above the box they type in.

pub mod answers;
pub mod card;
pub mod decision;
mod permission;
pub mod pill;
mod plan;
pub mod rows;
pub mod setting;

pub use permission::{Verdict, command, permission};

use crate::{
    app::{Order, Shown},
    markdown,
    sheet::{Act, Look, Setter, Sheet, meta},
    store::Request,
    texts::{ANSWER, OPEN, REFUSE, SKIP, Text},
    theme::{Face, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon, pad},
    tool,
    words::Words,
};
use api::{
    ThreadId,
    messages::Tool,
    permissions::Permission,
    questions::{OpenPage, Question, Skip, SkipParams, told},
    threads::Thread,
    windows::{Answer, Ask, CaptureKind, Consent, ConsentParams},
};
use egui::{Align2, Color32, CornerRadius, Id, Rect, Vec2, pos2, vec2};
use permission::Choice;
use rows::Rows;

const ALLOW_WHAT: Text = Text("Allow or deny: {}", "Autoriser ou refuser : {}");
const ANSWER_WHAT: Text = Text("Answer: {}", "Répondre : {}");
const IN_WRITING: Text = Text("Answer in writing", "Répondre par écrit");
const PICK_FIRST: Text = Text("Pick an option first", "Choisissez d'abord une option");
/// Over what a card is about: its sign, its title and how it stands.
const HEAD: f32 = 54.0;
/// The room of the buttons at the foot of a card.
const FOOT: f32 = 58.0;
/// Where the title of a question begins, the middle of its first line, and what is between it and what is under it.
const TITLE: f32 = 18.0;
pub const FIRST: f32 = 32.0;
const UNDER: f32 = 8.0;
const OPEN_PAGE: Text = Text("Open the page", "Ouvrir la page");
const WAITING_APPROVAL: Text = Text("Waiting for approval", "En attente d'approbation");

/// The call an agent waits to make, in a line.
pub fn call(asked: &Permission) -> String {
    tool::title(&Tool { name: asked.tool_name.clone(), input: asked.input.clone(), ..Tool::default() })
}

/// What a person is asked, in a line.
pub fn about(words: &Words, asked: &Request) -> String {
    match asked {
        Request::Question(asked) => words.fill(ANSWER_WHAT, told::head(&asked.text)),
        Request::Permission(asked) => words.fill(ALLOW_WHAT, call(asked)),
        Request::Window(_, asked) => words.fill(ALLOW_WHAT, &asked.process),
    }
}

/// A program that an agent waits to look at, and the answers to it.
pub fn window(set: &Setter, agent: &str, thread: ThreadId, asked: &Ask, width: f32) -> Sheet {
    let title = set.words.say(CAPTURES).replacen("{}", agent, 1).replacen("{}", &asked.process, 1);
    let kind = match asked.kind {
        CaptureKind::Screenshot => Text("A screenshot", "Une capture d'écran"),
        CaptureKind::Clip => Text("A short clip", "Une courte séquence"),
        CaptureKind::Stream => Text("A live view in the Window panel", "Une vue en direct dans le panneau Fenêtre"),
    };
    let waits = set.words.fill(WAITS, set.words.moment(asked.expires_at));
    let said = format!("{}\n{}\n{waits}", set.words.say(kind), asked.path);
    let choices = looks(thread, asked).map(|(name, look, order)| Choice::plain(set.words.say(name), look, order));
    let body = well(set, &said, width - 2.0 * pad::IN);
    let mut sheet = card(set, (icon::MONITOR, &title), None, &body, choices.into(), width);
    sheet.about(Id::unique(asked.request_id));
    sheet
}

/// What a person can answer to an agent that wants to look at a program.
pub fn looks(thread_id: ThreadId, asked: &Ask) -> [(Text, Look, Order); 3] {
    let answer = |answer| Order::tell::<Consent>(ConsentParams { thread_id, request_id: asked.request_id, answer });
    [
        (Text("Allow once", "Autoriser une fois"), Look::Primary, answer(Answer::Once)),
        (Text("Always for this project", "Toujours pour ce projet"), Look::Outline, answer(Answer::Always)),
        (REFUSE, Look::Outline, answer(Answer::Refuse)),
    ]
}

/// How the person answered, or that nobody did.
pub fn looked(words: &Words, asked: &Ask) -> Option<String> {
    let said = match asked.answer? {
        Answer::Once => Text("Allowed once: {}", "Autorisé une fois : {}"),
        Answer::Always => Text("Always allowed in this project: {}", "Toujours autorisé dans ce projet : {}"),
        Answer::Refuse => Text("Denied: {}", "Refusé : {}"),
        Answer::Expired => Text("Not answered in time: {}", "Délai de réponse dépassé : {}"),
    };
    Some(words.fill(said, &asked.process))
}

pub const ASKED_BY: Text = Text("Asked by {}", "Demandé par {}");
const CAPTURES: Text = Text("{} wants to capture {}", "{} veut capturer {}");
const WAITS: Text = Text("The capture waits until {}.", "La capture attend votre réponse jusqu'à {}.");

/// What a card is about, as it is written.
fn well(set: &Setter, about: &str, width: f32) -> Sheet {
    let about = set.text(about, Theme::text(Face::Mono, TEXT_META, set.theme.foreground), width - 24.0);
    let mut sheet = Sheet::default();
    let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, about.size().y + 20.0));
    sheet.fill(ground, RADIUS_SM, set.theme.code, set.theme.border);
    sheet.text(pos2(12.0, 10.0), about);
    sheet
}

/// A card on which a person answers: its sign and its title, what is behind its `i`, what it is about, and the `choices`
/// in its foot, from the right.
fn card(
    set: &Setter,
    (sign, title): (char, &str),
    raw: Option<String>,
    body: &Sheet,
    choices: Vec<Choice>,
    width: f32,
) -> Sheet {
    let theme = set.theme;
    let rows = Rows::of(set, choices.into_iter().rev(), width - 2.0 * pad::IN);
    let (foot, middle) = (HEAD + body.size.y + pad::IN, HEAD / 2.0);
    let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, foot + FOOT + rows.more()));

    let mut sheet = Sheet::default();
    sheet.shape(theme.rest(ground, RADIUS_LG.into()));
    let paper = if theme.dark { theme.card } else { theme.surface_2 };
    sheet.fill(ground, RADIUS_LG, paper, theme.edge);
    let floor = CornerRadius { sw: RADIUS_LG, se: RADIUS_LG, ..CornerRadius::ZERO };
    let floor_rect = Rect::from_min_max(pos2(1.0, foot), ground.max - Vec2::splat(1.0));
    sheet.fill(floor_rect, floor, theme.hover.gamma_multiply(0.5), Color32::TRANSPARENT);
    let line = Rect::from_min_size(pos2(1.0, foot), vec2(width - 2.0, 1.0));
    sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);

    let tile = Rect::from_center_size(pos2(pad::IN + 14.0, middle), Vec2::splat(28.0));
    sheet.fill(tile, RADIUS_SM, theme.live_soft, Color32::TRANSPARENT);
    sheet.mark(Align2::CENTER_CENTER, tile.center(), set.icon(sign, 15.0, theme.live));
    let mut right = width - pad::IN;
    if let Some(raw) = raw {
        sheet.tool(set, pos2(right - 8.0, middle), icon::INFO, raw, Act::Tells);
        right -= 32.0;
    }
    let state = meta(set, set.words.say(WAITING_APPROVAL), theme.muted);
    let dot = pos2(right - state.size().x - 9.0, middle);
    sheet.fill(Rect::from_center_size(dot, Vec2::splat(6.0)), 3, theme.live, Color32::TRANSPARENT);
    sheet.mark(Align2::RIGHT_CENTER, pos2(right, middle), state);
    let title = set.line(title, Theme::text(Face::Title, TEXT_BODY, theme.foreground), dot.x - tile.right() - 23.0);
    sheet.text(pos2(tile.right() + 10.0, middle - title.size().y / 2.0), title);
    sheet.place(body, vec2(pad::IN, HEAD));
    rows.put(&mut sheet, width - pad::IN, foot + FOOT / 2.0);
    sheet.size = ground.size();
    sheet
}

/// How high the line is that says which subagent asks, over its question.
pub const BY: f32 = 32.0;

/// The line that says which subagent asks, and leads to it.
pub fn by(set: &Setter, of: &Thread, width: f32) -> Sheet {
    let (theme, middle, mut sheet) = (set.theme, 24.0, Sheet::default());
    sheet.mark(Align2::CENTER_CENTER, pos2(pad::SIGN, middle), set.icon(icon::BOT, 14.0, theme.muted));
    let by = Theme::text(Face::Text, TEXT_META, theme.muted);
    let by = set.line(set.words.fill(ASKED_BY, &of.title), by, width - 160.0);
    sheet.text(pos2(pad::WORDS, middle - by.size().y / 2.0), by);
    let open = Theme::text(Face::Text, TEXT_META, theme.accent_text);
    let open = set.line(set.words.say(OPEN), open, f32::INFINITY);
    let size = vec2(open.size().x + 22.0, 26.0);
    let place = Rect::from_min_size(pos2(width - pad::IN + 11.0 - size.x, middle - 13.0), size);
    sheet.press(place, set.words.say(OPEN), Look::Bare, Order::Show(Shown::Thread(of.id)));
    sheet.mark(Align2::CENTER_CENTER, place.center(), open);
    sheet
}

/// What the sign before a question and the button that folds its card, at its two ends, take of its width.
const BESIDE: f32 = pad::WORDS + 48.0;

/// What explains a question, under it, and the room it has on its card: past that it scrolls.
pub struct Body {
    pub sheet: Sheet,
    pub room: Rect,
}

/// The question at the top of the box, with what can be picked. `picked` are the options chosen so far. One of a subagent
/// is `of` it. When the box does not answer it, the card sends what is picked by itself, and can have the box answer it
/// unless a message is replaced there. What explains it is given beside the card, which only keeps its room.
pub fn question(
    set: &Setter,
    asked: &Question,
    of: Option<&Thread>,
    (picked, in_box, replaces): (&[String], bool, bool),
    width: f32,
) -> (Sheet, Option<Body>) {
    let theme = set.theme;
    let told = told::cut(&asked.text);
    let title = set.text(told.head, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), width - BESIDE);
    let mut sheet = Sheet::default();
    let mut top = 0.0;
    if let Some(of) = of {
        top = BY;
        sheet.place(&by(set, of, width), Vec2::ZERO);
    }
    let dot = Rect::from_center_size(pos2(pad::SIGN, top + FIRST), Vec2::splat(6.0));
    sheet.fill(dot, 3, theme.live, Color32::TRANSPARENT);
    top += TITLE;
    let choices = choices(set, asked, of, (picked, in_box, replaces), width);
    let window = set.ctx.content_rect().height();
    // A title that is a text of its own scrolls with the rest, beside the button that folds the card.
    let is_long = title.size().y > body_room(window, top + choices.size.y);
    let wide = width - if is_long { BESIDE } else { pad::WORDS + pad::IN };
    let explains =
        (!told.body.is_empty()).then(|| markdown::prose(set, &told.body, wide, theme.foreground, &mut Vec::new()));
    let mut below = top;
    let under = if is_long {
        let mut all = Sheet::default();
        let after = vec2(0.0, title.size().y + UNDER);
        all.text(pos2(0.0, 0.0), title);
        explains.iter().for_each(|under| all.place(under, after));
        Some(all)
    } else {
        below += title.size().y;
        sheet.text(pos2(pad::WORDS, top), title);
        explains
    };
    let body = under.map(|sheet| {
        let from = if is_long { below } else { below + UNDER };
        let tall = body_room(window, from + choices.size.y).min(sheet.size.y);
        let right = width - if is_long { BESIDE - pad::WORDS } else { 4.0 };
        Body { sheet, room: Rect::from_min_max(pos2(pad::WORDS, from), pos2(right, from + tall)) }
    });
    let below = body.as_ref().map_or(below, |body| body.room.bottom());
    sheet.place(&choices, vec2(0.0, below + UNDER));
    sheet.about(Id::unique(asked.id));
    (sheet, body)
}

/// How much of a window what explains a question takes at most, where the rest of its card takes `rest`: the question, the
/// choices and the box stay in view.
fn body_room(window: f32, rest: f32) -> f32 {
    const THREE_LINES: f32 = 80.0;
    (window * 0.7 - rest).min(window * 0.3).max(THREE_LINES)
}

/// What can be picked, and the buttons under it.
fn choices(
    set: &Setter,
    asked: &Question,
    of: Option<&Thread>,
    (picked, in_box, replaces): (&[String], bool, bool),
    width: f32,
) -> Sheet {
    // The ground of a row begins before its key, which stands under the sign of the question.
    const BEFORE: f32 = pad::IN - 10.0;
    let (theme, mut sheet, mut top) = (set.theme, Sheet::default(), 0.0);
    let room = width - pad::WORDS - pad::IN;
    for (number, option) in asked.options.iter().enumerate() {
        let on = picked.contains(&option.id);
        let label = set.line(&option.label, Theme::text(Face::Title, TEXT_BODY, theme.foreground), room);
        let about = option
            .description
            .as_ref()
            .map(|about| set.text(about, Theme::text(Face::Text, TEXT_META, theme.subtle), room));
        let height = 40.0 + about.as_ref().map_or(0.0, |about| about.size().y);
        let row = Rect::from_min_size(pos2(BEFORE, top + 2.0), vec2(width - 2.0 * BEFORE, height));
        if on {
            sheet.fill(row, RADIUS_MD, theme.accent_soft, theme.accent_edge);
        }
        let look = if on { Look::Drawn } else { Look::Bare };
        sheet.press(row, &option.label, look, Order::Pick(option.id.clone()));
        // The key that chooses it, and a tick once it did.
        let key = Rect::from_center_size(pos2(pad::SIGN, row.center().y), Vec2::splat(20.0));
        let (ground, ink) = if on { (theme.accent, theme.accent_ink) } else { (theme.surface_2, theme.subtle) };
        sheet.fill(key, RADIUS_SM, ground, if on { theme.accent } else { theme.edge });
        let digit = || set.line((number + 1).to_string(), Theme::text(Face::Title, TEXT_META, ink), f32::INFINITY);
        sheet.mark(Align2::CENTER_CENTER, key.center(), if on { set.icon(icon::CHECK, 13.0, ink) } else { digit() });
        sheet.mark(Align2::LEFT_CENTER, pos2(pad::WORDS, row.top() + 20.0), label);
        if let Some(about) = about {
            sheet.mark(Align2::LEFT_TOP, pos2(pad::WORDS, row.top() + 31.0), about);
        }
        top = row.bottom();
    }
    let this = SkipParams { thread_id: asked.thread_id, question_id: asked.id };
    let plain = |name, look, order| Choice::plain(set.words.say(name), look, order);
    // What the person has to do there comes before their answer.
    let page = asked.open.as_ref().map(|page| Choice {
        sign: Some(icon::GLOBE),
        hint: page.url.clone(),
        ..plain(OPEN_PAGE, Look::Outline, Order::tell::<OpenPage>(this))
    });
    let writes = !in_box && !replaces && asked.allow_text && of.is_none();
    let writes = writes.then(|| plain(IN_WRITING, Look::Bare, Order::InWriting(asked.id)));
    let skip = plain(SKIP, Look::Outline, Order::tell::<Skip>(this));
    let answers = !in_box && !asked.options.is_empty();
    let answers = answers.then(|| match picked {
        [] => Choice { hint: set.words.say(PICK_FIRST).into(), ..plain(ANSWER, Look::Outline, Order::Say(PICK_FIRST)) },
        picked => plain(ANSWER, Look::Primary, answers::options(asked, picked.to_vec())),
    });
    let rows = Rows::of(set, page.into_iter().chain(writes).chain([skip]).chain(answers), width - 2.0 * pad::IN);
    rows.end(&mut sheet, set, width, top);
    sheet
}
