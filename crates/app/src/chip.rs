//! What the next prompt runs on, each as a control of the row under the box: its sign, its value in words, and the card
//! it opens over the box.

use crate::{
    logo,
    sheet::{Look, Setter, press},
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_META, Theme, icon},
};
use egui::{
    Color32, Frame, Galley, Id, Popup, PopupCloseBehavior, Pos2, Rect, RectAlign, Response, Ui, pos2, text::LayoutJob,
    vec2,
};
use std::sync::Arc;

const TALL: f32 = 32.0;
const PAD: f32 = 10.0;
const SIGN: f32 = 15.0;
const CHEVRON: f32 = 12.0;
/// Between the parts of one, and between two of them.
const GAP: f32 = 7.0;
const APART: f32 = 6.0;

pub enum Sign<'a> {
    Icon(char, Color32),
    Logo { provider: &'a str, name: &'a str },
}

pub struct Chip<'a> {
    pub sign: Sign<'a>,
    /// What it sets, quieter than what it is set to.
    pub of: Option<&'a str>,
    pub value: &'a str,
    /// Its value where what it sets is not written, or nothing when its sign is enough there.
    pub alone: Option<&'a str>,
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
    /// Neither what a chip sets nor that it opens.
    Snug,
    /// Only the values that are always read.
    Tight,
}

impl Chip<'_> {
    fn said(&self, set: &Setter, room: Room, most: f32) -> Option<Arc<Galley>> {
        let mut job = LayoutJob::default();
        let medium = |ink| Theme::text(Face::Medium, TEXT_META, ink);
        match (self.of.filter(|_| room == Room::All), self.alone) {
            (Some(of), _) => {
                job.append(of, 0.0, medium(set.theme.subtle));
                job.append(self.value, 4.0, medium(set.theme.foreground));
            }
            (None, None) if room == Room::Tight => return None,
            (None, Some(alone)) if room != Room::All => job.append(alone, 0.0, medium(self.ink)),
            (None, _) => job.append(self.value, 0.0, medium(self.ink)),
        }
        job.wrap.max_width = most;
        job.wrap.max_rows = 1;
        Some(set.job(job))
    }

    fn draw(&self, ui: &Ui, set: &Setter, at: Pos2, (said, opens): (Option<Arc<Galley>>, bool)) -> Response {
        let opens = opens && self.card;
        let place = Rect::from_min_size(at - vec2(0.0, TALL / 2.0), vec2(width(said.as_ref(), opens), TALL));
        let id = known(&self.name[..self.name.find(':').unwrap_or(0)]);
        let pressed = press(ui, id, place, &self.name, Look::Drawn, set.theme);
        if pressed.hovered() || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&pressed)) {
            ui.painter().rect_filled(place, RADIUS_MD, set.theme.hover);
        }
        let center = pos2(place.left() + PAD + SIGN / 2.0, at.y);
        match self.sign {
            Sign::Icon(sign, ink) => {
                let sign = set.icon(sign, SIGN, ink);
                ui.painter().galley(center - sign.size() / 2.0, sign, ink);
            }
            Sign::Logo { provider, name } => logo::show(ui, set, provider, name, center, SIGN),
        }
        if let Some(said) = said {
            let corner = pos2(place.left() + PAD + SIGN + GAP, at.y - said.size().y / 2.0);
            ui.painter().galley(corner, said, self.ink);
        }
        if opens {
            let chevron = set.icon(icon::CHEVRON_DOWN, CHEVRON, set.theme.suggestion);
            ui.painter().galley(
                pos2(place.right() - PAD - CHEVRON, at.y - chevron.size().y / 2.0),
                chevron,
                Color32::PLACEHOLDER,
            );
        }
        if Popup::is_any_open(ui.ctx()) { pressed } else { pressed.on_hover_text(&self.hint) }
    }
}

fn width(said: Option<&Arc<Galley>>, opens: bool) -> f32 {
    PAD * 2.0 + SIGN + said.map_or(0.0, |said| GAP + said.size().x) + if opens { GAP + CHEVRON } else { 0.0 }
}

/// Draws them from a point on, with the most words the room allows. The first gives up the end of its value last.
pub fn row(ui: &Ui, set: &Setter, chips: &[Chip], mut at: Pos2, room: f32) -> Vec<Response> {
    let lay = |room| -> Vec<_> { chips.iter().map(|chip| chip.said(set, room, f32::INFINITY)).collect() };
    let wide = |said: &[Option<Arc<Galley>>], opens| {
        let each = chips.iter().zip(said).map(|(chip, said)| width(said.as_ref(), opens && chip.card) + APART);
        each.sum::<f32>() - APART
    };
    let mut opens = true;
    let mut said = lay(Room::All);
    for (written, chevrons) in [(Room::Snug, false), (Room::Tight, false)] {
        if wide(&said, opens) > room {
            (said, opens) = (lay(written), chevrons);
        }
    }
    let over = wide(&said, opens) - room;
    if let (Some(first), Some(Some(whole))) = (chips.first(), said.first().cloned())
        && over > 0.0
    {
        said[0] = first.said(set, Room::Tight, (whole.size().x - over).max(24.0));
    }
    let draw = |(chip, said): (&Chip, _)| {
        let pressed = chip.draw(ui, set, at, (said, opens));
        at.x = pressed.rect.right() + APART;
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

/// The card a control opens, over the box whose top this is. Says whether it is open.
pub fn card(
    ui: &Ui,
    button: &Response,
    top: f32,
    margin: impl Into<egui::Margin>,
    inside: impl FnOnce(&mut Ui),
) -> bool {
    Popup::menu(button)
        .at_position(pos2(button.rect.left(), top - 7.0))
        .align(RectAlign::TOP_START)
        .gap(0.0)
        .frame(Frame::popup(ui.style()).corner_radius(RADIUS_LG).inner_margin(margin))
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(inside)
        .is_some()
}
