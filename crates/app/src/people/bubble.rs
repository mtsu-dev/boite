//! One message, as it was written: who wrote it, what it says, and how far it is. It is text, whoever sent it: nothing
//! in it is a link or a picture.

use super::heard::{Row, Stands};
use crate::{
    sheet::{Look, Setter, press},
    texts::{ANSWER, PRIVATE, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::contacts::Chat;
use egui::{Color32, Galley, Id, Label, Rect, Sense, Ui, UiBuilder, WidgetInfo, accesskit::Role, pos2, vec2};
use std::sync::Arc;

const PRIVATE_TIP: Text = Text("Only the two of you can read this message.", "Seuls vous deux pouvez lire ce message.");
const CALLED: Text = Text("@Operator", "@Standardiste");
const REPLY_TIP: Text = Text("Reply to {}'s Operator", "Répondre à la Standardiste de {}");
const FULL: Text = Text("Their inbox is full", "Sa boîte est pleine");
const TAKES_BACK: Text = Text("Cancel sending", "Annuler l'envoi");
const OPERATOR_NEXT: Text = Text("Delivered, waiting for the Operator", "Remis, en attente de la Standardiste");
const PAD: egui::Vec2 = vec2(13.0, 9.0);
const STAMP: f32 = 24.0;

/// What is around a message.
pub struct Around<'a> {
    pub contact: &'a str,
    /// Who wrote it, where that is not told by its side.
    pub author: Option<String>,
    pub is_linked: bool,
    /// The mochis of both sides read what is written here.
    pub shared: bool,
    /// The mochi of the other side was asked to answer, and did not yet.
    pub waits: bool,
    /// It can be answered with a word to the mochi that wrote it.
    pub replies: bool,
}

/// What a person did with one.
pub enum Did {
    TakesBack,
    Replies,
}

/// A message that is laid out for a width.
pub struct Bubble {
    text: Arc<Galley>,
    author: Option<Arc<Galley>>,
    pub tall: f32,
}

/// The word for how far one is.
pub const fn stands(stands: Stands) -> Text {
    match stands {
        Stands::Pending => Text("Waiting for connection", "En attente de connexion"),
        Stands::Sending => Text("Sending", "Envoi en cours"),
        Stands::Queued => Text("Queued", "En attente"),
        Stands::Received => Text("Received", "Reçu"),
        Stands::Delivered => Text("Delivered", "Remis"),
        Stands::Rejected => Text("Refused", "Refusé"),
        Stands::Cancelled => Text("Cancelled", "Annulé"),
        Stands::Expired => Text("Expired", "Expiré"),
        Stands::Uncertain => Text("Delivery unconfirmed", "Remise non confirmée"),
    }
}

pub fn lay(set: &Setter, row: &Row, around: &Around, wide: f32) -> Bubble {
    let theme = set.theme;
    let widest = (wide * 0.85).min(560.0) - 2.0 * PAD.x;
    let text = set.text(&*row.text, Theme::text(Face::Text, TEXT_BODY, theme.foreground), widest);
    let ink = if row.chat == Some(Chat::Operator) { theme.accent_text } else { theme.muted };
    let author =
        around.author.as_ref().map(|name| set.line(&**name, Theme::text(Face::Medium, TEXT_META, ink), widest));
    let above = author.as_ref().map_or(0.0, |author| author.size().y + 4.0);
    let tall = above + text.size().y + 2.0 * PAD.y + STAMP + 10.0;
    Bubble { text, author, tall }
}

/// A word under a message, or a button there.
struct Piece {
    sign: Option<char>,
    said: Arc<Galley>,
    ink: Color32,
    is_tag: bool,
    about: String,
    does: Option<Did>,
}

impl Piece {
    fn wide(&self) -> f32 {
        let sign = if self.sign.is_some() { 18.0 } else { 0.0 };
        self.said.size().x + sign + if self.is_tag || self.does.is_some() { 14.0 } else { 0.0 }
    }
}

fn stamp(set: &Setter, row: &Row, around: &Around) -> Vec<Piece> {
    let (theme, words) = (set.theme, set.words);
    let word = |sign, text: &str, ink| Piece {
        sign,
        said: set.line(text, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY),
        ink,
        is_tag: false,
        about: String::new(),
        does: None,
    };
    let mut all = Vec::new();
    if around.shared && row.chat.is_none() {
        let about = words.say(PRIVATE_TIP).into();
        all.push(Piece { is_tag: true, about, ..word(Some(icon::LOCK), words.say(PRIVATE), theme.muted) });
    }
    if row.chat == Some(Chat::Mention) {
        all.push(Piece { is_tag: true, ..word(None, words.say(CALLED), theme.accent_text) });
    }
    all.push(word(None, &words.clock(row.at), theme.muted));
    if row.mine {
        // It was handed over when the link went: nobody knows whether it came.
        let lost = row.stands == Stands::Sending && !around.is_linked;
        let stood = if lost { Stands::Uncertain } else { row.stands };
        let failed = matches!(stood, Stands::Rejected | Stands::Expired | Stands::Uncertain);
        let sign = match stood {
            Stands::Delivered => Some(icon::CHECKS),
            Stands::Cancelled => None,
            _ if failed => Some(icon::ALERT),
            _ => Some(icon::CLOCK),
        };
        let said = match stood {
            _ if row.is_full => FULL,
            Stands::Delivered if around.waits => OPERATOR_NEXT,
            stood => stands(stood),
        };
        all.push(word(sign, words.say(said), if failed { theme.danger } else { theme.muted }));
        if row.stands == Stands::Pending {
            all.push(Piece { does: Some(Did::TakesBack), ..word(None, words.say(TAKES_BACK), theme.foreground) });
        }
    } else if around.replies {
        let about = words.fill(REPLY_TIP, around.contact);
        all.push(Piece { does: Some(Did::Replies), about, ..word(None, words.say(ANSWER), theme.accent_text) });
    }
    all
}

impl Bubble {
    pub fn show(self, ui: &mut Ui, set: &Setter, place: Rect, row: &Row, around: &Around) -> Option<Did> {
        let theme = set.theme;
        let mut top = place.top() + 5.0;
        let at = |wide: f32| if row.mine { place.right() - wide } else { place.left() };
        if let Some(author) = self.author {
            let spot = pos2(at(author.size().x + 6.0) + 3.0, top);
            let said = ui.interact(
                Rect::from_min_size(spot, author.size()),
                ui.scope_id().with((row.seq, "by")),
                Sense::hover(),
            );
            said.widget_info(|| WidgetInfo::labeled(Role::Label, true, author.text()));
            top += author.size().y + 4.0;
            ui.painter().galley(spot, author, theme.muted);
        }
        let size = self.text.size() + 2.0 * PAD;
        let ground = Rect::from_min_size(pos2(at(size.x), top), size);
        let (fill, edge) = match row.chat {
            Some(Chat::Operator) => (theme.accent_soft, theme.accent),
            None if around.shared => (Color32::TRANSPARENT, theme.edge),
            _ if row.mine => (theme.active, theme.active),
            _ => (theme.surface_2, theme.surface_2),
        };
        let inside = egui::StrokeKind::Inside;
        ui.painter().rect(ground, RADIUS_LG, fill, Theme::hairline(edge), inside);
        let text = UiBuilder::new().max_rect(ground.shrink2(PAD)).id_salt(("said", row.seq));
        ui.scope_builder(text, |ui| ui.add(Label::new(self.text).selectable(true)));
        under(ui, set, (ground.bottom() + 4.0 + STAMP / 2.0, at), row, around)
    }
}

/// The line under a message, from its side of the page.
fn under(ui: &Ui, set: &Setter, (middle, at): (f32, impl Fn(f32) -> f32), row: &Row, around: &Around) -> Option<Did> {
    let theme = set.theme;
    let all = stamp(set, row, around);
    let wide: f32 = all.iter().map(|piece| piece.wide() + 6.0).sum();
    let (mut left, mut did) = (at(wide) + 3.0, None);
    for (nth, piece) in all.into_iter().enumerate() {
        let place = Rect::from_min_size(pos2(left, middle - 11.0), vec2(piece.wide(), 22.0));
        left = place.right() + 6.0;
        let id = Id::unique(("stamp", &row.id, nth, row.mine));
        let mut inner = place.left();
        if piece.is_tag || piece.does.is_some() {
            inner += 7.0;
        }
        if piece.is_tag {
            ui.painter().rect_filled(place, 11.0, theme.surface_3);
        }
        let name = piece.said.text().to_string();
        let pressed = if piece.does.is_some() {
            press(ui, id, place, &name, Look::Bare, theme)
        } else {
            let said = ui.interact(place, id, Sense::hover());
            said.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
            said
        };
        if let Some(sign) = piece.sign {
            let sign = set.icon(sign, 13.0, piece.ink);
            ui.painter().galley(pos2(inner, middle - sign.size().y / 2.0), sign, piece.ink);
            inner += 18.0;
        }
        ui.painter().galley(pos2(inner, middle - piece.said.size().y / 2.0), piece.said, piece.ink);
        let pressed = if piece.about.is_empty() { pressed } else { pressed.on_hover_text(piece.about) };
        if pressed.clicked() {
            did = piece.does;
        }
    }
    did
}
