//! What each machine uses now, and each agent at work on the one that a person chose. It moves every two seconds while a
//! person looks, and costs nothing when nobody does.

use super::{
    machines::MACHINES,
    resources::{IDLE, UNKNOWN, cpu},
};
use crate::{
    app::{HOME, Order, Reached, Seat},
    form::{Field, Form, PAD, hand, keep},
    live,
    sheet::{Look, icon_button, press},
    store::Store,
    texts::{AGENTS, MEMORY, OF_ALL, REFRESH, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    tip,
    words::Words,
};
use api::{
    Empty, ThreadId,
    resources::{AgentUsage, Bytes, Machine, Snapshot, Usage, UsageParams},
};
use egui::{Id, Sense, StrokeKind, pos2, vec2};
use std::collections::HashMap;

mod agent;
mod machine;
mod signs;

pub const TITLE: Text = Text("Task manager", "Gestionnaire des tâches");
pub const INTRO: Text = Text(
    "Every connected machine, and the live processes of the one you pick, grouped by agent.",
    "Toutes les machines connectées et les processus actifs de celle que vous choisissez, regroupés par agent.",
);
const ONLINE: [Text; 2] = [
    Text("{} of {all} machine online", "{} machine en ligne sur {all}"),
    Text("{} of {all} machines online", "{} machines en ligne sur {all}"),
];
const IN_USE: Text = Text("Memory in use", "Mémoire utilisée");
const LIVE: Text = Text("Updated every 2 seconds", "Actualisé toutes les 2 secondes");
const PAUSED: Text = Text("Updates paused", "Actualisation en pause");
const AWAY: Text = Text("Machine disconnected", "Machine déconnectée");
const LOADING: Text = Text("Reading agent usage", "Lecture de la consommation des agents");
const APART: Text = Text("Switched off or out of reach", "Éteinte ou inaccessible");
const CONNECTING: Text = Text("Connecting", "Connexion en cours");
const FAILED: Text =
    Text("The load of this machine could not be read.", "Impossible de lire la charge de cette machine.");
const PICKS: Text = Text("Show the agents on {}", "Afficher les agents sur {}");
const AGENTS_ON: Text = Text("Agents on {}", "Agents sur {}");
const FIND: Text = Text("Find an agent", "Trouver un agent");
const CLEAR: Text = Text("Clear the search", "Effacer la recherche");
const NO_MATCH: Text = Text("No matching agents.", "Aucun agent correspondant.");
const BY: Text = Text("Sort by usage", "Trier par consommation");
const SORTS: [Text; 5] = [
    Text("Most memory", "Plus de mémoire"),
    Text("Most CPU", "Plus de CPU"),
    Text("Most GPU", "Plus de GPU"),
    Text("Most disk activity", "Plus d'activité disque"),
    Text("Most network activity", "Plus d'activité réseau"),
];
const PARTIAL: Text = Text(
    "This total includes only agents with available measurements.",
    "Ce total comprend seulement les agents dont la consommation peut être mesurée.",
);
/// The size of a total.
const TOTAL: f32 = 20.0;
/// The narrowest card of a machine, and the page under which each has a row of its own.
const LEAST: f32 = 260.0;
const NARROW: f32 = 720.0;

/// What a person looks for among them, what is first, and what they are ending.
#[derive(Clone, Default)]
struct Hand {
    sought: String,
    sort: usize,
    /// The machine whose agents are listed, when it is another than the one in front.
    machine: Option<Seat>,
    /// The agent that would end if its person says so once more.
    asked: Option<String>,
    /// The one that was told to end, and when.
    stopping: Option<(String, f64)>,
}

/// How much of a card each agent takes, on a system that says it.
type Cards = Option<HashMap<ThreadId, f64>>;

pub fn show(form: &mut Form) {
    let machines = form.view.machines;
    let id = Id::unique("tasks");
    let mut mine: Hand = hand(form.ui.ctx(), form.view.store, id);
    let seat = mine.machine.filter(|seat| machines.store(*seat).is_some()).unwrap_or(form.view.seat);
    overview(form, seat);
    cards(form, seat, &mut mine);
    form.on(seat, |form| {
        if machines.reached(seat) == Reached::Ready {
            live::look::<Usage>(form, UsageParams { watch: true }, Some(UsageParams { watch: false }));
        }
        agents(form, &mut mine);
    });
    keep(form.ui.ctx(), form.view.store, id, mine);
}

/// How many agents are at work on a machine.
fn busy(store: &Store) -> usize {
    store.threads.iter().filter(|thread| thread.load.is_some_and(|load| load.processes > 0)).count()
}

/// How many machines there are, how many agents are at work on them and what they use together.
fn overview(form: &mut Form, seat: Seat) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let machines = form.view.machines;
    let stores: Vec<_> = machines.stores().collect();
    let online = stores.iter().filter(|(seat, _)| machines.reached(*seat) == Reached::Ready).count();
    let at_work: usize = stores.iter().map(|(_, store)| busy(store)).sum();
    let known = stores.iter().filter_map(|(_, store)| store.facts.known::<Machine>());
    // One that says only its total is in neither.
    let used = known.filter_map(|one| {
        let free = one.memory.available_bytes?;
        Some((one.memory.total_bytes.saturating_sub(free), one.memory.total_bytes))
    });
    let (used, all) = used.fold((0, 0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
    let of = words.fill(OF_ALL, words.weight(used)).replace("{all}", &words.weight(all));
    // In English the word goes with how many there are, in French with how many answer.
    let is_many = if words.french { online > 1 } else { stores.len() != 1 };
    let under = words.fill(ONLINE[usize::from(is_many)], online).replace("{all}", &stores.len().to_string());
    let totals = [
        (words.say(MACHINES), stores.len().to_string(), under),
        (words.say(AGENTS), at_work.to_string(), String::new()),
        (words.say(IN_USE), if all == 0 { words.say(UNKNOWN).into() } else { of }, String::new()),
    ];
    let usage = machines.store(seat).and_then(|store| store.facts.of::<Usage>());
    let (said, ink) = match usage {
        _ if machines.reached(seat) != Reached::Ready => (AWAY, theme.muted),
        Some(Err(_)) => (PAUSED, theme.muted),
        None => (LOADING, theme.muted),
        Some(Ok(_)) => (LIVE, theme.success),
    };
    let said = set.line(words.say(said), Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
    form.card("", |form| {
        let small = |text: &str| set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        let mut place = form.room(80.0);
        let mut left = place.left();
        for (name, value, under) in totals {
            let value = set.line(value, Theme::text(Face::Title, TOTAL, theme.foreground), f32::INFINITY);
            let (name, under) = (small(name), small(&under));
            let wide = name.size().x.max(value.size().x).max(under.size().x);
            if left > place.left() && left + wide > place.right() {
                place = form.more(60.0);
                left = place.left();
            }
            let mut at = pos2(left, place.top() + 4.0);
            for (galley, ink) in [(name, theme.muted), (value, theme.foreground), (under, theme.muted)] {
                let below = galley.size().y + 4.0;
                if galley.size().x > 0.0 {
                    form.read(at, galley, ink);
                }
                at.y += below;
            }
            left += wide + 24.0;
        }
        // Beside them, or on a line of its own where they leave no room.
        let wide = said.size().x + 12.0;
        let line = if left + wide > place.right() { form.more(28.0).with_max_x(place.left() + wide) } else { place };
        signs::dot(form.ui.painter(), line.right() - wide, line.center().y, ink);
        form.read(pos2(line.right() - said.size().x, line.center().y - said.size().y / 2.0), said, theme.muted);
    });
    form.ui.add_space(8.0);
}

/// A card for each machine, this computer first. Where there are several, a press on one lists its agents.
fn cards(form: &mut Form, seat: Seat, mine: &mut Hand) {
    let (words, theme, machines) = (form.view.set.words, form.view.set.theme, form.view.machines);
    let mut all: Vec<_> = machines.all().into_iter().map(|(seat, _)| seat).collect();
    all.sort_by_key(|seat| *seat != HOME);
    let wide = form.ui.available_width();
    let least = if wide < NARROW { wide } else { LEAST };
    let places = form.cells(all.len(), (least, all.len(), false), |form, nth| {
        form.on(all[nth], |form| {
            let reached = machines.reached(all[nth]);
            if reached != Reached::Ready {
                let why = if reached == Reached::Connecting { CONNECTING } else { APART };
                return machine::show(form, &machine::Now::Not(words.say(why)), None);
            }
            live::look::<Machine>(form, Empty {}, None);
            let now = match form.view.store.facts.of::<Machine>() {
                None => machine::Now::Waits,
                Some(Err(_)) => machine::Now::Not(words.say(FAILED)),
                Some(Ok(now)) => machine::Now::Known(now),
            };
            machine::show(form, &now, Some(&*count(words, busy(form.view.store))));
        });
    });
    for (one, place) in all.into_iter().zip(places).filter(|_| machines.is_several()) {
        let name = words.fill(PICKS, machines.name(one));
        let pressed = press(form.ui, form.ui.scope_id().with(("machine", one)), place, &name, Look::Drawn, theme);
        form.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_selected(one == seat));
        let edge = if one == seat { Some(theme.muted) } else { pressed.hovered().then_some(theme.edge) };
        if let Some(edge) = edge {
            form.ui.painter().rect_stroke(place, RADIUS_LG, Theme::hairline(edge), StrokeKind::Inside);
        }
        if pressed.clicked() {
            (mine.machine, mine.asked) = (Some(one), None);
        }
    }
    form.ui.add_space(12.0);
}

/// Those of one machine: what they use together, the ones that are looked for, and each on its card.
fn agents(form: &mut Form, mine: &mut Hand) {
    let (view, words, theme) = (form.view, form.view.set.words, form.view.set.theme);
    let machine = view.store.facts.known::<Machine>();
    let of_cards = machine.and_then(|machine| machine.agent_gpu.as_ref());
    let of_cards: Cards = of_cards.map(|all| all.iter().map(|one| (one.thread_id, one.percent)).collect());
    let is_there = view.machines.reached(view.seat) == Reached::Ready;
    let answer = view.store.facts.of::<Usage>().filter(|_| is_there);
    heading(form, answer.and_then(Result::ok));
    toolbar(form, mine, of_cards.is_some());
    let all = match answer {
        Some(Ok(all)) => all,
        Some(Err(reason)) => {
            form.card("", |form| {
                form.note(reason, theme.danger);
                if form.button("", "", words.say(REFRESH), Look::Outline) {
                    form.orders.push(Order::learn::<Usage>(UsageParams { watch: true }));
                }
            });
            return;
        }
        None => return form.card("", |form| form.note(words.say(if is_there { LOADING } else { AWAY }), theme.muted)),
    };
    let sought = mine.sought.trim().to_lowercase();
    let mut found: Vec<_> = all.agents.iter().filter(|one| is_like(view.store, one, &sought)).collect();
    let sort = mine.sort;
    let amount = |one: &AgentUsage| amount(one, sort, &of_cards);
    found.sort_by(|a, b| amount(b).total_cmp(&amount(a)).then_with(|| a.title.cmp(&b.title)));
    if found.is_empty() {
        let none = if all.agents.is_empty() { IDLE } else { NO_MATCH };
        return form.card("", |form| form.note(words.say(none), theme.muted));
    }
    live::rows(
        form,
        Id::unique(("agents", view.seat, sort)),
        &mut found,
        |one| one.thread_id.clone(),
        |form, one| form.part(&one.thread_id, true, |form| agent::show(form, one, &of_cards, mine)),
    );
}

/// Whose agents they are, and what those that were measured use together.
fn heading(form: &mut Form, all: Option<&Snapshot>) {
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 21.0), Sense::hover()).0;
    form.ui.add_space(12.0);
    let name = words.fill(AGENTS_ON, form.view.machines.name(form.view.seat));
    let name = set.line(name, Theme::text(Face::Title, TEXT_BODY, theme.foreground), place.width());
    let mut left = place.left() + name.size().x + 16.0;
    form.read(place.left_center() - vec2(0.0, name.size().y / 2.0), name, theme.foreground);
    let Some(all) = all.map(|all| &all.agents).filter(|all| !all.is_empty()) else { return };
    let of_cpu: Vec<_> = all.iter().filter(|one| one.load_available.cpu).map(|one| one.load.cpu_percent).collect();
    let of_memory = all.iter().filter(|one| one.load_available.memory).map(|one| one.load.memory_bytes);
    let of_memory: Vec<_> = of_memory.collect();
    let used = (!of_cpu.is_empty()).then(|| cpu(words, of_cpu.iter().sum()));
    let held = (!of_memory.is_empty()).then(|| words.weight(of_memory.iter().sum()));
    for (name, said, count) in [(machine::CPU, used, of_cpu.len()), (MEMORY, held, of_memory.len())] {
        let said = said.unwrap_or_else(|| words.say(UNKNOWN).into());
        let said = format!("{} {said}", words.say(name));
        let said = set.line(said, Theme::text(Face::Text, TEXT_META, theme.muted), place.right() - left);
        let wide = said.size().x;
        form.read(pos2(left, place.center().y - said.size().y / 2.0), said, theme.muted);
        left += wide;
        if count > 0 && count < all.len() {
            tip::show(form.ui, set, pos2(left, place.center().y), words.say(name), &[("", words.say(PARTIAL))]);
            left += tip::ROOM;
        }
        left += 12.0;
    }
}

/// What a person looks for among them, and what is first.
fn toolbar(form: &mut Form, mine: &mut Hand, has_cards: bool) {
    let (set, words) = (form.view.set, form.view.set.words);
    let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 40.0), Sense::hover()).0;
    form.ui.add_space(16.0);
    let (mut right, middle) = (place.right(), place.center().y);
    let sorts = SORTS.iter().enumerate().filter(|(nth, _)| *nth != 2 || has_cards);
    let sorts: Vec<_> = sorts.map(|(nth, name)| (nth, words.say(*name).to_string())).collect();
    if mine.sort == 2 && !has_cards {
        mine.sort = 0;
    }
    if let Some(sort) = form.end_menu(&mut right, middle, words.say(BY), &sorts, mine.sort) {
        mine.sort = sort;
    }
    let (find, field) = (words.say(FIND), place.with_max_x(right));
    let look = Field { hint: words.say(FIND), sign: Some(icon::SEARCH), ..Field::default() };
    if let Some(sought) = form.write(field, find, &mine.sought, look) {
        mine.sought = sought;
    } else if let Some(sought) = form.held(find) {
        mine.sought = sought.into();
    }
    let clear = field.right_center() - vec2(PAD, 0.0);
    if !mine.sought.is_empty() && icon_button(form.ui, set, clear, icon::CLOSE, 14.0, words.say(CLEAR), true) {
        form.forget(find);
        mine.sought.clear();
        form.take(find);
    }
}

fn is_like(store: &Store, one: &AgentUsage, sought: &str) -> bool {
    let agent = store.agent(&one.provider_id);
    let words = [&*one.title, agent, &one.provider_id, one.model.as_deref().unwrap_or_default()];
    sought.is_empty() || words.join(" ").to_lowercase().contains(sought)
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

#[cfg(test)]
mod tests {
    use super::*;
    use api::threads::ThreadStatus;

    #[test]
    fn one_that_nobody_measured_is_after_one_that_rests() {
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
        assert!(amount(&agent(true), 1, &None) > amount(&agent(false), 1, &None));
    }
}
