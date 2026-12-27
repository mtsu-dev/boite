//! What stands in the place of a new conversation while no agent can answer one: the way there, in three steps, whose
//! first is to connect an agent. Under it, the marks that the list gives to a conversation, seen here once.

use super::steps::row;
use crate::{
    app::{Order, View},
    choices,
    form::{self, Form, Written},
    logo,
    order::State,
    pages::{Page, accounts},
    portraits,
    sheet::{Look, press},
    state,
    texts::{NEEDS_YOU, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::providers::Provider;
use egui::{
    Align, Id, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

const WELCOME: Text = Text(
    "Boite runs your AI agents on your own machines.",
    "Boite fait travailler vos agents IA sur vos propres machines.",
);
const STEPS: [Text; 3] = [
    Text("Connect an agent you already use", "Connectez un agent que vous utilisez déjà"),
    Text("Open a project folder", "Ouvrez un dossier de projet"),
    Text("Describe a task, the agent does it", "Décrivez une tâche, l'agent s'en charge"),
];
const THERE: Text = Text("Installed", "Installé");
const OTHERS: Text = Text("Other agents", "Autres agents");
const ELSEWHERE: Text = Text("Connect another computer or a phone", "Connecter un autre ordinateur ou un téléphone");
const MARKS: Text =
    Text("In your lists, each conversation wears its state", "Dans vos listes, chaque conversation porte son état");
/// What each mark is called and asks of the person.
const LEGEND: [(State, Text, Text); 3] = [
    (
        State::Waits,
        NEEDS_YOU,
        Text("An answer or a permission waits for you", "Une réponse ou une permission vous attend"),
    ),
    (State::Works, crate::texts::WORKING_WORD, Text("The agent is on it", "L'agent y travaille")),
    (
        State::Failed,
        crate::texts::FAILED,
        Text("It stopped: open it to see why", "Il s'est arrêté\u{a0}: ouvrez-le pour voir pourquoi"),
    ),
];
/// What an agent runs on, of those that most people come with.
const PLANS: [(&str, Text); 6] = [
    ("claude", Text("Uses a Claude Pro or Max plan", "Avec un forfait Claude Pro ou Max")),
    ("codex", Text("Uses a ChatGPT plan", "Avec un forfait ChatGPT")),
    ("antigravity", Text("Personal Google account or Gemini Enterprise", "Google personnel ou Gemini Enterprise")),
    ("opencode", Text("Free models, no account needed", "Modèles gratuits, sans compte")),
    ("opencode-v2", Text("Free models, no account needed", "Modèles gratuits, sans compte")),
    ("dsh", Text("Uses the DeepSeek models of your Douane", "Avec les modèles DeepSeek de votre Douane")),
];
const OWN_PLAN: Text = Text("Uses your {} account", "Avec votre compte {}");

/// The two that most people pay for already, which come before those that the machine has.
const FEATURED: [&str; 2] = ["claude", "codex"];
const ROWS: usize = 4;
const WIDE: f32 = 480.0;
/// Where what is beside the number of a step begins.
const INSET: f32 = 34.0;

/// Whether no agent can answer, now that the core said which there are.
pub fn is_due(view: &View) -> bool {
    view.store.connected && view.store.knows_agents() && choices::first(view.store).is_none()
}

pub fn show(ui: &mut Ui, view: &View, page: Rect, orders: &mut Vec<Order>) {
    form::page(ui, *view, (page, WIDE, "first run"), (&mut Written::default(), orders), |form| {
        let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
        let bot = row(form, 84.0);
        portraits::house(form.ui, bot.center(), 36.0);
        let title = Theme::text(Face::Title, 20.0, theme.foreground);
        let mut title = LayoutJob::single_section(words.say(WELCOME).into(), title);
        title.wrap = TextWrapping::wrap_at_width(form.ui.available_width());
        title.halign = Align::Center;
        let said = set.job(title);
        let place = row(form, said.size().y + 26.0);
        let read = form.ui.interact(place, Id::unique("first run title"), Sense::hover());
        read.widget_info(|| WidgetInfo::labeled(Role::Heading, true, words.say(WELCOME)));
        form.ui.painter().galley(pos2(place.center().x, place.top() + 8.0), said, theme.foreground);
        step(form, 0);
        agents(form);
        step(form, 1);
        step(form, 2);
        legend(form);
    });
}

/// One of the way, with its number. The first is the one to take now.
fn step(form: &mut Form, nth: usize) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let place = row(form, 40.0);
    let now = nth == 0;
    let center = place.left_center() + vec2(12.0, 0.0);
    if now {
        form.ui.painter().circle_filled(center, 12.0, theme.foreground);
    } else {
        form.ui.painter().circle_stroke(center, 12.0, Theme::hairline(theme.edge));
    }
    let (face, ink) = if now { (Face::Title, theme.foreground) } else { (Face::Text, theme.muted) };
    let digit = if now { theme.background } else { theme.muted };
    let number = set.line((nth + 1).to_string(), Theme::text(Face::Medium, TEXT_META, digit), 20.0);
    form.ui.painter().galley(center - number.size() / 2.0, number, digit);
    let said = set.line(set.words.say(STEPS[nth]), Theme::text(face, TEXT_BODY, ink), place.width() - INSET);
    form.read(pos2(place.left() + INSET, place.center().y - said.size().y / 2.0), said, ink);
}

fn agents(form: &mut Form) {
    let words = form.view.set.words;
    let on = || form.view.store.providers.iter().filter(|agent| agent.enabled && agent.protocol != "echo");
    let featured = FEATURED.iter().filter_map(|id| on().find(|agent| agent.id == *id));
    let others = on().filter(|agent| agent.available && !FEATURED.contains(&&*agent.id));
    let shown: Vec<&Provider> = featured.chain(others).take(ROWS).collect();
    for agent in shown {
        let plan = PLANS.iter().find(|(id, _)| *id == agent.id).map(|(_, plan)| words.say(*plan).to_string());
        let plan = plan.unwrap_or_else(|| words.fill(OWN_PLAN, &agent.name));
        if way(form, Some(agent), (icon::PLUS, &agent.name, &plan)) {
            accounts::open(form.ui.ctx(), &agent.id);
            form.orders.push(Order::Setting(Page::Accounts, None));
        }
    }
    if way(form, None, (icon::PLUS, words.say(OTHERS), "")) {
        form.orders.push(Order::Setting(Page::Accounts, None));
    }
    if way(form, None, (icon::PHONE, words.say(ELSEWHERE), "")) {
        form.orders.push(Order::Setting(Page::Machines, None));
    }
    form.ui.add_space(6.0);
}

/// A line that leads somewhere, with the logo of its agent or a sign.
fn way(form: &mut Form, agent: Option<&Provider>, (sign, name, about): (char, &str, &str)) -> bool {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let place = row(form, if about.is_empty() { 44.0 } else { 58.0 });
    let place = place.with_min_x(place.left() + INSET).with_max_y(place.bottom() - 6.0);
    let there = agent.filter(|agent| agent.available).map(|_| set.words.say(THERE));
    let whole = [Some(name), Some(about).filter(|about| !about.is_empty()), there];
    let whole = whole.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let pressed = press(form.ui, Id::unique("first run").with(name), place, &whole, Look::Outline, theme);
    let painter = form.ui.painter();
    let middle = place.center().y;
    let center = pos2(place.left() + 24.0, middle);
    if let Some(agent) = agent {
        logo::show(form.ui, set, &agent.id, &agent.name, center, 22.0);
    } else {
        let sign = set.icon(sign, 17.0, theme.muted);
        painter.galley(center - sign.size() / 2.0, sign, theme.muted);
    }
    let chevron = set.icon(icon::CHEVRON_RIGHT, 15.0, theme.muted);
    let mut right = place.right() - 28.0;
    painter.galley(pos2(right, middle - chevron.size().y / 2.0), chevron, theme.muted);
    if let Some(there) = there {
        let there = set.line(there, Theme::text(Face::Text, TEXT_META, theme.muted), 120.0);
        right -= there.size().x + 8.0;
        painter.galley(pos2(right, middle - there.size().y / 2.0), there, theme.muted);
    }
    let (left, room) = (place.left() + 48.0, right - place.left() - 60.0);
    let name = set.line(name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), room);
    let up = if about.is_empty() { name.size().y / 2.0 } else { name.size().y };
    painter.galley(pos2(left, middle - up), name, theme.foreground);
    if !about.is_empty() {
        let about = set.line(about, Theme::text(Face::Text, TEXT_META, theme.muted), room);
        painter.galley(pos2(left, middle + 1.0), about, theme.muted);
    }
    pressed.clicked()
}

fn legend(form: &mut Form) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    form.ui.add_space(14.0);
    let card = row(form, 40.0 + 30.0 * LEGEND.len() as f32 + 6.0);
    form.ui.painter().rect(
        card,
        RADIUS_LG,
        theme.card,
        Theme::hairline(theme.card.blend(theme.border)),
        StrokeKind::Inside,
    );
    let title = set.line(words.say(MARKS), Theme::text(Face::Title, TEXT_META, theme.foreground), card.width() - 32.0);
    form.read(card.min + vec2(16.0, 13.0), title, theme.foreground);
    for (nth, (mark, name, means)) in LEGEND.into_iter().enumerate() {
        let at = card.min + vec2(24.0, 56.0 + 30.0 * nth as f32);
        if mark == State::Works {
            still(form.ui, theme, at);
        } else {
            state::mark(form.ui, set, mark, at);
        }
        let name = set.line(words.say(name), Theme::text(Face::Medium, TEXT_META, theme.foreground), 110.0);
        form.read(at + vec2(18.0, -name.size().y / 2.0), name, theme.foreground);
        let means =
            set.line(words.say(means), Theme::text(Face::Text, TEXT_META, theme.muted), card.right() - at.x - 140.0);
        form.read(at + vec2(126.0, -means.size().y / 2.0), means, theme.muted);
    }
}

/// The mark of what works, which turns in the list and stands here.
fn still(ui: &Ui, theme: &Theme, center: Pos2) {
    let arc = (0..=16).map(|step| center + 4.25 * Vec2::angled(step as f32 / 16.0 * 4.7)).collect();
    ui.painter().line(arc, Stroke::new(1.5, state::color(theme, State::Works)));
}
