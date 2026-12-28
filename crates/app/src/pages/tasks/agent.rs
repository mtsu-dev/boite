//! An agent on a card of its own: whose it is and how it stands, what it uses, and the button that ends it.

use super::{
    super::resources::{UNKNOWN, cpu},
    Cards, Hand, machine,
    signs::{self, Sign},
};
use crate::{
    app::{Order, Shown},
    form::Form,
    logo,
    order::{self, State},
    sheet::{Look, press},
    state,
    texts::{CANCEL, MEMORY, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    tip,
    words::Words,
};
use api::{
    ThreadId,
    resources::{AgentUsage, Bytes, KillTree},
    threads::{ThreadParams, ThreadStatus},
};
use egui::{Rect, pos2, vec2};

const DISK: Text = Text("Disk", "Disque");
const NETWORK: Text = Text("Network", "Réseau");
const OBSERVED: Text = Text("Observed: {}", "Observé\u{a0}: {}");
const UNMEASURED: Text = Text(
    "No measurement is available yet, or this counter is unsupported. A missing value does not mean zero usage.",
    "Aucune mesure disponible pour le moment, ou ce compteur est non pris en charge. Une valeur absente ne signifie pas une consommation nulle.",
);
const DISK_HINT: Text = Text(
    "Storage reads and writes observed while this view is open. Brief processes can be missed. This is activity, not folder size.",
    "Lectures et écritures sur le stockage observées pendant que cette vue est ouverte. Les processus brefs peuvent échapper à la mesure. Il s'agit d'activité, pas de la taille du dossier.",
);
const NETWORK_HINT: Text = Text(
    "TCP downloads and uploads observed while this view is open. Brief connections and UDP traffic can be missed.",
    "Réception et envoi TCP observés pendant que cette vue est ouverte. Les connexions brèves et le trafic UDP peuvent échapper à la mesure.",
);
const GPU_HINT: Text = Text(
    "How busy this agent keeps the GPU engine it uses most, measured by Windows.",
    "Utilisation du moteur GPU le plus sollicité par cet agent, mesurée par Windows.",
);
const SIGN_IN: Text = Text("Sign-in", "Connexion");
const STOP: Text = Text("Stop processes", "Arrêter les processus");
const ASKS: Text =
    Text("Stop every process in this conversation?", "Arrêter tous les processus de cette conversation\u{a0}?");
const STOPPING: Text = Text("Stopping processes", "Arrêt des processus");
const STANDS: [Text; 5] = [
    Text("idle", "au repos"),
    Text("queued", "en attente"),
    Text("running", "en cours"),
    Text("waiting for you", "vous attend"),
    Text("error", "erreur"),
];
const HEAD: f32 = 52.0;
const FOOT: f32 = 44.0;
/// Between two numbers side by side.
const GAP: f32 = 16.0;
/// How tall the name of a number is with what is under it, then each line after the first.
const NAMED: f32 = 24.0;
const LINE: f32 = 23.0;
/// How long the button that ends one says that it does, when the agent is still listed.
const ENDS: f64 = 10.0;

/// A number of an agent: its sign and its name, what the `i` beside it says, then its lines.
struct Number {
    sign: Sign,
    name: Text,
    about: Option<Text>,
    lines: Vec<(Option<char>, String)>,
}

pub fn show(form: &mut Form, one: &AgentUsage, cards: &Cards, mine: &mut Hand) {
    let words = form.view.set.words;
    let numbers = numbers(words, one, cards);
    // A sign-in that Boite runs is no conversation: there is nothing to open nor to stop.
    let thread = one.thread_id.parse::<ThreadId>().ok();
    form.card("", |form| {
        let place = form.room(HEAD);
        if form.is_near(place) {
            head(form, one, thread, place);
        }
        let across = if form.wide() < 640.0 { 2 } else { numbers.len() };
        for (nth, row) in numbers.chunks(across).enumerate() {
            let lines = row.iter().map(|one| one.lines.len()).max().unwrap_or_default();
            let tall = NAMED + LINE * lines as f32 + 18.0;
            let place = if nth == 0 { form.room(tall) } else { form.more(tall) };
            if form.is_near(place) {
                let wide = (place.width() - GAP * (across - 1) as f32) / across as f32;
                for (nth, number) in row.iter().enumerate() {
                    let left = place.left() + (wide + GAP) * nth as f32;
                    draw(form, number, Rect::from_min_size(pos2(left, place.top() + 8.0), vec2(wide, tall)));
                }
            }
        }
        if let Some(thread_id) = thread {
            let place = form.room(FOOT);
            if form.is_near(place) {
                stops(form, one, thread_id, place, mine);
            }
        }
    });
}

/// Its logo, its title over its agent and its model, and how it stands.
fn head(form: &mut Form, one: &AgentUsage, thread: Option<ThreadId>, place: Rect) {
    let (view, set, words, theme) = (form.view, form.view.set, form.view.set.words, form.view.set.theme);
    let (middle, mut right) = (place.center().y, place.right());
    let of = view.store.agent(&one.provider_id);
    logo::show(form.ui, set, &one.provider_id, of, pos2(place.left() + 10.0, middle), 20.0);
    form.end_words(&mut right, middle, (None, words.say(STANDS[one.status as usize])), theme.muted);
    let known = thread.and_then(|id| view.store.thread(id)).map(|thread| order::state(thread).0);
    let state = known.or((one.status == ThreadStatus::Running).then_some(State::Works));
    right -= 4.0;
    match state {
        // The page is looked at for a while: nothing turns in it.
        Some(State::Works) => drop(form.ui.painter().circle_filled(pos2(right, middle), 4.0, theme.accent_text)),
        Some(state) => state::mark(form.ui, set, state, pos2(right, middle)),
        None => {}
    }
    right -= 16.0;
    let left = place.left() + 30.0;
    let name = if thread.is_some() { &*one.title } else { words.say(SIGN_IN) };
    let name = set.line(name, Theme::text(Face::Title, TEXT_BODY, theme.foreground), right - left);
    let model = one.model.as_deref().map(|id| {
        let agent = view.store.provider(&one.provider_id);
        let model = agent.and_then(|agent| agent.models.iter().find(|model| model.id == id));
        model.map_or(id, |model| &model.name)
    });
    let under = [Some(of), model].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let under = set.line(under, Theme::text(Face::Text, TEXT_META, theme.muted), right - left);
    let top = middle - (name.size().y + under.size().y + 2.0) / 2.0;
    let below = top + name.size().y + 2.0;
    if let Some(thread) = thread {
        let ground = Rect::from_min_max(pos2(left, top), pos2(right, below + under.size().y));
        let id = form.ui.scope_id().with("open");
        if press(form.ui, id, ground, &one.title, Look::Drawn, theme).clicked() {
            form.orders.push(Order::Show(Shown::Thread(thread)));
        }
        form.ui.painter().galley(pos2(left, top), name, theme.foreground);
    } else {
        form.read(pos2(left, top), name, theme.foreground);
    }
    form.read(pos2(left, below), under, theme.muted);
}

/// What there is to say of one, in the order of the page.
fn numbers(words: &Words, one: &AgentUsage, cards: &Cards) -> Vec<Number> {
    let or = |said: Option<String>| vec![(None, said.unwrap_or_else(|| words.say(UNKNOWN).into()))];
    let of_cpu = one.load_available.cpu.then(|| cpu(words, one.load.cpu_percent));
    let of_memory = one.load_available.memory.then(|| words.weight(one.load.memory_bytes));
    let mut all = vec![Number { sign: Sign::Icon(icon::CPU), name: machine::CPU, about: None, lines: or(of_cpu) }];
    if cards.is_some() {
        let share = super::card(one, cards).map(|percent| cpu(words, percent as f32));
        all.push(Number { sign: Sign::Card, name: machine::GPU, about: Some(GPU_HINT), lines: or(share) });
    }
    all.push(Number { sign: Sign::Memory, name: MEMORY, about: None, lines: or(of_memory) });
    for (sign, name, bytes, about) in
        [(Sign::Icon(icon::DRIVE), DISK, &one.disk, DISK_HINT), (Sign::Network, NETWORK, &one.network, NETWORK_HINT)]
    {
        let is_counted = bytes.coverage != "unavailable";
        let lines = if is_counted { moved(words, bytes) } else { or(None) };
        all.push(Number { sign, name, about: Some(if is_counted { about } else { UNMEASURED }), lines });
    }
    all
}

/// What comes and what goes in a second, then all that was seen.
fn moved(words: &Words, bytes: &Bytes) -> Vec<(Option<char>, String)> {
    let rate = |rate: Option<f64>| {
        rate.map_or_else(|| words.say(UNKNOWN).into(), |rate| format!("{}/s", words.weight(rate.max(0.0) as u64)))
    };
    let seen = bytes.read_bytes.zip(bytes.write_bytes).map(|(read, written)| words.weight(read + written));
    let mut lines = vec![
        (Some(icon::ARROW_DOWN), rate(bytes.read_bytes_per_second)),
        (Some(icon::ARROW_UP), rate(bytes.write_bytes_per_second)),
    ];
    lines.extend(seen.map(|seen| (None, words.fill(OBSERVED, seen))));
    lines
}

fn draw(form: &Form, number: &Number, place: Rect) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let middle = place.top() + 9.0;
    match number.sign {
        Sign::Icon(sign) => {
            let sign = set.icon(sign, 14.0, theme.muted);
            form.ui.painter().galley(pos2(place.left(), middle - sign.size().y / 2.0), sign, theme.muted);
        }
        sign => signs::draw(form.ui.painter(), sign, pos2(place.left() + 7.0, middle), 14.0, theme.muted),
    }
    let name = words.say(number.name);
    let said = set.line(name, Theme::text(Face::Text, TEXT_META, theme.muted), place.width() - 20.0);
    let (left, wide) = (place.left() + 20.0, said.size().x);
    form.read(pos2(left, middle - said.size().y / 2.0), said, theme.muted);
    if let Some(about) = number.about {
        tip::show(form.ui, set, pos2(left + wide, middle), name, &[("", words.say(about))]);
    }
    for (nth, (sign, said)) in number.lines.iter().enumerate() {
        let at = pos2(place.left(), place.top() + NAMED + LINE * nth as f32);
        let ink = if nth == 2 { theme.muted } else { theme.foreground };
        let before = if sign.is_some() { 16.0 } else { 0.0 };
        let said = set.line(&**said, Theme::text(Face::Text, TEXT_META, ink), place.width() - before);
        if let Some(sign) = sign {
            let sign = set.icon(*sign, 12.0, ink);
            form.ui.painter().galley(at + vec2(0.0, (said.size().y - sign.size().y) / 2.0), sign, ink);
        }
        form.read(at + vec2(before, 0.0), said, ink);
    }
}

/// The button that ends all that it runs, which asks first: the answer is not where the question was pressed.
fn stops(form: &mut Form, one: &AgentUsage, thread_id: ThreadId, place: Rect, mine: &mut Hand) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let (middle, mut right, now) = (place.center().y, place.right(), form.ui.input(|input| input.time));
    if mine.stopping.as_ref().is_some_and(|(id, since)| *id == one.thread_id && now < since + ENDS) {
        return form.end_words(&mut right, middle, (None, words.say(STOPPING)), theme.muted);
    }
    if mine.asked.as_ref() != Some(&one.thread_id) {
        if form.end(&mut right, middle, (None, words.say(STOP)), Look::Bare).clicked() {
            mine.asked = Some(one.thread_id.clone());
        }
        return;
    }
    if form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked() {
        mine.asked = None;
    }
    right -= 4.0;
    if form.end_red(&mut right, middle, words.say(STOP)).clicked() {
        form.orders.push(Order::change::<KillTree>(ThreadParams { thread_id }));
        (mine.asked, mine.stopping) = (None, Some((one.thread_id.clone(), now)));
    }
    right -= 4.0;
    let asks = set.line(words.say(ASKS), Theme::text(Face::Text, TEXT_META, theme.foreground), right - place.left());
    form.read(pos2(right - asks.size().x, middle - asks.size().y / 2.0), asks, theme.foreground);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_measured_is_no_zero() {
        let words = Words::of("en");
        let some = Bytes { read_bytes_per_second: Some(2048.0), coverage: "partial".into(), ..Bytes::unknown("") };
        let lines: Vec<_> = moved(words, &some).into_iter().map(|(_, said)| said).collect();
        assert_eq!(lines, [format!("{}/s", words.weight(2048)), "Not available".into()]);
    }
}
