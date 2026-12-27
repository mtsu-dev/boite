//! The pictures of the tour: what a step is about, in small. None of them moves, and nothing in them is real.

use super::found::HERE;
use crate::{
    form::Form,
    logo,
    sheet::Setter,
    texts::{SEND, Text},
    theme::{Face, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_META, Theme, icon},
};
use egui::{Color32, Galley, Id, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    Tasks,
    Agents,
    Voice,
    Panel,
    Usage,
    Reach,
    Quiet,
}

pub const REACH: Text = Text(
    "After pairing by QR code, follow your agents from your phone. Your computer keeps running them.",
    "Après un appairage par QR code, suivez vos agents sur votre téléphone. Votre ordinateur continue de les faire tourner.",
);
pub const QUIET: Text = Text(
    "Let your agents work without taking over your screen or your speakers.",
    "Vos agents travaillent sans prendre votre écran ni vos haut-parleurs.",
);

/// Each conversation: its agent, what it is about, and what came of it.
const TASKS: [(&str, Text, Text); 3] = [
    ("claude", Text("Build my portfolio", "Créer mon portfolio"), Text("Contact form ready", "Formulaire prêt")),
    ("codex", Text("Fix the login", "Réparer la connexion"), Text("Login fixed", "Connexion réparée")),
    ("claude", Text("Write the tests", "Écrire les tests"), Text("Tests passed", "Tests réussis")),
];
const ASKED: Text = Text("Add a contact form", "Ajoute un formulaire de contact");
const READY: Text = Text("The form is ready.", "Le formulaire est prêt.");
const THEN: Text = Text("Now check the accessibility", "Vérifie maintenant l'accessibilité");
const CHECKED: Text = Text("Labels checked. Contrast improved.", "Libellés vérifiés. Contraste amélioré.");
const SAME: Text = Text("Same conversation. Same history.", "Même conversation. Même historique.");
const STEPS: [Text; 3] = [
    Text("Click the microphone", "Cliquez sur le micro"),
    Text("Speak your message", "Dictez votre message"),
    Text("Review before sending", "Relisez avant d'envoyer"),
];
const SPOKEN: Text = Text("Make the buttons easier to read", "Rends les boutons plus lisibles");
const SPEAK: Text = Text("Speak, review the draft, then send.", "Parlez, relisez le brouillon, puis envoyez.");
const LINES: Text = Text("Two lines changed", "Deux lignes modifiées");
const REVIEWED: Text = Text("Review the changes beside the chat.", "Relisez les changements à côté du chat.");
const NEW: Text = Text("Send the message", "Envoyer le message");
const EXAMPLE: Text = Text("Example", "Exemple");
const WINDOW: Text = Text("5-hour limit", "Limite de 5\u{a0}h");
const USED: Text = Text("24% used", "24\u{a0}% utilisés");
const RESETS: Text = Text("Resets in 2 h 10 min", "Réinitialisation dans 2\u{a0}h\u{a0}10\u{a0}min");
const DESKTOP: Text = Text("Your computer", "Votre ordinateur");
const PHONE: Text = Text("Your phone", "Votre téléphone");
const SYNCED: Text = Text("The same conversation", "La même conversation");
const BEHIND: Text = Text("Working in the background", "En cours en arrière-plan");
const NOTES: Text = Text("Notes", "Notes");
const WRITING: Text = Text("Preparing tomorrow's launch", "Préparer le lancement de demain");
const LISTED: [Text; 2] = [
    Text("Review the new contact form", "Relire le formulaire de contact"),
    Text("Publish the portfolio", "Publier le portfolio"),
];

/// How tall a conversation is, among the three.
const ROW: f32 = 39.5;

impl Scene {
    /// The three of the step about a conversation are as tall as each other.
    const fn tall(self) -> f32 {
        match self {
            Self::Tasks => ROW * 3.0,
            Self::Agents | Self::Voice | Self::Panel => 232.0,
            Self::Usage => 150.0,
            Self::Reach | Self::Quiet => 200.0,
        }
    }

    const fn about(self) -> Text {
        match self {
            Self::Tasks => Text(
                "Three conversations, and what came of each.",
                "Trois conversations, et ce qui est sorti de chacune.",
            ),
            Self::Agents => SAME,
            Self::Voice => SPEAK,
            Self::Panel => REVIEWED,
            Self::Usage => EXAMPLE,
            Self::Reach => SYNCED,
            Self::Quiet => BEHIND,
        }
    }
}

pub fn show(form: &mut Form, scene: Scene) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    form.ui.add_space(16.0);
    let wide = form.ui.available_width();
    let tall = if scene == Scene::Tasks { rows(set, wide).iter().map(|row| row.1).sum() } else { scene.tall() };
    let place = form.ui.allocate_exact_size(vec2(wide, tall), Sense::hover()).0;
    form.ui.add_space(12.0);
    let told = form.ui.interact(place, Id::unique("tour scene"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Image, true, set.words.say(scene.about())));
    let framed = scene != Scene::Tasks;
    if framed {
        form.ui.painter().rect_stroke(place, RADIUS_LG, Theme::hairline(theme.edge), StrokeKind::Inside);
    }
    let pen = Pen { ui: form.ui, set, theme };
    let inside = if framed { place.shrink(14.0) } else { place };
    match scene {
        Scene::Tasks => tasks(&pen, inside),
        Scene::Agents => agents(&pen, inside),
        Scene::Voice => voice(&pen, inside),
        Scene::Panel => panel(&pen, inside),
        Scene::Usage => usage(&pen, inside),
        Scene::Reach => reach(&pen, inside),
        Scene::Quiet => quiet(&pen, inside),
    }
}

struct Pen<'a> {
    ui: &'a Ui,
    set: &'a Setter<'a>,
    theme: &'a Theme,
}

impl Pen<'_> {
    /// Writes a line around that height, and says where it ends.
    fn say(&self, at: Pos2, text: &str, (face, ink): (Face, Color32), wide: f32) -> f32 {
        let said = self.set.line(text, Theme::text(face, TEXT_META, ink), wide.max(20.0));
        let end = at.x + said.size().x;
        self.ui.painter().galley(at - vec2(0.0, said.size().y / 2.0), said, ink);
        end
    }

    /// The same that ends there, and says where it begins.
    fn end(&self, at: Pos2, text: &str, (face, ink): (Face, Color32)) -> f32 {
        let wide = self.set.line(text, Theme::text(face, TEXT_META, ink), f32::INFINITY).size().x;
        self.say(at - vec2(wide, 0.0), text, (face, ink), f32::INFINITY);
        at.x - wide
    }

    fn mark(&self, center: Pos2, icon: char, size: f32, ink: Color32) {
        let mark = self.set.icon(icon, size, ink);
        self.ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    }

    fn card(&self, place: Rect) {
        let fill = self.theme.surface_2;
        let edge = Theme::hairline(fill.blend(self.theme.edge));
        self.ui.painter().rect(place, RADIUS_MD, fill, edge, StrokeKind::Inside);
    }

    /// What the person said, against the right side.
    fn asked(&self, right: Pos2, text: Text, wide: f32) {
        let (theme, text) = (self.theme, self.set.words.say(text));
        let said = self.set.line(text, Theme::text(Face::Text, TEXT_META, theme.foreground), wide - 24.0);
        let place =
            Rect::from_min_max(pos2(right.x - said.size().x - 24.0, right.y - 14.0), pos2(right.x, right.y + 14.0));
        self.ui.painter().rect_filled(place, 12, theme.surface_2.blend(theme.active));
        self.ui.painter().galley(place.left_center() + vec2(12.0, -said.size().y / 2.0), said, theme.foreground);
    }

    /// What an agent answered.
    fn answered(&self, left: Pos2, agent: &str, text: Text, wide: f32) {
        logo::show(self.ui, self.set, agent, agent, left + vec2(9.0, 0.0), 17.0);
        self.say(left + vec2(27.0, 0.0), self.set.words.say(text), (Face::Text, self.theme.foreground), wide - 27.0);
    }

    /// What came of it, at the foot of the picture.
    fn outcome(&self, place: Rect, text: Text) {
        let at = place.left_bottom() - vec2(0.0, 9.0);
        self.mark(at + vec2(8.0, 0.0), icon::CHECK, 14.0, self.theme.success);
        self.say(at + vec2(24.0, 0.0), self.set.words.say(text), (Face::Text, self.theme.muted), place.width() - 24.0);
    }
}

/// One card for the three, with a line between two.
/// What each conversation is about, on two lines where it is short of room, and how tall its row is.
fn rows(set: &Setter, wide: f32) -> [(Arc<Galley>, f32); 3] {
    TASKS.map(|(_, name, came)| {
        let format = |face| Theme::text(face, TEXT_META, set.theme.foreground);
        let came = set.line(set.words.say(came), format(Face::Text), f32::INFINITY).size().x;
        let name = set.text(set.words.say(name), format(Face::Medium), (wide - came - 90.5).max(20.0));
        let tall = if name.rows.len() > 1 { name.size().y + 18.0 } else { ROW };
        (name, tall)
    })
}

fn tasks(pen: &Pen, place: Rect) {
    let (theme, words) = (pen.theme, pen.set.words);
    pen.ui.painter().rect(
        place,
        RADIUS_LG,
        theme.surface_2,
        Theme::hairline(theme.surface_2.blend(theme.edge)),
        StrokeKind::Inside,
    );
    let mut top = place.top();
    for ((agent, _, came), (name, tall)) in TASKS.into_iter().zip(rows(pen.set, place.width())) {
        let row = Rect::from_min_size(pos2(place.left(), top), vec2(place.width(), tall));
        top += tall;
        if row.top() > place.top() {
            pen.ui.painter().hline(row.shrink2(vec2(1.0, 0.0)).x_range(), row.top(), Theme::hairline(theme.border));
        }
        logo::show(pen.ui, pen.set, agent, agent, row.left_center() + vec2(24.0, 0.0), 18.0);
        let came = words.say(came);
        let left = pen.end(row.right_center() - vec2(15.0, 0.0), came, (Face::Text, theme.success)) - 13.5;
        pen.mark(pos2(left, row.center().y), icon::CHECK, 15.0, theme.success);
        pen.ui.painter().galley(row.left_center() + vec2(44.0, -name.size().y / 2.0), name, theme.foreground);
    }
}

fn agents(pen: &Pen, place: Rect) {
    let card = place.with_max_y(place.bottom() - 28.0);
    pen.card(card);
    let (left, right, wide) = (card.left() + 12.0, card.right() - 12.0, card.width() - 24.0);
    pen.asked(pos2(right, card.top() + 26.0), ASKED, wide);
    pen.answered(pos2(left, card.top() + 66.0), "claude", READY, wide);
    pen.asked(pos2(right, card.top() + 106.0), THEN, wide);
    pen.answered(pos2(left, card.top() + 146.0), "codex", CHECKED, wide);
    pen.outcome(place, SAME);
}

fn voice(pen: &Pen, place: Rect) {
    let (theme, words) = (pen.theme, pen.set.words);
    for (nth, step) in STEPS.into_iter().enumerate() {
        let at = place.min + vec2(11.0, 14.0 + 30.0 * nth as f32);
        pen.ui.painter().circle_filled(at, 10.0, theme.surface_3);
        let digit = pen.set.line((nth + 1).to_string(), Theme::text(Face::Medium, 12.0, theme.foreground), 20.0);
        pen.ui.painter().galley(at - digit.size() / 2.0, digit, theme.foreground);
        pen.say(at + vec2(20.0, 0.0), words.say(step), (Face::Text, theme.muted), place.width() - 40.0);
    }
    let card = place.with_min_y(place.bottom() - 98.0);
    pen.card(card);
    let ink = (Face::Text, theme.foreground);
    pen.say(card.min + vec2(14.0, 24.0), words.say(SPOKEN), ink, card.width() - 28.0);
    let foot = card.bottom() - 24.0;
    pen.mark(pos2(card.left() + 20.0, foot), icon::LOCK, 13.0, theme.muted);
    pen.say(pos2(card.left() + 34.0, foot), words.say(HERE), (Face::Text, theme.muted), card.width() - 130.0);
    pen.mark(pos2(card.right() - 62.0, foot), icon::MIC, 18.0, theme.muted);
    pen.ui.painter().circle_filled(pos2(card.right() - 26.0, foot), 14.0, theme.foreground);
    pen.mark(pos2(card.right() - 26.0, foot), icon::ARROW_UP, 16.0, theme.background);
}

fn panel(pen: &Pen, place: Rect) {
    let (theme, words) = (pen.theme, pen.set.words);
    let card = place.with_max_y(place.bottom() - 28.0);
    pen.card(card);
    let half = card.left() + card.width() * 0.46;
    let (left, wide) = (card.left() + 10.0, half - card.left() - 20.0);
    pen.asked(pos2(half - 10.0, card.top() + 28.0), ASKED, wide);
    pen.answered(pos2(left, card.top() + 72.0), "claude", READY, wide);
    pen.ui.painter().vline(half, card.shrink(1.0).y_range(), Theme::hairline(theme.border));
    let side = Rect::from_min_max(pos2(half, card.top()), card.max).shrink2(vec2(10.0, 0.0));
    pen.mark(pos2(side.left() + 7.0, side.top() + 20.0), icon::FILE, 14.0, theme.muted);
    let name = (Face::Text, theme.foreground);
    let end = pen.end(pos2(side.right(), side.top() + 20.0), "+2 \u{2212}1", (Face::Mono, theme.muted));
    let room = end - side.left() - 28.0;
    pen.say(pos2(side.left() + 20.0, side.top() + 20.0), "ContactForm.svelte", name, room);
    let (old, new) = (words.say(SEND), words.say(NEW));
    let lines = [
        (format!("- <button>{old}"), theme.gone),
        ("+ <button type=\"submit\">".to_string(), theme.come),
        (format!("+   {new}"), theme.come),
    ];
    for (nth, (line, ground)) in lines.into_iter().enumerate() {
        let place = Rect::from_min_size(side.min + vec2(0.0, 44.0 + 28.0 * nth as f32), vec2(side.width(), 24.0));
        pen.ui.painter().rect_filled(place, RADIUS_SM, ground);
        pen.say(place.left_center() + vec2(8.0, 0.0), &line, (Face::Mono, theme.foreground), place.width() - 12.0);
    }
    pen.outcome(place, LINES);
}

fn usage(pen: &Pen, place: Rect) {
    let (theme, words) = (pen.theme, pen.set.words);
    pen.card(place);
    let (left, right) = (place.left() + 16.0, place.right() - 16.0);
    let line = |down: f32| place.top() + down;
    logo::show(pen.ui, pen.set, "claude", "Claude", pos2(left + 10.0, line(26.0)), 20.0);
    pen.say(pos2(left + 30.0, line(26.0)), "Claude", (Face::Title, theme.foreground), 200.0);
    pen.end(pos2(right, line(26.0)), words.say(EXAMPLE), (Face::Text, theme.muted));
    pen.say(pos2(left, line(60.0)), words.say(WINDOW), (Face::Text, theme.muted), 200.0);
    pen.end(pos2(right, line(60.0)), words.say(USED), (Face::Medium, theme.foreground));
    let track = Rect::from_min_max(pos2(left, line(78.0)), pos2(right, line(84.0)));
    pen.ui.painter().rect_filled(track, 3, theme.edge);
    pen.ui.painter().rect_filled(track.with_max_x(left + track.width() * 0.24), 3, theme.success);
    pen.say(pos2(left, line(104.0)), words.say(RESETS), (Face::Text, theme.muted), right - left);
}

fn reach(pen: &Pen, place: Rect) {
    let (theme, words) = (pen.theme, pen.set.words);
    let screen = Rect::from_min_size(place.min + vec2(4.0, 0.0), vec2(place.width() * 0.56, 118.0));
    let phone = Rect::from_min_size(pos2(place.right() - 76.0, place.top() + 4.0), vec2(62.0, 114.0));
    let link = [pos2(screen.right() + 8.0, screen.center().y), pos2(phone.left() - 8.0, screen.center().y)];
    let dashes = egui::Shape::dashed_line(&link, Stroke::new(1.5, theme.muted), 5.0, 4.0);
    pen.ui.painter().extend(dashes);
    // The same lines on both screens say that it is the same conversation.
    for (screen, said) in [(screen, DESKTOP), (phone, PHONE)] {
        pen.card(screen);
        let inside = screen.shrink(10.0);
        let bar = |left: f32, top: f32, wide: f32, ink| {
            let bar = Rect::from_min_size(inside.min + vec2(left, top), vec2(wide, 8.0));
            pen.ui.painter().rect_filled(bar, 4, ink);
        };
        bar(inside.width() * 0.4, 8.0, inside.width() * 0.6, theme.edge);
        logo::show(pen.ui, pen.set, "claude", "Claude", inside.min + vec2(7.0, 40.0), 14.0);
        bar(20.0, 36.0, (inside.width() - 20.0) * 0.8, theme.edge);
        bar(20.0, 52.0, (inside.width() - 20.0) * 0.5, theme.edge);
        pen.mark(inside.min + vec2(26.0, 78.0), icon::CHECK, 14.0, theme.success);
        let said = pen.set.line(words.say(said), Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        let left = (screen.center().x - said.size().x / 2.0).min(place.right() - said.size().x);
        pen.ui.painter().galley(pos2(left, screen.bottom() + 8.0), said, theme.muted);
    }
    pen.outcome(place, SYNCED);
}

fn quiet(pen: &Pen, place: Rect) {
    let (theme, words) = (pen.theme, pen.set.words);
    let notes = place.with_max_y(place.bottom() - 30.0);
    pen.card(notes);
    let (left, wide) = (notes.left() + 16.0, notes.width() - 32.0);
    let line = |down: f32| pos2(left, notes.top() + down);
    pen.mark(line(20.0) + vec2(6.0, 0.0), icon::FILE_TEXT, 14.0, theme.muted);
    pen.say(line(20.0) + vec2(20.0, 0.0), words.say(NOTES), (Face::Text, theme.muted), wide);
    pen.say(line(56.0), words.say(WRITING), (Face::Title, theme.foreground), wide);
    for (nth, note) in LISTED.into_iter().enumerate() {
        let at = line(88.0 + 28.0 * nth as f32);
        let square = Rect::from_center_size(at + vec2(7.0, 0.0), vec2(13.0, 13.0));
        pen.ui.painter().rect_stroke(square, 3, Theme::hairline(theme.muted), StrokeKind::Inside);
        pen.say(at + vec2(24.0, 0.0), words.say(note), (Face::Text, theme.foreground), wide - 24.0);
    }
    let foot = place.left_bottom() - vec2(0.0, 9.0);
    pen.mark(foot + vec2(8.0, 0.0), icon::BOT, 14.0, theme.muted);
    pen.say(foot + vec2(24.0, 0.0), words.say(BEHIND), (Face::Text, theme.muted), place.width() - 24.0);
}
