//! A mochi that goes to live on another machine of the group. What goes there and what stays is said before. One at work
//! leaves once its turn is over, and a person can keep it until then.

mod report;

use super::Here;
use crate::{
    app::{Order, View},
    ask::Ask,
    desk::sure::Sure,
    form::Form,
    menu,
    pages::roster,
    sheet::Look,
    store::{News, Store},
    texts::{CANCEL_MOVE, MACHINE, MOVE_LATER, Text},
    theme::icon,
    words::Words,
};
use api::{
    Cancelled, Empty, MochiId, Problem, RequestId, code,
    group::{self, Group, Machine},
    mochis::{Get, MochiParams, Profile, Standing, State},
    moves::{CancelMochi, Leaving, MochiMoveParams, MoveMochi, Preview, PreviewMochi, PreviewParams, QueueMochi},
};
use egui::{Ui, containers::menu::SubMenu};
use std::collections::{HashMap, HashSet};

const HINT: Text = Text(
    "Where it lives. Pick another machine of the group to move it there.",
    "Là où il vit. Choisissez une autre machine du groupe pour l'y déplacer.",
);
const ITEM: Text = Text("Move to a machine", "Déplacer vers une machine");
const MOVES: Text = Text("Moving", "Déplacement");
const MOVE: Text = Text("Move", "Déplacer");
const LEAVES: Text = Text("Moves to {} after this turn", "Part sur {} après ce tour");
const TOO_LATE: Text = Text(
    "{} is already on its way: the move can no longer be cancelled.",
    "{} est déjà en route\u{a0}: le déplacement ne peut plus être annulé.",
);
const IN_A_TURN: Text = Text(
    "{} is in the middle of a turn. Move it once it is done.",
    "{} est en plein tour. Déplacez-le une fois qu'il a fini.",
);
const AT_WORK: &str = "turn-in-flight";
/// After a refusal for one of these the same move can still end well.
const GOES_ON: [&str; 5] = ["unreachable", "moving", AT_WORK, "unread-answer", "facts-arriving"];

/// One that a person wants to go somewhere.
#[derive(Clone, Debug)]
pub struct Trip {
    id: MochiId,
    name: String,
    core_id: String,
    /// The machine it goes to and the one it leaves, by the names they have in this window, and what each runs.
    machine: String,
    source: String,
    os: [Option<String>; 2],
    /// It is at work: it leaves once that is over.
    later: bool,
    /// Something wakes it, which stays.
    wakes: bool,
}

#[derive(Clone, Debug)]
pub enum Wish {
    /// To see what would go, and be asked.
    Ask(Trip),
    Go(Trip),
    /// That the one of this name stays.
    Stay(Leaving, String),
}

/// What the core said of one.
pub enum Heard {
    Seen(Trip, Result<Preview, Problem>),
    Went(Trip, Option<Problem>),
    Stays(Leaving, String, Result<Cancelled, Problem>),
}

#[derive(Default)]
pub struct Moves {
    /// Those of which something is asked that the core did not answer yet.
    now: HashSet<MochiId>,
    /// What names a move that did not end, by who goes where: asked again, it is the same one.
    requests: HashMap<(MochiId, String), String>,
}

/// Does what a person wants of one.
pub fn grant(store: &mut Store, wish: Wish) -> Option<Order> {
    let (Wish::Ask(Trip { id, .. }) | Wish::Go(Trip { id, .. }) | Wish::Stay(Leaving { agent_id: id, .. }, _)) = &wish;
    if !store.moves.now.insert(*id) {
        return None;
    }
    Some(match wish {
        Wish::Ask(trip) => {
            let params = PreviewParams { agent_id: trip.id, machine: Some(trip.core_id.clone()) };
            hears::<PreviewMochi>(params, move |seen| Heard::Seen(trip.clone(), seen))
        }
        Wish::Go(trip) => send(store, trip),
        Wish::Stay(leaving, name) => {
            let params = MochiParams { agent_id: leaving.agent_id };
            hears::<CancelMochi>(params, move |stays| Heard::Stays(leaving.clone(), name.clone(), stays))
        }
    })
}

fn hears<M: api::Method<Params: Clone + Sync>>(
    params: M::Params,
    heard: impl Fn(Result<M::Answer, Problem>) -> Heard + Clone + Send + Sync + 'static,
) -> Order {
    Order::Ask(Ask::of::<M>(params, move |answer| News::Goes(Box::new(heard(answer)))))
}

fn send(store: &mut Store, trip: Trip) -> Order {
    let request = store.moves.requests.entry((trip.id, trip.core_id.clone()));
    let request_id = Some(request.or_insert_with(|| RequestId::new().to_string()).clone());
    let params = MochiMoveParams { agent_id: trip.id, machine: trip.core_id.clone(), request_id };
    if trip.later {
        return hears::<QueueMochi>(params, move |waits| Heard::Went(trip.clone(), waits.err()));
    }
    hears::<MoveMochi>(params, move |went| Heard::Went(trip.clone(), went.err()))
}

fn reason(problem: &Problem) -> Option<&str> {
    problem.data.as_ref()?.get("reason")?.as_str()
}

/// What comes of an answer of the core.
pub fn hear(words: &Words, store: &mut Store, heard: Heard) -> Option<Order> {
    match heard {
        Heard::Seen(trip, seen) => {
            store.moves.now.remove(&trip.id);
            if let Some(why) = seen.as_ref().ok().and_then(|seen| seen.problem.as_ref()) {
                let name = &trip.name;
                let why = words.either(format!("{name} cannot move: {why}"), {
                    format!("{name} ne peut pas être déplacé\u{a0}: {why}")
                });
                store.problems.say(why);
                return None;
            }
            // One whose core cannot say what goes is told of what always does.
            let said = report::lines(words, &trip, seen.ok().as_ref());
            let title = words.either(format!("Move {} to {}?", trip.name, trip.machine), {
                format!("Déplacer {} vers {}\u{a0}?", trip.name, trip.machine)
            });
            let does = if trip.later { MOVE_LATER } else { MOVE };
            Some(Order::Sure(Box::new(Sure::of(title, said.join("\n\n"), does, Order::Goes(Box::new(Wish::Go(trip)))))))
        }
        Heard::Went(trip, problem) => {
            // It began to work since it was asked: it leaves after that.
            let busy = problem.as_ref().and_then(reason) == Some(AT_WORK);
            if busy && !trip.later && has(store, "botMoveQueue") {
                return Some(send(store, Trip { later: true, ..trip }));
            }
            store.moves.now.remove(&trip.id);
            let is_over = problem.as_ref().is_none_or(|problem| {
                [code::REFUSED, code::INVALID_PARAMS, code::NOT_FOUND].contains(&problem.code)
                    && !reason(problem).is_some_and(|reason| GOES_ON.contains(&reason))
            });
            if is_over {
                store.moves.requests.remove(&(trip.id, trip.core_id));
            }
            let why = problem.map(|problem| if busy { words.fill(IN_A_TURN, trip.name) } else { problem.message });
            why.into_iter().for_each(|why| store.problems.say(why));
            None
        }
        Heard::Stays(leaving, name, stays) => {
            store.moves.now.remove(&leaving.agent_id);
            match stays {
                // It may have been sent once, unheard: the next move there goes on with that one.
                Ok(Cancelled { cancelled: true }) => {
                    store.moves.requests.insert((leaving.agent_id, leaving.machine), leaving.request_id);
                }
                Ok(_) => store.problems.say(words.fill(TOO_LATE, name)),
                Err(problem) => store.problems.say(problem.message),
            }
            None
        }
    }
}

fn has(store: &Store, feature: &str) -> bool {
    store.features.get(feature) == Some(&true.into())
}

/// The group of this machine, when one of its mochis has somewhere to go.
fn group<'a>(view: &View<'a>) -> Option<&'a Group> {
    let group = view.store.facts.known::<group::Get>()?.as_ref()?;
    (has(view.store, "botMove") && group.cores.iter().any(|one| one.core_id != group.own)).then_some(group)
}

/// Every machine by its name, the one it lives on first. Two that have the same name are told apart by their place.
fn machines<'a>(view: &View, group: &'a Group) -> Vec<(&'a str, String)> {
    let mut cores: Vec<_> = group.cores.iter().collect();
    cores.sort_by_key(|one| one.core_id != group.own);
    let names: Vec<_> = cores.iter().map(|one| roster::called(view, one)).collect();
    let tells = |(place, one): (usize, &&'a Machine)| {
        let same = names[..place].iter().filter(|name| **name == names[place]).count();
        let name = if same == 0 { names[place].clone() } else { format!("{} ({})", names[place], same + 1) };
        (&*one.core_id, name)
    };
    cores.iter().enumerate().map(tells).collect()
}

fn named(view: &View, group: &Group, id: &str) -> Option<String> {
    machines(view, group).into_iter().find(|(one, _)| *one == id).map(|(_, name)| name)
}

/// Where it goes once its turn is over, while it waits for that.
pub fn leaves(view: &View, leaving: &Leaving) -> String {
    let known = view.store.facts.known::<group::Get>().and_then(Option::as_ref);
    let name = known.and_then(|group| named(view, group, &leaving.machine));
    view.set.words.fill(LEAVES, name.unwrap_or_else(|| leaving.machine.clone()))
}

fn trip(view: &View, profile: &Profile, group: &Group, to: &str) -> Option<Wish> {
    let store = view.store;
    let known = store.facts.known::<Get>()?;
    let state = known.status.iter().find(|status| status.agent_id == profile.id).map(|status| status.state);
    let at_work = matches!(state, Some(State::Working | State::Queued | State::Waiting));
    let find = |id: &str| group.cores.iter().find(|one| one.core_id == id);
    let (there, own) = (find(to)?, find(&group.own));
    let wakes = known.triggers.iter().any(|trigger| trigger.own.agent_id == profile.id)
        || known.mailboxes.iter().any(|mailbox| mailbox.agent_id == profile.id);
    Some(Wish::Ask(Trip {
        id: profile.id,
        name: profile.own.name.clone(),
        core_id: there.core_id.clone(),
        machine: named(view, group, to)?,
        source: named(view, group, &group.own).unwrap_or_else(|| store.machine.clone()),
        os: [own.and_then(|own| own.os.clone()), there.os.clone()],
        later: at_work && has(store, "botMoveQueue"),
        wakes,
    }))
}

/// The line of its settings that says where it lives, and moves it.
pub fn row(form: &mut Form, here: &Here) {
    let (words, view) = (form.view.set.words, form.view);
    let Some(group) = group(&view) else {
        form.about(words.say(HINT));
        return form.fact(words.say(MACHINE), &view.store.machine);
    };
    let is_asked = view.store.moves.now.contains(&here.profile.id);
    let leaving = here.status.and_then(|status| status.leaving.as_ref());
    let leaves = leaving.map(|leaving| leaves(&view, leaving));
    form.part("machine", !is_asked, |form| {
        form.about(words.say(HINT));
        form.lock(leaves.clone().or_else(|| is_asked.then(|| words.say(MOVES).into())));
        let chosen = form.menu(words.say(MACHINE), "", &machines(&view, group), &*group.own);
        let trip = chosen.and_then(|to| trip(&view, here.profile, group, to));
        form.orders.extend(trip.map(|wish| Order::Goes(Box::new(wish))));
    });
    if let Some((leaving, leaves)) = leaving.zip(leaves)
        && form.button(&leaves, "", words.say(CANCEL_MOVE), Look::Outline)
    {
        form.orders.push(stay(leaving, here.profile));
    }
}

fn stay(leaving: &Leaving, profile: &Profile) -> Order {
    Order::Goes(Box::new(Wish::Stay(leaving.clone(), profile.own.name.clone())))
}

/// The lines of its menu that send it to one of the other machines, or keep it here.
pub fn items(ui: &mut Ui, view: &View, profile: &Profile, orders: &mut Vec<Order>) {
    let (set, words, facts) = (view.set, view.set.words, &view.store.facts);
    let status = facts.known::<Get>().and_then(|all| all.status.iter().find(|status| status.agent_id == profile.id));
    if let Some(leaving) = status.and_then(|status| status.leaving.as_ref()) {
        if menu::told(ui, set, icon::CLOSE, words.say(CANCEL_MOVE), &leaves(view, leaving)) {
            orders.push(stay(leaving, profile));
        }
        return;
    }
    if facts.of::<group::Get>().is_none() && menu::opens(ui, ("group", profile.id)) {
        orders.push(Order::learn::<group::Get>(Empty {}));
    }
    let Some(group) = group(view).filter(|_| profile.own.status != Standing::Archived) else { return };
    ui.add_enabled_ui(!view.store.moves.now.contains(&profile.id), |ui| {
        let to = menu::more(ui, set, icon::MOVE, words.say(ITEM));
        SubMenu::new().show(ui, &to, |ui| {
            for (id, name) in machines(view, group).into_iter().filter(|(id, _)| *id != group.own) {
                if menu::item(ui, set, icon::LAPTOP, &name) {
                    orders.extend(trip(view, profile, group, id).map(|wish| Order::Goes(Box::new(wish))));
                }
            }
        });
    });
}
