//! Where a conversation can go: to another project, to a project made of its own folder, to another machine, or in the
//! hands of a mochi.

use super::{LINE, To, item, lines, more, opens, rule, tall, told};
use crate::{
    app::{Order, View},
    texts::{CANCEL_MOVE, Text},
    theme::icon,
    words::Words,
};
use api::{
    Empty, group,
    mochis::{Entrust, EntrustParams, Get},
    moves::{self, MachineMove, MoveCancel, ToMachine, ToMachineParams},
    projects::{Project, ProjectKind},
    threads::{Thread, ThreadParams},
};
use chrono::NaiveDate;
use egui::{Ui, containers::menu::SubMenu};
use std::{borrow::Cow, path::Path};

const MOVE: Text = Text("Move to a project", "Déplacer vers un projet");
const EITHER: Text = Text("Move to a project or a mochi", "Déplacer vers un projet ou un mochi");
const FOLDER: Text = Text("Folder and branch", "Dossier et branche");
const PUT_AWAY: Text = Text("{} (archived)", "{} (archivé)");
const MAKE: Text = Text("Make its folder a project", "Faire de son dossier un projet");
const AWAY: Text = Text("Move to another machine", "Déplacer vers une autre machine");
const LOOKING: Text = Text("Looking for matching projects", "Recherche des projets correspondants");
const NOWHERE: Text =
    Text("No other machine can receive this project", "Aucune autre machine ne peut recevoir ce projet");
const SEND: Text = Text("Move conversation", "Déplacer la conversation");
const CARRIED: Text = Text(
    "Boite carries the Git work and recent conversation. If a turn is running, the move waits for it to finish. Sending another message cancels a waiting move.",
    "Boite transfère le travail Git et les échanges récents. Si un tour est en cours, le déplacement attend sa fin. Envoyer un nouveau message pendant cette attente annule le déplacement.",
);
const TO_PROJECT: Text = Text("Moves to {} after this turn", "Passe dans {} après ce tour");
const WAITING: Text = Text("Moves to {} when this turn ends", "Passe sur {} à la fin de ce tour");
const MOVING: Text = Text("Moving the conversation and work to {}", "Transfert des échanges et du travail vers {}");
const CONFIRMING: Text = Text("Waiting for {} to confirm the move", "En attente de la confirmation de {}");
const MOVED: Text = Text("This conversation continues on {}", "Cette conversation continue sur {}");
const FAILED: Text = Text("Could not move to {}", "Déplacement vers {} impossible");
const ENTRUST: Text = Text("Give to a mochi", "Confier à un mochi");
const HELD: Text = Text("Handled by {}", "Confié à {}");
const TAKE_BACK: Text = Text("Take it back", "Reprendre la main");
/// The words of a title that name a project, and the letters they may have.
const NAME: (usize, usize) = (6, 60);

/// The lines that send it somewhere, then where it works. One that is on its way already has only the one that stops it.
pub(super) fn elsewhere(
    ui: &mut Ui,
    view: &View,
    thread: &Thread,
    orders: &mut Vec<Order>,
    place: impl FnOnce(&mut Ui, &mut Vec<Order>),
) {
    let set = view.set;
    let stops = match (&thread.pending_move, &thread.machine_move) {
        (Some(_), _) => Some(Order::tell::<MoveCancel>(ThreadParams { thread_id: thread.id })),
        (_, Some(MachineMove::Waiting { .. })) => {
            Some(Order::tell::<moves::Cancel>(ThreadParams { thread_id: thread.id }))
        }
        _ => None,
    };
    let said = going(set.words, thread);
    let mut own = None;
    if let Some((order, said)) = stops.zip(said) {
        if told(ui, set, icon::CLOSE, set.words.say(CANCEL_MOVE), &said) {
            orders.push(order);
        }
    } else if !leaves(thread) {
        own = thread.project_id.and_then(|id| view.store.project(id)).filter(|_| moves_at_all(thread));
        if own.is_some() {
            to_machine(ui, view, thread, orders);
        }
    }
    let mochis = own.is_some() && takes_mochis(view, thread);
    let projects = own.is_some() && others(view, thread).next().is_some();
    let name = match (projects, mochis) {
        (true, true) => EITHER,
        (true, false) => MOVE,
        (false, true) => ENTRUST,
        (false, false) => FOLDER,
    };
    let to = more(ui, set, if projects || mochis { icon::MOVE } else { icon::FOLDER }, set.words.say(name));
    SubMenu::new().show(ui, &to, |ui| {
        if let Some(project) = own {
            to_mochi(ui, view, (thread, projects), orders);
            // By itself it needs no line of its own.
            if projects && mochis {
                let to = more(ui, set, icon::MOVE, set.words.say(MOVE));
                SubMenu::new().show(ui, &to, |ui| to_project(ui, view, thread, orders));
            } else if projects {
                to_project(ui, view, thread, orders);
            }
            own_folder(ui, view, (thread, project), orders);
        }
        if projects || mochis {
            rule(ui, set);
        }
        place(ui, orders);
    });
}

/// The projects it is not in.
fn others<'a>(view: &View<'a>, thread: &Thread) -> impl Iterator<Item = &'a Project> {
    let own = thread.project_id;
    view.store.projects.iter().filter(move |project| Some(project.id) != own)
}

/// Whether a mochi can have it, or has it.
fn takes_mochis(view: &View, thread: &Thread) -> bool {
    view.store.facts.known::<Get>().is_some_and(|known| {
        !view.store.mochis.is_empty() || known.entrusted.iter().any(|held| held.thread_id == thread.id)
    })
}

/// Whether nothing of it changes here any more.
fn leaves(thread: &Thread) -> bool {
    use MachineMove::{Confirming, Moved, Moving};
    matches!(thread.machine_move, Some(Moving { .. } | Confirming { .. } | Moved { .. }))
}

/// A subagent stays with its parent, and a mochi has no project.
pub fn moves_at_all(thread: &Thread) -> bool {
    thread.parent_thread_id.is_none() && thread.agent_session_id.is_none() && !thread.archived && !thread.incognito
}

/// Where it is on its way to, in a few words.
pub fn going(words: &Words, thread: &Thread) -> Option<String> {
    if let Some(to) = &thread.pending_move {
        return Some(words.fill(TO_PROJECT, &to.project));
    }
    let (said, to) = match thread.machine_move.as_ref()? {
        MachineMove::Proposed { .. } => return None,
        MachineMove::Waiting { target } => (WAITING, target),
        MachineMove::Moving { target } => (MOVING, target),
        MachineMove::Confirming { target, .. } => (CONFIRMING, target),
        MachineMove::Moved { target, .. } => (MOVED, target),
        MachineMove::Failed { target, reason } => {
            return Some(format!("{}\n{reason}", words.fill(FAILED, &target.machine)));
        }
    };
    Some(words.fill(said, &to.machine))
}

/// The other projects.
fn to_project(ui: &mut Ui, view: &View, thread: &Thread, orders: &mut Vec<Order>) {
    tall(ui, LINE * 9.0).show(ui, |ui| {
        for project in others(view, thread) {
            // One that was archived comes back with it.
            let name = match project.archived {
                Some(true) => Cow::Owned(view.set.words.fill(PUT_AWAY, &project.name)),
                _ => Cow::Borrowed(&*project.name),
            };
            // Two of one name are two lines.
            if ui.push_id(project.id, |ui| item(ui, view.set, icon::FOLDER, &name)).inner {
                orders.push(Order::Move(thread.id, To::Project(project.id)));
            }
        }
    });
}

/// The folder that a draft has for itself becomes a project, with the draft in it.
fn own_folder(ui: &mut Ui, view: &View, (thread, project): (&Thread, &Project), orders: &mut Vec<Order>) {
    let has_one = project.kind == Some(ProjectKind::Drafts) && Path::new(&thread.cwd) != Path::new(&project.path);
    if has_one && item(ui, view.set, icon::FOLDER_PLUS, view.set.words.say(MAKE)) {
        let name = named_after(&thread.cwd, &thread.title);
        orders.push(Order::Move(thread.id, To::Folder(thread.cwd.clone(), name)));
    }
}

/// A folder made while the first words were typed has a name that says nothing. Its project takes the day and the first
/// words of the title.
fn named_after(path: &str, title: &str) -> Option<String> {
    let folder = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next()?;
    let (day, code) = folder.split_once(' ')?;
    let is_day = day.len() == 10 && NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok();
    let made = code.strip_prefix("Draft-").is_some_and(|code| code.chars().all(|sign| sign.is_ascii_alphanumeric()));
    let words: Vec<_> = title.split_whitespace().take(NAME.0).collect();
    let words: String = words.join(" ").chars().take(NAME.1).collect();
    (is_day && made && !words.is_empty()).then(|| format!("{day} {}", words.trim_end()))
}

/// The machines of the group that have its project.
fn to_machine(ui: &mut Ui, view: &View, thread: &Thread, orders: &mut Vec<Order>) {
    if view.store.facts.of::<group::Get>().is_none() && opens(ui, ("group", thread.id)) {
        orders.push(Order::learn::<group::Get>(Empty {}));
    }
    if can_go(view, thread) {
        let to = more(ui, view.set, icon::LAPTOP, view.set.words.say(AWAY));
        SubMenu::new().show(ui, &to, |ui| targets(ui, view, thread, orders));
    }
}

/// Whether another machine may take it. One of the drafts has no project to take along.
pub fn can_go(view: &View, thread: &Thread) -> bool {
    let store = view.store;
    let grouped = matches!(store.facts.of::<group::Get>(), Some(Ok(Some(_)))) || view.machines.is_several();
    let can = store.features.get("threadMachineMove").and_then(serde_json::Value::as_bool) == Some(true);
    let project = thread.project_id.and_then(|id| store.project(id));
    let has_one = project.is_some_and(|project| project.kind != Some(ProjectKind::Drafts));
    grouped && can && has_one && moves_at_all(thread) && !leaves(thread)
}

/// Which machine takes it, asked for when a person looks for them.
pub fn targets(ui: &mut Ui, view: &View, thread: &Thread, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    if opens(ui, ("machines", thread.id)) {
        orders.push(Order::Targets(thread.id));
    }
    let quiet = |ui: &mut Ui, said: &str| drop(lines(ui, set, (None, None, set.theme.muted), said, None, 0.0));
    let found = view.store.targets.as_ref().filter(|(of, _)| *of == thread.id).and_then(|(_, found)| found.as_ref());
    match found {
        None => quiet(ui, words.say(LOOKING)),
        Some(Err(reason)) => quiet(ui, reason),
        Some(Ok(targets)) if targets.is_empty() => quiet(ui, words.say(NOWHERE)),
        Some(Ok(targets)) => {
            for target in targets {
                let machine = (&target.core_id, &target.project_id);
                let name = format!("{} · {}", target.machine, target.project);
                let to = ui.push_id(machine, |ui| more(ui, set, icon::LAPTOP, &name)).inner;
                SubMenu::new().show(ui, &to, |ui| {
                    if told(ui, set, icon::MOVE, words.say(SEND), words.say(CARRIED)) {
                        let (core_id, project_id) = (target.core_id.clone(), target.project_id.clone());
                        let params = ToMachineParams { thread_id: thread.id, core_id, project_id };
                        orders.push(Order::tell::<ToMachine>(params));
                    }
                });
            }
        }
    }
}

/// Gives it to a mochi, or takes it back from the one that has it. Beside other ways they have a line of their own.
fn to_mochi(ui: &mut Ui, view: &View, (thread, apart): (&Thread, bool), orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let Some(known) = view.store.facts.known::<Get>() else {
        return;
    };
    let give = |agent_id| Order::tell::<Entrust>(EntrustParams { thread_id: thread.id, agent_id, objective: None });
    let held = known.entrusted.iter().find(|held| held.thread_id == thread.id);
    if let Some(held) = held {
        let name = known.profiles.iter().find(|profile| profile.id == held.agent_id);
        let name = name.map_or_else(String::new, |profile| words.fill(HELD, &profile.own.name));
        if told(ui, set, icon::HANDSHAKE, words.say(TAKE_BACK), &name) {
            orders.push(give(None));
        }
        return;
    }
    if view.store.mochis.is_empty() {
        return;
    }
    let mut each = |ui: &mut Ui| {
        tall(ui, LINE * 9.0).show(ui, |ui| {
            for mochi in &view.store.mochis {
                if ui.push_id(mochi.id, |ui| item(ui, set, icon::BOT, &mochi.name)).inner {
                    orders.push(give(Some(mochi.id)));
                }
            }
        });
    };
    if apart {
        let to = more(ui, set, icon::HANDSHAKE, words.say(ENTRUST));
        SubMenu::new().show(ui, &to, each);
    } else {
        each(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::named_after;

    #[test]
    fn a_project_made_of_a_draft_is_named_after_its_title() {
        let title = "Create the project folder of a very long story";
        let named = |path| named_after(path, title);
        assert_eq!(
            named("/files/2026-12-09 Draft-navvz9d1ej7g6dd86t8f").as_deref(),
            Some("2026-12-09 Create the project folder of a")
        );
        assert_eq!([named("/files/2026-12-08 Plan"), named("/files/Draft-abc")], [None, None]);
    }
}
