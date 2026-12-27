//! What each machine uses now, and each agent at work on the one that a person chose. It moves every two seconds while a
//! person looks, and costs nothing when nobody does.

use super::{
    machines::MACHINES,
    others::learned,
    resources::{UNKNOWN, cpu},
};
use crate::{
    app::{Order, Reached, Seat, Shown},
    choices,
    form::{Field, Form, hand, keep, sure_button, sure_wide},
    live, logo,
    order::{self, State},
    sheet::{Look, press},
    state,
    store::Store,
    texts::{AGENTS, MACHINE, MEMORY, OF_ALL, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme},
    tip,
    words::Words,
};
use api::{
    Empty, ThreadId,
    resources::{AgentUsage, Bytes, KillTree, Machine, Snapshot, Usage, UsageParams},
    threads::{Thread, ThreadParams, ThreadStatus},
};
use egui::{Id, Rect, pos2};
use std::collections::HashMap;

mod machine;

pub const TITLE: Text = Text("Task manager", "Gestionnaire des tâches");
pub const INTRO: Text = Text(
    "Every connected machine, and the live processes of the one you pick, grouped by agent.",
    "Toutes les machines connectées et les processus actifs de celle que vous choisissez, regroupés par agent.",
);
pub const LOAD: Text = Text("Load of this machine", "Charge de cette machine");
const MACHINES_ON: Text = Text("{} of {all} online", "{} en ligne sur {all}");
const IN_USE: Text = Text("Memory in use", "Mémoire utilisée");
const APART: Text = Text("Switched off or out of reach", "Éteinte ou injoignable");
const FIND: Text = Text("Find an agent", "Trouver un agent");
const NO_MATCH: Text = Text("No matching agents.", "Aucun agent correspondant.");
const BY: Text = Text("Sort by usage", "Trier par consommation");
const SORTS: [Text; 5] = [
    Text("Most memory", "Plus de mémoire"),
    Text("Most CPU", "Plus de CPU"),
    Text("Most GPU", "Plus de GPU"),
    Text("Most disk activity", "Plus d'activité disque"),
    Text("Most network activity", "Plus d'activité réseau"),
];
const DISK: Text = Text("Disk", "Disque");
const NETWORK: Text = Text("Network traffic", "Trafic réseau");
const OBSERVED: Text = Text("Observed: {}", "Observé\u{a0}: {}");
const PARTIAL: Text = Text(
    "This total includes only agents with available measurements.",
    "Ce total comprend seulement les agents dont la consommation peut être mesurée.",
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
const HEAD: f32 = 58.0;
const NUMBERS: f32 = 52.0;

/// What a person looks for among them, and what is first.
#[derive(Clone, Default)]
struct Hand {
    sought: String,
    sort: usize,
    /// The machine whose agents are listed, when it is another than the one in front.
    machine: Option<Seat>,
}

/// How much of a card each agent takes, on a system that says it.
type Cards = Option<HashMap<ThreadId, f64>>;

pub fn show(form: &mut Form) {
    let machines = form.view.machines;
    if machines.is_several() {
        overview(form);
    }
    for (seat, _) in machines.all() {
        form.on(seat, load);
    }
    let id = Id::unique("tasks");
    let mut mine: Hand = hand(form.ui.ctx(), form.view.store, id);
    let front = form.view.seat;
    let seat = mine.machine.filter(|seat| machines.store(*seat).is_some()).unwrap_or(front);
    form.on(seat, |form| {
        let machine = form.view.store.facts.known::<Machine>();
        let cards = machine.and_then(|machine| machine.agent_gpu.as_ref());
        let cards: Cards = cards.map(|all| all.iter().map(|one| (one.thread_id, one.percent)).collect());
        form.card(form.view.set.words.say(AGENTS), |form| {
            if machines.is_several() {
                let all = machines.all().into_iter().map(|(seat, _)| (seat, machines.name(seat).to_string()));
                let words = form.view.set.words;
                if let Some(seat) = form.menu(words.say(MACHINE), "", &all.collect::<Vec<_>>(), seat) {
                    mine.machine = Some(seat);
                }
            }
            if machines.reached(seat) != Reached::Ready && machines.is_several() {
                // Its card above says the same.
                let (said, ink) = (form.view.set.words.say(APART), form.view.set.theme.muted);
                return form.part("away", true, |form| form.note(said, ink));
            }
            live::look::<Usage>(form, UsageParams { watch: true }, Some(UsageParams { watch: false }));
            match form.view.store.facts.of::<Usage>() {
                None => form.wait(),
                Some(Err(reason)) => form.note(reason, form.view.set.theme.danger),
                Some(Ok(all)) => agents(form, &mut mine, all, &cards),
            }
        });
    });
    keep(form.ui.ctx(), form.view.store, id, mine);
}

/// How many machines there are, and what those that answer use together.
fn overview(form: &mut Form) {
    let (words, machines) = (form.view.set.words, form.view.machines);
    let stores: Vec<_> = machines.stores().collect();
    let online = stores.iter().filter(|(seat, _)| machines.reached(*seat) == Reached::Ready);
    // One that waits for the person still has its processes.
    let is_busy = |thread: &&Thread| matches!(thread.status, ThreadStatus::Running | ThreadStatus::Waiting);
    let busy: usize = online.clone().map(|(_, store)| store.threads.iter().filter(is_busy).count()).sum();
    let known = stores.iter().filter_map(|(_, store)| store.facts.known::<Machine>());
    // One that says only its total is in neither.
    let used = known.filter_map(|one| {
        let free = one.memory.available_bytes?;
        Some((one.memory.total_bytes.saturating_sub(free), one.memory.total_bytes))
    });
    let (used, all) = used.fold((0, 0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
    let of = |said: String, all: String| words.fill(OF_ALL, said).replace("{all}", &all);
    form.card("", |form| {
        let said = words.fill(MACHINES_ON, online.count()).replace("{all}", &stores.len().to_string());
        form.fact(words.say(MACHINES), &said);
        form.fact(words.say(AGENTS), &busy.to_string());
        let said = if all == 0 { words.say(UNKNOWN).into() } else { of(words.weight(used), words.weight(all)) };
        form.fact(words.say(IN_USE), &said);
    });
}

/// How busy one of them is.
fn load(form: &mut Form) {
    let (words, machines, seat) = (form.view.set.words, form.view.machines, form.view.seat);
    if !machines.is_several() {
        live::look::<Machine>(form, Empty {}, None);
        return learned::<Machine>(form, LOAD, machine::show);
    }
    form.card(machines.name(seat), |form| match form.view.store.facts.of::<Machine>() {
        _ if machines.reached(seat) != Reached::Ready => form.note(words.say(APART), form.view.set.theme.muted),
        answer => {
            live::look::<Machine>(form, Empty {}, None);
            match answer {
                None => form.wait(),
                Some(Err(reason)) => form.note(reason, form.view.set.theme.danger),
                Some(Ok(now)) => machine::show(form, now),
            }
        }
    });
}

fn agents(form: &mut Form, mine: &mut Hand, all: &Snapshot, cards: &Cards) {
    let words = form.view.set.words;
    if all.agents.is_empty() {
        return form.note(words.say(super::resources::IDLE), form.view.set.theme.muted);
    }
    total(form, &all.agents);
    let sorts = SORTS.iter().enumerate().filter(|(nth, _)| *nth != 2 || cards.is_some());
    let sorts: Vec<_> = sorts.map(|(nth, name)| (nth, words.say(*name).to_string())).collect();
    if let Some(sort) = form.menu(words.say(BY), "", &sorts, mine.sort) {
        mine.sort = sort;
    }
    let field = Field { hint: words.say(FIND), ..Field::default() };
    if let Some(sought) = form.field(words.say(FIND), "", &mine.sought, field) {
        mine.sought = sought;
    } else if let Some(sought) = form.held(words.say(FIND)) {
        mine.sought = sought.into();
    }
    let sought = mine.sought.trim().to_lowercase();
    let store = form.view.store;
    let mut found: Vec<_> = all.agents.iter().filter(|one| is_like(store, one, &sought)).collect();
    found.sort_by(|a, b| amount(b, mine.sort, cards).total_cmp(&amount(a, mine.sort, cards)));
    let sort = mine.sort;
    if found.is_empty() {
        form.note(words.say(NO_MATCH), form.view.set.theme.muted);
    }
    live::rows(
        form,
        Id::unique(("agents", form.view.seat, sort)),
        &mut found,
        |one| one.thread_id.clone(),
        |form, one| {
            form.part(&one.thread_id, true, |form| agent(form, one, cards));
        },
    );
}

fn is_like(store: &Store, one: &AgentUsage, sought: &str) -> bool {
    let agent = store.agent(&one.provider_id);
    let words = [&*one.title, agent, one.model.as_deref().unwrap_or_default()];
    sought.is_empty() || words.iter().any(|word| word.to_lowercase().contains(sought))
}

/// What they are sorted by. One that nobody measured is last.
fn amount(one: &AgentUsage, sort: usize, cards: &Cards) -> f64 {
    let rate = |bytes: &Bytes| match (bytes.read_bytes_per_second, bytes.write_bytes_per_second) {
        (None, None) => -1.0,
        (read, write) => read.unwrap_or_default() + write.unwrap_or_default(),
    };
    match sort {
        1 if one.load_available.cpu => f64::from(one.load.cpu_percent),
        2 => card(one, cards).unwrap_or(-1.0),
        3 => rate(&one.disk),
        4 => rate(&one.network),
        0 if one.load_available.memory => one.load.memory_bytes as f64,
        _ => -1.0,
    }
}

fn card(one: &AgentUsage, cards: &Cards) -> Option<f64> {
    cards.as_ref()?.get(&one.thread_id.parse().ok()?).copied()
}

fn count(words: &Words, agents: usize) -> String {
    let is_one = agents == 1 || words.french && agents == 0;
    format!("{agents} agent{}", if is_one { "" } else { "s" })
}

/// What all of them use, of those that were measured.
fn total(form: &mut Form, all: &[AgentUsage]) {
    let words = form.view.set.words;
    let of_cpu: Vec<_> = all.iter().filter(|one| one.load_available.cpu).map(|one| one.load.cpu_percent).collect();
    let of_memory: Vec<_> =
        all.iter().filter(|one| one.load_available.memory).map(|one| one.load.memory_bytes).collect();
    let used = (!of_cpu.is_empty()).then(|| cpu(words, of_cpu.iter().sum()));
    let held = (!of_memory.is_empty()).then(|| words.weight(of_memory.iter().sum()));
    let or = |said: Option<String>| said.unwrap_or_else(|| words.say(UNKNOWN).into());
    let said = format!("{} {} · {} {}", words.say(machine::CPU), or(used), words.say(MEMORY), or(held));
    if of_cpu.len().min(of_memory.len()) < all.len() {
        form.about(words.say(PARTIAL));
    }
    form.fact(&count(words, all.len()), &said);
}

/// One agent: whose it is and how it stands, then what it uses.
fn agent(form: &mut Form, one: &AgentUsage, cards: &Cards) {
    let (place, numbers) = (form.room(HEAD), form.more(NUMBERS));
    if !form.is_near(place.union(numbers)) {
        return;
    }
    let (view, set, words, theme) = (form.view, form.view.set, form.view.set.words, form.view.set.theme);
    let (middle, mut right) = (place.center().y, place.right());
    let of = view.store.agent(&one.provider_id);
    logo::show(form.ui, set, &one.provider_id, of, pos2(place.left() + 10.0, middle), 20.0);
    // A sign-in that Boite runs is no conversation: there is nothing to open nor to stop.
    let thread = one.thread_id.parse::<ThreadId>().ok();
    let left = place.left() + 30.0;
    if let Some(thread_id) = thread {
        let what = (&*one.title, words.say(STOP));
        let wide = sure_wide(form.ui, set, what);
        if sure_button(form.ui, set, Rect::from_min_max(pos2(right - wide, place.top()), place.max), what) {
            form.orders.push(Order::change::<KillTree>(ThreadParams { thread_id }));
        }
        right -= wide + 12.0;
        if let Some(thread) = view.store.thread(thread_id) {
            stands(form, order::state(thread).0, &mut right, middle);
        }
    }
    let name = if thread.is_some() { &*one.title } else { words.say(SIGN_IN) };
    let name = set.line(name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), right - left - 12.0);
    let under = whose(form, one, thread, of);
    let under = set.line(under, Theme::text(Face::Text, TEXT_META, theme.muted), right - left - 12.0);
    if let Some(thread) = thread {
        let ground = Rect::from_min_max(pos2(left - 6.0, place.top() + 5.0), pos2(right, place.bottom() - 5.0));
        let id = form.ui.scope_id().with("open");
        if press(form.ui, id, ground, &one.title, Look::Bare, theme).clicked() {
            form.orders.push(Order::Show(Shown::Thread(thread)));
        }
    }
    let top = middle - (name.size().y + under.size().y) / 2.0;
    form.ui.painter().galley(pos2(left, top + name.size().y), under, theme.muted);
    form.ui.painter().galley(pos2(left, top), name, theme.foreground);
    uses(form, one, card(one, cards), numbers.with_min_x(left));
}

/// Its agent, its model and its effort.
fn whose(form: &Form, one: &AgentUsage, thread: Option<ThreadId>, of: &str) -> String {
    let store = form.view.store;
    let model = one.model.as_deref().map(|id| {
        let known = store.provider(&one.provider_id).and_then(|agent| agent.models.iter().find(|model| model.id == id));
        known.map_or(id, |model| &model.name).to_string()
    });
    let effort = thread.and_then(|id| store.thread(id)?.effort.as_deref()).map(|id| choices::effort(&form.view, id));
    [Some(of.to_string()), model, effort].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn stands(form: &mut Form, state: State, right: &mut f32, middle: f32) {
    let set = form.view.set;
    if let Some(word) = set.words.state(state) {
        form.end_words(right, middle, (None, word), set.theme.muted);
        *right -= 14.0;
        if state == State::Works {
            // The page is looked at for a while: nothing turns in it.
            form.ui.painter().circle_filled(pos2(*right, middle), 4.0, set.theme.accent_text);
        } else {
            state::mark(form.ui, set, state, pos2(*right, middle));
        }
        *right -= 14.0;
    }
}

/// The numbers side by side, but for those that the system does not give.
fn uses(form: &mut Form, one: &AgentUsage, card: Option<f64>, place: Rect) {
    let words = form.view.set.words;
    let mut all: Vec<(&str, String, Option<Text>)> = Vec::new();
    if one.load_available.cpu {
        all.push((words.say(machine::CPU), cpu(words, one.load.cpu_percent), None));
    }
    all.extend(card.map(|percent| (words.say(machine::GPU), cpu(words, percent as f32), Some(GPU_HINT))));
    if one.load_available.memory {
        all.push((words.say(MEMORY), words.weight(one.load.memory_bytes), None));
    }
    for (name, bytes, hint) in [(DISK, &one.disk, DISK_HINT), (NETWORK, &one.network, NETWORK_HINT)] {
        all.extend(rates(words, bytes).map(|said| (words.say(name), said, Some(hint))));
    }
    let (set, theme) = (form.view.set, form.view.set.theme);
    // Disk and network say more than the others.
    let part = place.width() / 7.0;
    let mut left = place.left();
    for (name, said, hint) in all {
        let wide = if said.contains('↓') { part * 2.0 } else { part };
        let name_line = set.line(name, Theme::text(Face::Text, TEXT_META, theme.muted), wide - tip::ROOM);
        let said = set.line(said, Theme::text(Face::Text, TEXT_META, theme.foreground), wide - 8.0);
        let (after, tall) = (left + name_line.size().x, name_line.size().y);
        form.read(pos2(left, place.top()), name_line, theme.muted);
        if let Some(hint) = hint {
            let bytes = if name == words.say(DISK) { &one.disk } else { &one.network };
            let seen = observed(words, bytes).filter(|_| hint.0 != GPU_HINT.0);
            let seen = seen.map_or_else(String::new, |seen| format!(" {seen}"));
            let whole = format!("{}{seen}", words.say(hint));
            tip::show(form.ui, set, pos2(after, place.top() + tall / 2.0), name, &[("", &whole)]);
        }
        form.read(pos2(left, place.top() + tall + 2.0), said, theme.foreground);
        left += wide;
    }
}

/// What comes and goes in a second.
fn rates(words: &Words, bytes: &Bytes) -> Option<String> {
    let rate = |sign, rate: Option<f64>| Some(format!("{sign} {}/s", words.weight(rate?.max(0.0) as u64)));
    let both: Vec<_> = [rate('↓', bytes.read_bytes_per_second), rate('↑', bytes.write_bytes_per_second)]
        .into_iter()
        .flatten()
        .collect();
    (!both.is_empty()).then(|| both.join("  "))
}

fn observed(words: &Words, bytes: &Bytes) -> Option<String> {
    Some(words.fill(OBSERVED, words.weight(bytes.read_bytes? + bytes.write_bytes?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_measured_is_no_zero() {
        let words = Words::of("en");
        assert_eq!(rates(words, &Bytes::unknown("")), None);
        let some = Bytes { read_bytes_per_second: Some(2048.0), ..Bytes::unknown("") };
        assert!(rates(words, &some).is_some_and(|said| said.starts_with('↓') && !said.contains('↑')));
        let agent = |cpu: bool| AgentUsage {
            thread_id: "login:one".into(),
            title: String::new(),
            provider_id: "one".into(),
            model: None,
            status: ThreadStatus::Idle,
            project_id: None,
            parent_thread_id: None,
            load: Default::default(),
            load_available: api::resources::Known { cpu, memory: false },
            disk: Bytes::unknown(""),
            network: Bytes::unknown(""),
        };
        assert!(amount(&agent(true), 1, &None) > amount(&agent(false), 1, &None), "after one that rests");
    }
}
