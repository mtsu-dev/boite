//! What waits on a person: a permission, as a card in the conversation, and a question, above the box they type in.

pub mod answers;
pub mod decision;
mod permission;
pub mod pill;
mod plan;

pub use permission::{Verdict, command, permission};

use crate::{
    app::{Order, Shown},
    sheet::{Act, Look, Setter, Sheet, meta},
    store::Request,
    texts::{OPEN, SKIP, Text},
    theme::{Face, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
    tool,
    words::Words,
};
use api::{
    ThreadId,
    messages::Tool,
    permissions::Permission,
    questions::{OpenPage, Question, Skip, SkipParams},
    threads::Thread,
    windows::{Answer, Ask, CaptureKind, Consent, ConsentParams},
};
use egui::{Align2, Color32, CornerRadius, Id, Rect, Vec2, pos2, vec2};
use permission::Choice;

const ALLOW_WHAT: Text = Text("Allow or deny: {}", "Autoriser ou refuser : {}");
const ANSWER_WHAT: Text = Text("Answer: {}", "Répondre : {}");
/// The room of the buttons at the foot of a card.
const FOOT: f32 = 47.0;
const OPEN_PAGE: Text = Text("Open the page", "Ouvrir la page");
const WAITING_APPROVAL: Text = Text("Waiting for approval", "En attente d'approbation");

/// The call an agent waits to make, in a line.
pub fn call(asked: &Permission) -> String {
    tool::title(&Tool { name: asked.tool_name.clone(), input: asked.input.clone(), ..Tool::default() })
}

/// What a person is asked, in a line.
pub fn about(words: &Words, asked: &Request) -> String {
    match asked {
        Request::Question(asked) => words.fill(ANSWER_WHAT, &asked.text),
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
    let mut sheet = card(set, (icon::MONITOR, &title), None, &well(set, &said, width - 26.0), width);
    let choices = looks(thread, asked).map(|(name, look, order)| Choice::plain(set.words.say(name), look, order));
    answers(set, &mut sheet, width, choices);
    sheet.about(Id::unique(asked.request_id));
    sheet
}

/// What a person can answer to an agent that wants to look at a program.
pub fn looks(thread_id: ThreadId, asked: &Ask) -> [(Text, Look, Order); 3] {
    let answer = |answer| Order::tell::<Consent>(ConsentParams { thread_id, request_id: asked.request_id, answer });
    [
        (Text("Allow once", "Autoriser une fois"), Look::Primary, answer(Answer::Once)),
        (Text("Always for this project", "Toujours pour ce projet"), Look::Outline, answer(Answer::Always)),
        (Text("Refuse", "Refuser"), Look::Outline, answer(Answer::Refuse)),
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
    let about = set.text(about, Theme::text(Face::Mono, TEXT_META, set.theme.foreground), width - 22.0);
    let mut sheet = Sheet::default();
    let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, about.size().y + 16.5));
    sheet.fill(ground, RADIUS_SM, set.theme.code, set.theme.border);
    sheet.text(pos2(11.0, 8.0), about);
    sheet
}

/// A card on which a person answers: its sign and its title, what is behind its `i`, what it is about, and the foot
/// where the [`answers`] go.
fn card(set: &Setter, (sign, title): (char, &str), raw: Option<String>, body: &Sheet, width: f32) -> Sheet {
    let theme = set.theme;
    let foot = 40.5 + body.size.y + 12.0;
    let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, foot + FOOT));

    let mut sheet = Sheet::default();
    sheet.shape(theme.rest(ground, RADIUS_LG.into()));
    let paper = if theme.dark { theme.card } else { theme.surface_2 };
    sheet.fill(ground, RADIUS_LG, paper, theme.edge);
    let floor = CornerRadius { sw: RADIUS_LG, se: RADIUS_LG, ..CornerRadius::ZERO };
    let floor_rect = Rect::from_min_max(pos2(1.0, foot), ground.max - Vec2::splat(1.0));
    sheet.fill(floor_rect, floor, theme.hover.gamma_multiply(0.5), Color32::TRANSPARENT);
    let line = Rect::from_min_size(pos2(1.0, foot), vec2(width - 2.0, 1.0));
    sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);

    let tile = Rect::from_min_size(pos2(13.0, 8.0), Vec2::splat(26.0));
    sheet.fill(tile, RADIUS_SM, theme.live_soft, Color32::TRANSPARENT);
    sheet.mark(Align2::CENTER_CENTER, tile.center(), set.icon(sign, 15.0, theme.live));
    let mut right = width - 13.0;
    if let Some(raw) = raw {
        sheet.tool(set, pos2(right - 11.0, 20.5), icon::INFO, raw, Act::Tells);
        right -= 32.0;
    }
    let state = meta(set, set.words.say(WAITING_APPROVAL), theme.muted);
    let dot = pos2(right - state.size().x - 9.0, 20.5);
    sheet.fill(Rect::from_center_size(dot, Vec2::splat(6.0)), 3, theme.live, Color32::TRANSPARENT);
    sheet.mark(Align2::RIGHT_CENTER, pos2(right, 20.5), state);
    let title = set.line(title, Theme::text(Face::Title, TEXT_BODY, theme.foreground), dot.x - 60.0);
    sheet.text(pos2(47.0, 20.5 - title.size().y / 2.0), title);
    sheet.place(body, vec2(13.0, 40.5));
    sheet.size = ground.size();
    sheet
}

/// The buttons in the foot of a card, from the right.
fn answers(set: &Setter, sheet: &mut Sheet, width: f32, choices: impl IntoIterator<Item = Choice>) {
    let (mut right, middle) = (width - 13.0, sheet.size.y - FOOT + 24.0);
    for Choice { name, whole, hint, look, order } in choices {
        right = sheet.answer(set, right, middle, (&name, &whole, &hint), look, order) - 8.0;
    }
}

/// The question at the top of the box, with what can be picked. `picked` are the options chosen so far.
/// One of a subagent is `of` it.
pub fn question(set: &Setter, asked: &Question, of: Option<&Thread>, picked: &[String], width: f32) -> Sheet {
    let theme = set.theme;
    let title = set.text(&asked.text, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), width - 80.0);
    let mut sheet = Sheet::default();
    let mut top = 0.0;
    if let Some(of) = of {
        top = 26.0;
        sheet.mark(Align2::CENTER_CENTER, pos2(22.0, 20.0), set.icon(icon::BOT, 14.0, theme.muted));
        let by = Theme::text(Face::Text, TEXT_META, theme.muted);
        let by = set.line(set.words.fill(ASKED_BY, &of.title), by, width - 160.0);
        sheet.text(pos2(38.0, 20.0 - by.size().y / 2.0), by);
        sheet.button(set, width - 8.0, 20.0, set.words.say(OPEN), Look::Bare, Order::Show(Shown::Thread(of.id)));
    }
    let dot = Rect::from_center_size(pos2(22.0, top + 26.0), Vec2::splat(6.0));
    sheet.fill(dot, 3, theme.live, Color32::TRANSPARENT);
    top += 12.0;
    let below = top + title.size().y;
    sheet.text(pos2(38.0, top), title);
    top = below + 10.0;
    for (number, option) in asked.options.iter().enumerate() {
        let on = picked.contains(&option.id);
        let label = set.line(&option.label, Theme::text(Face::Title, TEXT_BODY, theme.foreground), width - 80.0);
        let about = option
            .description
            .as_ref()
            .map(|about| set.text(about, Theme::text(Face::Text, TEXT_META, theme.subtle), width - 80.0));
        let height = 37.0 + about.as_ref().map_or(0.0, |about| about.size().y);
        let row = Rect::from_min_size(pos2(14.0, top + 2.0), vec2(width - 28.0, height));
        if on {
            sheet.fill(row, RADIUS_MD, theme.accent_soft, theme.accent_edge);
        }
        let look = if on { Look::Drawn } else { Look::Bare };
        sheet.press(row, &option.label, look, Order::Pick(option.id.clone()));
        // The key that chooses it, and a tick once it did.
        let key = Rect::from_center_size(pos2(34.0, row.center().y), Vec2::splat(22.0));
        let (ground, ink) = if on { (theme.accent, theme.accent_ink) } else { (theme.surface_2, theme.subtle) };
        sheet.fill(key, RADIUS_SM, ground, if on { theme.accent } else { theme.edge });
        let digit = || set.line((number + 1).to_string(), Theme::text(Face::Title, TEXT_META, ink), f32::INFINITY);
        sheet.mark(Align2::CENTER_CENTER, key.center(), if on { set.icon(icon::CHECK, 13.0, ink) } else { digit() });
        sheet.mark(Align2::LEFT_CENTER, pos2(55.0, row.top() + 18.0), label);
        if let Some(about) = about {
            sheet.mark(Align2::LEFT_TOP, pos2(55.0, row.top() + 29.0), about);
        }
        top = row.bottom();
    }
    let this = SkipParams { thread_id: asked.thread_id, question_id: asked.id };
    let skip = Order::tell::<Skip>(this);
    let left = sheet.button(set, width - 14.0, top + 24.0, set.words.say(SKIP), Look::Outline, skip);
    // What the person has to do there comes before their answer.
    if let Some(page) = &asked.open {
        let show = Order::tell::<OpenPage>(this);
        sheet.button(set, left - 8.0, top + 24.0, set.words.say(OPEN_PAGE), Look::Outline, show);
        sheet.hint(&page.url);
    }
    let line = Rect::from_min_size(pos2(14.0, top + 55.0), vec2(width - 28.0, 1.0));
    sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);
    sheet.about(Id::unique(asked.id));
    sheet
}
