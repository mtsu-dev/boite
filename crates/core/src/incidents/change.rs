//! What is done to an incident, each time with its line in the history.

use api::{
    Time,
    incidents::{Action, Actor, Entry, HISTORY, Incident, IncidentStatus, Priority, Resolution},
};
use std::mem::replace;

/// Changes to an incident, each with its line in the history.
pub struct Change<'a> {
    pub now: Time,
    pub actor: Actor,
    pub incident: &'a mut Incident,
    pub last: Option<Action>,
}

impl<'a> Change<'a> {
    pub fn new(now: Time, actor: Actor, incident: &'a mut Incident) -> Self {
        Self { now, actor, incident, last: None }
    }

    pub fn add(&mut self, action: Action, from: Option<String>, to: Option<String>, note: Option<String>) {
        let history = &mut self.incident.history;
        history.push(Entry { at: self.now, actor: self.actor.clone(), action, from, to, note });
        // The first one stays: it says who reported it.
        if history.len() > HISTORY {
            history.remove(1);
        }
        self.last = Some(action);
    }

    pub fn prioritise(&mut self, priority: Priority) {
        let old = replace(&mut self.incident.priority, priority);
        self.add(Action::Priority, Some(format!("{old:?}")), Some(format!("{priority:?}")), None);
    }

    pub fn assign(&mut self, taken: bool) {
        // The same one, though its conversation may have another title by now.
        let is_same = |other: &Actor| {
            (other.kind, other.thread_id, &other.device_id)
                == (self.actor.kind, self.actor.thread_id, &self.actor.device_id)
        };
        let old = self.incident.assignee.as_ref();
        if old.is_some() == taken && old.is_none_or(is_same) {
            return;
        }
        let old = replace(&mut self.incident.assignee, taken.then(|| self.actor.clone())).map(|actor| actor.label);
        match taken {
            true => self.add(Action::Assigned, old, Some(self.actor.label.clone()), None),
            false => self.add(Action::Unassigned, old, None, None),
        }
    }

    pub fn resolve(&mut self, text: String) {
        let resolvers = &mut self.incident.resolver_thread_ids;
        resolvers.extend(self.actor.thread_id.filter(|thread| !resolvers.contains(thread)));
        self.incident.resolution = Some(Resolution { text: text.clone(), by: self.actor.clone(), at: self.now });
        self.incident.resolved_at = Some(self.now);
        // One that is opened again waits for whoever says what fixes it then.
        self.incident.fix = None;
        self.turn(Action::Resolved, IncidentStatus::Resolved, Some(text));
    }

    pub fn go_on(&mut self, status: IncidentStatus, note: Option<String>) {
        (self.incident.resolution, self.incident.resolved_at) = (None, None);
        let was_over = self.incident.status == IncidentStatus::Resolved;
        self.turn(if was_over { Action::Reopened } else { Action::Status }, status, note);
    }

    fn turn(&mut self, action: Action, status: IncidentStatus, note: Option<String>) {
        let old = replace(&mut self.incident.status, status);
        self.add(action, Some(old.to_string()), Some(status.to_string()), note);
    }
}
