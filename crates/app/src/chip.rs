//! What the next prompt runs on, each as a control of the row under the box: its sign, its value in words, and the card
//! it opens over the box.

use crate::{
    logo, menu, phone,
    sheet::{Look, Setter, press},
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_META, Theme, icon},
};
use egui::{
    Color32, Frame, Galley, Id, Popup, PopupCloseBehavior, Pos2, Rect, RectAlign, Response, SetOpenCommand, StrokeKind,
    Ui, pos2, text::LayoutJob, vec2,
};
use std::sync::Arc;

const TALL: f32 = 32.0;
const PAD: f32 = 10.0;
const SIGN: f32 = 14.0;
/// One under a finger: how tall it is, the air at its sides, and what is between its sign and its value.
const PILL: (f32, f32, f32) = (40.0, 8.0, 4.0);
const CHEVRON: f32 = 12.0;
/// Between the parts of one, and between two of them, where the words have room and where they lack it.
const GAP: f32 = 7.0;
const APART: [f32; 2] = [6.0, 2.0];
/// The least of a value that still says something.
const LEAST: f32 = 24.0;
/// From a control to the card it opens.
const OVER: f32 = 6.0;
/// A box this narrow has no room for what says that a chip opens.
const NARROW: f32 = 380.0;
/// And this one has room for the signs alone, one against the other.
const BARE: f32 = 280.0;

pub enum Sign<'a> {
    /// In an ink of its own, or in that of the words.
    Icon(char, Option<Color32>),
    Logo {
        provider: &'a str,
        name: &'a str,
    },
}

pub struct Chip<'a> {
    pub sign: Sign<'a>,
    /// What it sets, quieter than what it is set to.
    pub of: Option<&'a str>,
    pub value: &'a str,
    /// Its value where what it sets is not written.
    pub alone: &'a str,
    /// What goes with its value, the quietest of it: the others give up their words before it is cut.
    pub with: Option<&'a str>,
    /// Its sign is not enough: its value is written however narrow the row is.
    pub holds: bool,
    pub ink: Color32,
    /// Its name and its value, for who cannot see it.
    pub name: String,
    pub hint: String,
    /// Whether it opens a card. One that does not acts by itself.
    pub card: bool,
}

/// How much of the row is written, from all of it to what a narrow window keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Room {
    All,
    /// Not what a chip sets, and that it opens only for the one whose value is always read.
    Snug,
    /// Only that value: the others are their sign.
    Tight,
}

impl Room {
    fn opens(self, chip: &Chip, narrow: bool) -> bool {
        chip.card && !narrow && (self != Self::Snug || chip.holds)
    }

    fn apart(self, narrow: bool, pad: f32) -> f32 {
        if pad < PAD {
            0.0
        } else if narrow || matches!(self, Self::Snug) {
            APART[1]
        } else {
            APART[0]
        }
    }
}

impl Chip<'_> {
    fn said(&self, set: &Setter, room: Room, most: f32) -> Option<Arc<Galley>> {
        let mut job = LayoutJob::default();
        let medium = |ink| Theme::text(Face::Medium, TEXT_META, ink);
        match (room, self.of) {
            (Room::All, Some(of)) => {
                job.append(of, 0.0, medium(set.theme.subtle));
                job.append(self.value, 4.0, medium(set.theme.foreground));
            }
            (Room::All, None) => job.append(self.value, 0.0, medium(Color32::PLACEHOLDER)),
            (Room::Tight, _) if !self.holds => return None,
            // The value of what is not named any more stays the strongest.
            (_, Some(_)) => job.append(self.alone, 0.0, medium(set.theme.foreground)),
            _ => job.append(self.alone, 0.0, medium(Color32::PLACEHOLDER)),
        }
        if let Some(with) = self.with {
            let quiet = Theme::text(Face::Text, TEXT_META, set.theme.subtle);
            job.append(&format!("\u{b7} {with}"), 5.0, quiet);
        }
        job.wrap.max_width = most;
        job.wrap.max_rows = 1;
        Some(set.job(job))
    }

    fn draw(&self, ui: &Ui, set: &Setter, at: Pos2, (said, opens, pad): (Option<Arc<Galley>>, bool, f32)) -> Response {
        let is_pill = phone::is_on(ui.ctx());
        let (tall, gap) = if is_pill { (PILL.0, PILL.2) } else { (TALL, GAP) };
        let wide = width(said.as_ref(), opens, pad) - if said.is_some() { GAP - gap } else { 0.0 };
        let place = Rect::from_min_size(at - vec2(0.0, tall / 2.0), vec2(wide, tall));
        if is_pill {
            let ground = set.theme.foreground.gamma_multiply(0.04);
            let line = Theme::hairline(set.theme.border);
            ui.painter().rect(place, tall / 2.0, ground, line, StrokeKind::Inside);
        }
        let id = known(&self.name[..self.name.find(':').unwrap_or(0)]);
        let pressed = press(ui, id, place, &self.name, Look::Drawn, set.theme);
        let is_lit = pressed.hovered() || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&pressed));
        let lit = crate::motion::light(ui.ctx(), id, is_lit);
        if lit > 0.0 {
            let radius = if is_pill { tall / 2.0 } else { f32::from(RADIUS_MD) };
            ui.painter().rect_filled(place, radius, set.theme.hover.gamma_multiply(lit));
        }
        let ink = self.ink.lerp_to_gamma(set.theme.foreground, lit);
        let center = pos2(place.left() + pad + SIGN / 2.0, at.y);
        match self.sign {
            Sign::Icon(sign, own) => {
                let ink = own.unwrap_or(ink);
                let sign = set.icon(sign, SIGN, ink);
                ui.painter().galley(center - sign.size() / 2.0, sign, ink);
            }
            Sign::Logo { provider, name } => logo::show(ui, set, provider, name, center, SIGN),
        }
        if let Some(said) = said {
            let corner = pos2(place.left() + pad + SIGN + gap, at.y - said.size().y / 2.0);
            ui.painter().galley(corner, said, ink);
        }
        if opens {
            let chevron = set.icon(icon::CHEVRON_DOWN, CHEVRON, ink.gamma_multiply(0.6));
            ui.painter().galley(
                pos2(place.right() - pad - CHEVRON, at.y - chevron.size().y / 2.0),
                chevron,
                Color32::PLACEHOLDER,
            );
        }
        if Popup::is_any_open(ui.ctx()) { pressed } else { pressed.on_hover_text(&self.hint) }
    }
}

fn width(said: Option<&Arc<Galley>>, opens: bool, pad: f32) -> f32 {
    pad * 2.0 + SIGN + said.map_or(0.0, |said| GAP + said.size().x) + if opens { GAP + CHEVRON } else { 0.0 }
}

/// How far a sign stands from the side of what is pressed, in a box this wide.
pub fn pad(whole: f32) -> f32 {
    if whole <= BARE { 5.0 } else { PAD }
}

/// The least room of a model, an effort and a permission in a box this wide: the last two are only their sign, and the
/// first keeps some letters.
pub fn least(whole: f32) -> f32 {
    let narrow = whole <= NARROW;
    let sign = pad(whole) * 2.0 + SIGN + if narrow { 0.0 } else { GAP + CHEVRON };
    3.0 * sign + 2.0 * Room::Tight.apart(narrow, pad(whole)) + GAP + 1.5 * LEAST
}

/// Draws them from a point on, in a box this wide, with the most words the room allows. The first gives up the end of
/// its value last.
pub fn row(ui: &Ui, set: &Setter, chips: &[Chip], mut at: Pos2, (room, whole): (f32, f32)) -> Vec<Response> {
    if phone::is_on(ui.ctx()) {
        return pills(ui, set, chips, at, room);
    }
    let (mut narrow, pad) = (whole <= NARROW, pad(whole));
    let lay = |written| -> Vec<_> { chips.iter().map(|chip| chip.said(set, written, f32::INFINITY)).collect() };
    let wide = |said: &[Option<Arc<Galley>>], written: Room, narrow| {
        let apart = written.apart(narrow, pad);
        let each = chips.iter().zip(said);
        each.map(|(chip, said)| width(said.as_ref(), written.opens(chip, narrow), pad) + apart).sum::<f32>() - apart
    };
    let mut written = Room::All;
    let mut said = lay(written);
    for less in [Room::Snug, Room::Tight] {
        if wide(&said, written, narrow) > room {
            (written, said) = (less, lay(less));
        }
    }
    // The signs come closer before the first one gives up its value.
    narrow |= wide(&said, written, narrow) > room;
    let over = wide(&said, written, narrow) - room;
    if let (Some(first), Some(Some(whole))) = (chips.first(), said.first().cloned())
        && over > 0.0
    {
        let left = whole.size().x - over;
        said[0] = first.said(set, Room::Tight, left.max(LEAST)).filter(|_| left >= LEAST);
    }
    let draw = |(chip, said): (&Chip, _)| {
        let pressed = chip.draw(ui, set, at, (said, written.opens(chip, narrow), pad));
        at.x = pressed.rect.right() + written.apart(narrow, pad);
        pressed
    };
    chips.iter().zip(said).map(draw).collect()
}

/// The same for a finger: each is a pill that says its value, and the first gives up the end of its own.
fn pills(ui: &Ui, set: &Setter, chips: &[Chip], mut at: Pos2, room: f32) -> Vec<Response> {
    let mut said: Vec<_> = chips.iter().map(|chip| chip.said(set, Room::Snug, f32::INFINITY)).collect();
    let least = PILL.1 * 2.0 + SIGN + PILL.2;
    let words = |said: &Option<Arc<Galley>>| said.as_ref().map_or(0.0, |said| said.size().x);
    let wide = said.iter().map(|said| least + words(said) + APART[0]).sum::<f32>() - APART[0];
    if let (Some(first), Some(own)) = (chips.first(), said.first().map(words))
        && wide > room
    {
        said[0] = first.said(set, Room::Snug, (own - (wide - room)).max(LEAST));
    }
    let draw = |(chip, said): (&Chip, _)| {
        let pressed = chip.draw(ui, set, at, (said, false, PILL.1));
        at.x = pressed.rect.right() + APART[0];
        pressed
    };
    chips.iter().zip(said).map(draw).collect()
}

/// The control that sets this.
fn known(what: &str) -> Id {
    Id::unique(("chip", what))
}

/// Opens the card of the control that sets this, as a press would.
pub fn open(ctx: &egui::Context, what: &str) {
    Popup::open_id(ctx, known(what).with("popup"));
}

/// The card a control opens, right over it however tall the box is. On a phone it is a sheet of that name, if it has
/// one, and the margin is that at its sides. Says whether it is open.
pub fn card(
    ui: &Ui,
    button: &Response,
    name: &str,
    margin: impl Into<egui::Margin>,
    inside: impl FnOnce(&mut Ui),
) -> bool {
    over(ui, Popup::menu(button), (RectAlign::TOP_START, name), margin, inside)
}

/// The same for one that may be open before the press: that one leaves it open. It ends where its button ends.
pub fn stays(ui: &Ui, button: &Response, margin: impl Into<egui::Margin>, inside: impl FnOnce(&mut Ui)) -> bool {
    let popup = Popup::menu(button).open_memory(button.clicked().then_some(SetOpenCommand::Bool(true)));
    over(ui, popup, (RectAlign::TOP_END, ""), margin, inside)
}

fn over(
    ui: &Ui,
    popup: Popup<'_>,
    (align, name): (RectAlign, &str),
    margin: impl Into<egui::Margin>,
    inside: impl FnOnce(&mut Ui),
) -> bool {
    let margin = margin.into();
    let popup = popup
        .align(align)
        .gap(OVER)
        .frame(Frame::popup(ui.style()).corner_radius(RADIUS_LG).inner_margin(margin))
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    menu::within(popup, margin.left, |ui| {
        if phone::is_on(ui.ctx()) && !name.is_empty() {
            menu::named(ui, name, Theme::of(ui.ctx()).foreground);
        }
        inside(ui);
    })
}
