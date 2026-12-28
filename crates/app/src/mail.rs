//! What other conversations wrote to this one, as the core gave it to its agent. Each that wrote has a card on the side
//! of what was received, with the last of what it said, and opens where it wrote from.

mod letter;

pub use letter::{has, is, page};

use crate::{
    app::{Order, Shown},
    panel::{Surface, Wish},
    sheet::{Look, Setter, Sheet, Sign, meta},
    store::Store,
    texts::{OTHER_ONE, RECEIVED, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::ThreadId;
use egui::{
    Align2, Color32, CornerRadius, Galley, Pos2, Rect, Shape, Stroke,
    epaint::text::{LayoutJob, TextWrapping},
    pos2, vec2,
};
use letter::{Letter, Tie, letters};
use std::sync::Arc;

const WOKEN: Text = Text("Agent coordination", "Coordination entre agents");
const RECEIVED_MANY: Text = Text("{} messages received from", "{} messages reçus de");
const MORE: Text = Text("+{} more", "+{} autres");
const WIDE: f32 = 560.0;
const GAP: f32 = 6.0;
/// Past so many writers, the rest is one line that opens all of them.
const MOST: usize = 4;
/// Before the words of a card, and after them.
const HEAD: f32 = 43.0;
const TAIL: f32 = 44.0;
/// The middle of the line that says who wrote, and the top of what they say.
const LINE: f32 = 18.0;
const UNDER: f32 = 30.0;

/// All that one conversation wrote at once.
struct Mail {
    last: Letter,
    count: usize,
}

fn mail(text: &str) -> Vec<Mail> {
    let mut all: Vec<Mail> = Vec::new();
    for letter in letters(text) {
        let is_same = |mail: &&mut Mail| mail.last.address == letter.address && mail.last.name == letter.name;
        match all.iter_mut().find(is_same) {
            Some(mail) => (mail.last, mail.count) = (letter, mail.count + 1),
            None => all.push(Mail { last: letter, count: 1 }),
        }
    }
    all
}

/// The cards of a text that is letters. Those that cannot be read are a line that says that some came.
pub fn cards(set: &Setter, store: &Store, to: ThreadId, text: &str, width: f32) -> Sheet {
    let (mut sheet, all) = (Sheet::default(), mail(text));
    for mail in all.iter().take(MOST) {
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        let card = card(set, store, to, mail, width.min(WIDE));
        sheet.place(&card, vec2(width - card.size.x, top));
    }
    let more = all.len().saturating_sub(MOST);
    if more > 0 || all.is_empty() {
        let said = if more > 0 { set.words.fill(MORE, more) } else { set.words.say(WOKEN).into() };
        let line = meta(set, &*said, set.theme.muted);
        let top = if sheet.size.y > 0.0 { sheet.size.y + GAP } else { 0.0 };
        let size = line.size() + vec2(20.0, 8.0);
        let place = Rect::from_min_size(pos2(width - size.x, top), size);
        sheet.press(place, said, Look::Bare, messages());
        sheet.mark(Align2::CENTER_CENTER, place.center(), line);
        sheet.size = vec2(width, place.bottom());
    }
    sheet
}

/// The page of all that was written with others.
const fn messages() -> Order {
    Order::Panel(Wish::Show(Surface::Messages))
}

/// Who a letter is from, as far as this window knows them.
struct Writer {
    sign: Option<Sign>,
    tie: Option<Tie>,
    lives: String,
    opens: Order,
}

fn writer(store: &Store, to: ThreadId, letter: &Letter) -> Writer {
    let id = letter.thread();
    let thread = id.and_then(|id| store.thread(id));
    let mochi = store.mochis.iter().find(|mochi| mochi.thread.is_some() && mochi.thread == id);
    let own = thread.is_some_and(|thread| thread.parent_thread_id == Some(to));
    let council = thread.is_some_and(|thread| thread.council_id.is_some());
    let tie = match letter.tie {
        Some(Tie::Child) | None if council => Some(Tie::Council),
        None if own => Some(Tie::Child),
        tie => tie,
    };
    let provider = thread.map(|thread| &*thread.provider_id).or(letter.provider.as_deref());
    let sign = match mochi {
        Some(mochi) => Some(Sign::Mochi(mochi.portrait.clone())),
        None if tie == Some(Tie::Resident) => None,
        None => provider.map(|provider| Sign::Agent(provider.into(), store.agent(provider).into())),
    };
    let project = thread.and_then(|thread| Some(store.project(thread.project_id?)?.name.clone()));
    // A mochi lives nowhere a person would look for it.
    let project = project.or_else(|| letter.project.clone()).filter(|_| tie != Some(Tie::Resident));
    let lives = project.into_iter().chain(letter.machine.clone()).collect::<Vec<_>>().join(" \u{b7} ");
    let opens = id.filter(|_| thread.is_some()).map_or_else(messages, |id| Order::Show(Shown::Thread(id)));
    Writer { sign, tie, lives, opens }
}

/// Whether a conversation is called by the first words of the letter, which are then read once.
fn repeats(letter: &Letter) -> bool {
    let plain = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let whole = plain(&letter.name);
    let name = whole.trim_end_matches(['.', '\u{2026}']).trim_end();
    // Only a name that was cut ends within a word.
    let goes_on = |after: &str| name.len() < whole.len() || !after.starts_with(char::is_alphanumeric);
    name.chars().count() >= 12 && plain(&letter.text).strip_prefix(name).is_some_and(goes_on)
}

/// Who wrote, what they are to who reads and where they work, and the first two lines of what they say.
fn card(set: &Setter, store: &Store, to: ThreadId, mail: &Mail, width: f32) -> Sheet {
    let (theme, letter) = (set.theme, &mail.last);
    let Writer { sign, tie, lives, opens } = writer(store, to, letter);
    let room = width - HEAD - TAIL;
    let from = if mail.count > 1 { set.words.fill(RECEIVED_MANY, mail.count) } else { set.words.say(RECEIVED).into() };
    let name = named(letter, set);
    let is_mochi = tie == Some(Tie::Resident);
    let mut line = Line { sheet: Sheet::default(), end: 0.0, room };
    line.sheet.shape(arrow(pos2(0.0, LINE - 6.5), received(theme)));
    line.end = 18.0;
    line.add(set.line(&*from, Theme::text(Face::Title, TEXT_META, received(theme)), room));
    if !(repeats(letter) && (tie.is_some() || !lives.is_empty())) {
        let kept = tie.map_or(0.0, |_| 60.0) + if lives.is_empty() { 0.0 } else { 50.0 };
        let ink = Theme::text(Face::Title, TEXT_META, theme.foreground);
        line.add(set.line(name, ink, (room - line.end - 6.0 - kept).max(60.0)));
    }
    if let Some(contact) = &letter.contact {
        line.tag(meta(set, contact, theme.muted), theme.active);
    }
    if let Some(tie) = tie {
        let (ink, ground) = if is_mochi {
            (theme.resident(), theme.resident().gamma_multiply(0.14))
        } else {
            (theme.muted, theme.active)
        };
        line.tag(meta(set, set.words.say(tie.says()), ink), ground);
    }
    if !lives.is_empty() && room - line.end > 40.0 {
        line.add(set.line(lives, Theme::text(Face::Text, TEXT_META, theme.muted), room - line.end - 6.0));
    }
    let said = preview(set, &letter.text, room);

    let size = vec2(said.size().x.max(line.end) + HEAD + TAIL, UNDER + said.size().y + 10.0);
    let place = Rect::from_min_size(Pos2::ZERO, size);
    let mut sheet = Sheet::default();
    let edge = if is_mochi { theme.resident().gamma_multiply(0.45) } else { theme.accent.gamma_multiply(0.55) };
    sheet.fill(place, CornerRadius { se: 6, ..CornerRadius::same(RADIUS_LG) }, theme.said, edge);
    sheet.press(place, format!("{from} {name}"), Look::Bare, opens);
    let at = pos2(22.0, size.y / 2.0);
    match sign {
        Some(sign) => sheet.sign(at, sign),
        None => sheet.mark(Align2::CENTER_CENTER, at, set.icon(icon::BOT, 18.0, theme.muted)),
    }
    sheet.place(&line.sheet, vec2(HEAD, 0.0));
    sheet.mark(Align2::LEFT_TOP, pos2(HEAD, UNDER), said);
    let chevron = set.icon(icon::CHEVRON_RIGHT, 14.0, theme.muted);
    sheet.mark(Align2::CENTER_CENTER, pos2(size.x - 18.0, size.y / 2.0), chevron);
    sheet.size = size;
    sheet
}

fn named<'a>(letter: &'a Letter, set: &Setter) -> &'a str {
    if letter.name.is_empty() { set.words.say(OTHER_ONE) } else { &letter.name }
}

/// What was last said, in full ink, two lines at most.
fn preview(set: &Setter, text: &str, room: f32) -> Arc<Galley> {
    let mut said = String::new();
    // No more of a long letter is read than two lines can show.
    for word in text.split_whitespace().take(200) {
        said.extend((!said.is_empty()).then_some(' '));
        said.push_str(word);
    }
    let mut format = Theme::text(Face::Text, TEXT_BODY, set.theme.foreground);
    format.line_height = Some(TEXT_BODY * 1.45);
    let mut said = LayoutJob::single_section(said, format);
    said.wrap = TextWrapping { max_rows: 2, ..TextWrapping::wrap_at_width(room) };
    set.job(said)
}

/// The accent turned toward the ink, so that it reads on the tint that is under it.
fn received(theme: &Theme) -> Color32 {
    theme.foreground.lerp_to_gamma(theme.accent, 0.45)
}

/// What comes in, down and to the left, 13 points wide.
fn arrow(at: Pos2, ink: Color32) -> Shape {
    let on = |points: &[(f32, f32)]| {
        let points = points.iter().map(|(x, y)| at + vec2(*x, *y) * (13.0 / 24.0)).collect();
        Shape::line(points, Stroke::new(1.2, ink))
    };
    let stem = [(20.0, 4.0), (20.0, 11.0), (19.5, 13.0), (18.0, 14.5), (16.0, 15.0), (4.0, 15.0)];
    Shape::Vec(vec![on(&[(9.0, 10.0), (4.0, 15.0), (9.0, 20.0)]), on(&stem)])
}

/// The line that says who wrote, from the left.
struct Line {
    sheet: Sheet,
    end: f32,
    room: f32,
}

impl Line {
    fn add(&mut self, said: Arc<Galley>) {
        let left = if self.end > 18.0 { self.end + 6.0 } else { self.end };
        self.end = left + said.size().x;
        self.sheet.mark(Align2::LEFT_CENTER, pos2(left, LINE), said);
    }

    /// One that has no room left is not said by half.
    fn tag(&mut self, said: Arc<Galley>, ground: Color32) {
        let chip = Rect::from_min_size(pos2(self.end + 6.0, LINE - 9.0), vec2(said.size().x + 12.0, 18.0));
        if chip.right() <= self.room {
            self.sheet.fill(chip, 9, ground, Color32::TRANSPARENT);
            self.sheet.mark(Align2::CENTER_CENTER, chip.center(), said);
            self.end = chip.right();
        }
    }
}
