//! What waits on a person: a permission, as a card in the conversation, and a question, above the box they type in.

use crate::{
    app::{Order, Shown},
    decision,
    sheet::{Look, Setter, Sheet, meta},
    store::Request,
    texts::{ALLOW_ONCE, ALWAYS_ALLOW, DENY, OPEN, SKIP, Text},
    theme::{Face, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
    tool,
    words::Words,
};
use api::{
    ThreadId,
    messages::{Decision, Tool},
    permissions::{self, Permission},
    questions::{Question, Skip, SkipParams},
    threads::Thread,
    windows::{Answer, Ask, CaptureKind, Consent, ConsentParams},
};
use egui::{Align2, Color32, CornerRadius, Key, Modifiers, Rect, Vec2, pos2, vec2};

const ALLOW_WHAT: Text = Text("Allow or deny: {}", "Autoriser ou refuser : {}");
const ANSWER_WHAT: Text = Text("Answer: {}", "Répondre : {}");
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

/// The call an agent waits to make, and the answers to it.
pub fn permission(set: &Setter, asked: &Permission, width: f32) -> Sheet {
    let title = decision::title(set.words, asked);
    let answers = Verdict::all(asked).map(|(name, look, order)| (set.words.say(name), look, order));
    card(set, (icon::TERMINAL, &title, &call(asked)), answers, width)
}

/// What a person can answer to a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Once,
    /// The same call is made without asking for the rest of the conversation.
    Always,
    Deny,
}

impl Verdict {
    /// What a key says while nothing is written. A command run as root is allowed on its card only, which shows all of
    /// it.
    pub fn typed(asked: &Permission, key: Key, held: Modifiers) -> Option<Self> {
        let verdict = match (key, held) {
            (Key::Enter, Modifiers::NONE) => Self::Once,
            (Key::Enter, Modifiers::SHIFT) => Self::Always,
            (Key::Escape, Modifiers::NONE) => Self::Deny,
            _ => return None,
        };
        (verdict == Self::Deny || !decision::is_root(asked)).then_some(verdict)
    }

    /// What there is to press. The core refuses to allow for good what runs as root.
    pub fn all(asked: &Permission) -> impl Iterator<Item = (Text, Look, Order)> {
        let all = [
            (Self::Once, ALLOW_ONCE, Look::Primary),
            (Self::Always, ALWAYS_ALLOW, Look::Outline),
            (Self::Deny, DENY, Look::Outline),
        ];
        let suits = |verdict| verdict != Self::Always || !decision::is_root(asked);
        let all = all.into_iter().filter(move |(verdict, ..)| suits(*verdict));
        all.map(|(verdict, name, look)| (name, look, verdict.on(asked)))
    }

    pub fn on(self, asked: &Permission) -> Order {
        let decision = if self == Self::Deny { Decision::Deny } else { Decision::Allow };
        let always = self == Self::Always;
        Order::tell::<permissions::Answer>(permissions::AnswerParams {
            request_id: asked.id,
            decision,
            always,
            scope: None,
        })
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
    let answers = looks(thread, asked).map(|(name, look, order)| (set.words.say(name), look, order));
    card(set, (icon::MONITOR, &title, &said), answers, width)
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
        Answer::Refuse => Text("Refused: {}", "Refusé : {}"),
        Answer::Expired => Text("Not answered in time: {}", "Délai de réponse dépassé : {}"),
    };
    Some(words.fill(said, &asked.process))
}

const ASKED_BY: Text = Text("Asked by {}", "Demandé par {}");
const CAPTURES: Text = Text("{} wants to capture {}", "{} veut capturer {}");
const WAITS: Text = Text("The capture waits until {}.", "La capture attend votre réponse jusqu'à {}.");

/// A card on which a person answers: its sign, its title and what it is about, then the answers from the right.
fn card<'a>(
    set: &Setter,
    (sign, title, about): (char, &str, &str),
    answers: impl IntoIterator<Item = (&'a str, Look, Order)>,
    width: f32,
) -> Sheet {
    let theme = set.theme;
    let about = set.text(about, Theme::text(Face::Mono, TEXT_META, theme.foreground), width - 48.0);
    let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, about.size().y + 116.0));
    let foot = ground.bottom() - 47.0;

    let mut sheet = Sheet::default();
    sheet.fill(ground, RADIUS_LG, theme.card, theme.border);
    let floor = CornerRadius { sw: RADIUS_LG, se: RADIUS_LG, ..CornerRadius::ZERO };
    let floor_rect = Rect::from_min_max(pos2(1.0, foot), ground.max - Vec2::splat(1.0));
    sheet.fill(floor_rect, floor, theme.hover.gamma_multiply(0.5), Color32::TRANSPARENT);
    let line = Rect::from_min_size(pos2(1.0, foot), vec2(width - 2.0, 1.0));
    sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);

    let tile = Rect::from_min_size(pos2(13.0, 8.0), Vec2::splat(26.0));
    sheet.fill(tile, RADIUS_SM, theme.live_soft, Color32::TRANSPARENT);
    sheet.mark(Align2::CENTER_CENTER, tile.center(), set.icon(sign, 15.0, theme.live));
    let state = meta(set, set.words.say(WAITING_APPROVAL), theme.muted);
    let dot = pos2(width - 13.0 - state.size().x - 9.0, 20.5);
    sheet.fill(Rect::from_center_size(dot, Vec2::splat(6.0)), 3, theme.live, Color32::TRANSPARENT);
    sheet.mark(Align2::RIGHT_CENTER, pos2(width - 13.0, 20.5), state);
    let title = set.line(title, Theme::text(Face::Title, TEXT_BODY, theme.foreground), dot.x - 60.0);
    sheet.text(pos2(47.0, 20.5 - title.size().y / 2.0), title);

    let well = Rect::from_min_max(pos2(13.0, 40.5), pos2(width - 13.0, foot - 12.0));
    sheet.fill(well, RADIUS_SM, theme.surface_2, theme.border);
    sheet.text(well.min + vec2(11.0, 8.0), about);

    let mut right = width - 13.0;
    for (name, look, order) in answers {
        right = sheet.button(set, right, foot + 24.0, name, look, order) - 8.0;
    }
    sheet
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
    top += 14.0;
    let below = top + title.size().y;
    sheet.text(pos2(38.0, top), title);
    top = below;
    for (number, option) in asked.options.iter().enumerate() {
        let on = picked.contains(&option.id);
        let label = set.line(&option.label, Theme::text(Face::Text, TEXT_BODY, theme.foreground), width - 80.0);
        let about = option
            .description
            .as_ref()
            .map(|about| set.text(about, Theme::text(Face::Text, TEXT_META, theme.subtle), width - 80.0));
        let height = 34.0 + about.as_ref().map_or(0.0, |about| about.size().y);
        let row = Rect::from_min_size(pos2(14.0, top + 6.0), vec2(width - 28.0, height));
        if on {
            sheet.fill(row, RADIUS_MD, theme.accent_soft, theme.accent_edge);
        }
        sheet.press(row, &option.label, Look::Bare, Order::Pick(option.id.clone()));
        // The key that chooses it.
        let key = Rect::from_center_size(pos2(34.0, row.top() + 17.0), Vec2::splat(22.0));
        let (ground, ink) = if on { (theme.accent, theme.accent_ink) } else { (theme.surface_2, theme.subtle) };
        sheet.fill(key, RADIUS_SM, ground, if on { theme.accent } else { theme.edge });
        let digit = set.line((number + 1).to_string(), Theme::text(Face::Title, TEXT_META, ink), f32::INFINITY);
        sheet.mark(Align2::CENTER_CENTER, key.center(), digit);
        sheet.mark(Align2::LEFT_CENTER, pos2(56.0, row.top() + 17.0), label);
        if let Some(about) = about {
            sheet.mark(Align2::LEFT_TOP, pos2(56.0, row.top() + 28.0), about);
        }
        top = row.bottom();
    }
    let skip = Order::tell::<Skip>(SkipParams { thread_id: asked.thread_id, question_id: asked.id });
    sheet.button(set, width - 14.0, top + 29.0, set.words.say(SKIP), Look::Outline, skip);
    let line = Rect::from_min_size(pos2(14.0, top + 60.0), vec2(width - 28.0, 1.0));
    sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{RequestId, Time, TurnId};

    #[test]
    fn a_key_answers_the_call_that_waits() {
        let asked = |tool: &str| Permission {
            id: RequestId::new(),
            thread_id: ThreadId::new(),
            turn_id: TurnId::new(),
            tool_name: tool.into(),
            input: serde_json::Value::Null,
            description: None,
            created_at: Time(0),
            folder: None,
        };
        let bash = asked("Bash");
        assert_eq!(Verdict::typed(&bash, Key::Enter, Modifiers::NONE), Some(Verdict::Once));
        assert_eq!(Verdict::typed(&bash, Key::Enter, Modifiers::SHIFT), Some(Verdict::Always));
        assert_eq!(Verdict::typed(&bash, Key::Escape, Modifiers::NONE), Some(Verdict::Deny));
        assert_eq!(Verdict::typed(&bash, Key::Enter, Modifiers::ALT), None);
        // Its card alone shows the whole of it.
        let root = asked("RootCommand");
        assert_eq!(Verdict::typed(&root, Key::Enter, Modifiers::NONE), None);
        assert_eq!(Verdict::typed(&root, Key::Escape, Modifiers::NONE), Some(Verdict::Deny));
        assert_eq!((Verdict::all(&bash).count(), Verdict::all(&root).count()), (3, 2));
    }
}
