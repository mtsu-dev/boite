//! The incidents that the agent of this conversation reported or resolved, in its project. Those of a mochi are in any
//! of them.

use super::{
    Asks, Pane, Wish,
    page::{Mark, Page, Row, Rows},
    strip,
};
use crate::{
    app::{Order, View},
    incidents::{is_on, sort, status},
    mochis::Here,
    store::Store,
    texts::{RETRY, Text},
    theme::icon,
};
use api::{
    ProjectId, ThreadId,
    incidents::{Action, Actor, ActorKind, Incident, IncidentStatus, List, ListParams, Scope},
    mochis::Standing,
    projects::ProjectKind,
};
use egui::{Rect, Ui};
use std::collections::HashMap;

const OF_PROJECT: Text = Text("Project incidents", "Incidents du projet");
const THIS_AGENT: Text = Text("This agent", "Cet agent");
const NONE_HERE: Text = Text(
    "This agent has not created or resolved any incidents yet.",
    "Cet agent n'a encore créé ni résolu d'incident.",
);
const NO_PROJECT: Text = Text(
    "This conversation has no project, so it has no incidents",
    "Cette conversation n'a pas de projet, donc pas d'incidents",
);
const OFF: Text = Text(
    "Incidents are off. Turn them on in Settings, Experiments",
    "Les incidents sont désactivés. Activez-les dans Réglages, Expérimentations",
);
/// What the page has done by a name.
const READ: &str = "read the incidents";

/// What was read of each project, or why it could not be.
type Known = HashMap<ProjectId, Result<Vec<Incident>, String>>;

#[derive(Default)]
pub struct Incidents {
    page: Page,
    revision: u64,
    of: Known,
    /// The projects as they were asked for, and how many incidents had changed by then.
    asked: Option<(Vec<ProjectId>, u64)>,
}

/// What the agent of a conversation did in one.
fn part(incident: &Incident, thread: ThreadId) -> Option<Text> {
    let own = |actor: &Actor| actor.kind == ActorKind::Agent && actor.thread_id == Some(thread);
    let resolved = incident.resolution.as_ref().is_some_and(|resolution| own(&resolution.by))
        || incident.resolver_thread_ids.contains(&thread)
        || incident.history.iter().any(|entry| entry.action == Action::Resolved && own(&entry.actor));
    match (own(&incident.reporter), resolved) {
        (true, true) => Some(Text("Created and resolved by this agent", "Créé et résolu par cet agent")),
        (true, false) => Some(Text("Created by this agent", "Créé par cet agent")),
        (false, true) => Some(Text("Resolved by this agent", "Résolu par cet agent")),
        (false, false) => None,
    }
}

/// The projects it can have incidents in.
fn projects(store: &Store, thread: ThreadId) -> Vec<ProjectId> {
    if let Some(project) = store.thread(thread).and_then(|thread| thread.project_id) {
        return vec![project];
    }
    match Here::of(store, thread) {
        Some(mochi) if mochi.profile.builtin.is_none() && mochi.profile.own.status != Standing::Archived => {
            let kept =
                store.projects.iter().filter(|one| one.archived != Some(true) && one.kind != Some(ProjectKind::Drafts));
            kept.map(|project| project.id).collect()
        }
        Some(_) | None => Vec::new(),
    }
}

impl Incidents {
    /// Reads those before this number, and then the ones before them.
    fn read(asks: &Asks, project: ProjectId, before: u32, mut read: Vec<Incident>) {
        let scope = Scope { thread_id: Some(asks.thread), project_id: Some(project) };
        let params = ListParams { scope, participated: Some(true), before_id: Some(before), ..ListParams::default() };
        asks.ask::<Self, List>(params, move |pane, listed, asks| {
            let known = match listed {
                Ok(listed) => {
                    read.extend(listed.incidents);
                    if let Some(next) = listed.next_before_id.filter(|next| *next != before) {
                        return Self::read(asks, project, next, read);
                    }
                    Ok(read)
                }
                Err(problem) => Err(problem),
            };
            pane.of.insert(project, known);
            pane.revision += 1;
        });
    }
}

impl Pane for Incidents {
    fn ask(&mut self, _: &Asks) {
        self.asked = None;
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        if key != READ {
            return self.page.flip(key);
        }
        let projects = projects(asks.store, asks.thread);
        projects.iter().for_each(|&project| Self::read(asks, project, 0, Vec::new()));
        self.of.retain(|project, _| projects.contains(project));
        self.asked = Some((projects, asks.store.incidents.changes));
        self.revision += 1;
    }

    fn has_head(&self, _: &View) -> bool {
        true
    }

    fn head(&mut self, ui: &mut Ui, view: &View, room: Rect, _: &mut Vec<Order>) {
        strip::holds(ui, view.set, room, room.right(), view.set.words.say(THIS_AGENT));
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let Some(thread) = view.shown.thread() else { return };
        let projects = projects(view.store, thread);
        let is_on = is_on(view.store);
        let now = Some((&projects, view.store.incidents.changes));
        if is_on && self.asked.as_ref().map(|(projects, changes)| (projects, *changes)) != now {
            orders.push(Order::Panel(Wish::Flip(READ.into())));
        }
        self.page.show(ui, view, self.revision, orders, |rows| match &*projects {
            _ if !is_on => rows.none(view.set.words.say(OFF)),
            [] => rows.none(view.set.words.say(NO_PROJECT)),
            projects => list(rows, view, thread, projects, &self.of),
        });
    }
}

/// Under each project, those that this agent has a part in.
fn list(rows: &mut Rows, view: &View, thread: ThreadId, projects: &[ProjectId], of: &Known) {
    let (words, theme) = (view.set.words, view.set.theme);
    for &project in projects {
        let known = view.store.project(project).filter(|_| projects.len() > 1);
        rows.row(Row {
            key: project.to_string(),
            mark: Some(Mark::Icon(icon::SIREN, theme.muted)),
            title: known.map_or_else(|| words.say(OF_PROJECT).into(), |project| project.name.clone()),
            order: Some(Order::Incident(project, None)),
            tip: words.say(OF_PROJECT).into(),
            ..Row::default()
        });
        let incidents = match of.get(&project) {
            None => {
                rows.wait();
                continue;
            }
            Some(Err(problem)) => {
                rows.none(problem);
                rows.row(Row {
                    key: format!("again {project}"),
                    mark: Some(Mark::Icon(icon::REFRESH, theme.muted)),
                    title: words.say(RETRY).into(),
                    order: Some(Order::Panel(Wish::Flip(READ.into()))),
                    ..Row::default()
                });
                continue;
            }
            Some(Ok(incidents)) => incidents,
        };
        let mut own: Vec<_> = incidents.iter().filter(|incident| part(incident, thread).is_some()).collect();
        sort(&mut own);
        if own.is_empty() {
            rows.none(words.say(NONE_HERE));
        }
        for incident in own {
            let (sign, stand) = status(incident.status);
            let ink = match incident.status {
                IncidentStatus::Open => theme.muted,
                IncidentStatus::InProgress => theme.accent_text,
                IncidentStatus::Resolved => theme.success,
            };
            rows.row(Row {
                key: format!("{project} {}", incident.id),
                mark: Some(Mark::Icon(sign, ink)),
                title: format!("!{} {}", incident.id, incident.title),
                under: part(incident, thread).map_or("", |part| words.say(part)).into(),
                end: words.ago(incident.updated_at),
                order: Some(Order::Incident(project, Some(incident.id))),
                tip: format!("{}, {}\n{}", words.say(stand), words.moment(incident.updated_at), incident.title),
                ..Row::default()
            });
        }
    }
}
