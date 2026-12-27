//! The incidents that were read, and those of them that a person looks for.

use crate::app::Seat;
use api::{
    ProjectId,
    incidents::{ActorKind, Incident, IncidentStatus, Priority},
};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

/// Tags of one incident, and letters of one of them.
const TAGS: usize = 12;
const TAG: usize = 32;

/// What the core said of each project, while a person looks at it.
#[derive(Default)]
pub struct Register {
    read: HashSet<ProjectId>,
    refused: HashSet<ProjectId>,
    pub all: Vec<Incident>,
    /// How many times one of them changed, read here or not.
    pub changes: u64,
    /// All that is said in each, as it is looked for.
    texts: HashMap<(ProjectId, u32), String>,
}

impl Register {
    /// Those that a filter keeps, whatever its tab.
    pub fn found<'a>(&'a self, seat: Seat, filter: &'a Filter) -> impl Iterator<Item = &'a Incident> {
        let words = filter.words.to_lowercase();
        let text = |one: &Incident| self.texts.get(&(one.project_id, one.id)).map_or("", |text| &**text);
        self.all.iter().filter(move |one| filter.keeps(seat, one) && says(one, text(one), &words))
    }

    /// The incidents of a project, or none when the core would not say.
    pub fn read(&mut self, project: ProjectId, incidents: Option<Vec<Incident>>) {
        let (known, other) = match incidents {
            Some(_) => (&mut self.read, &mut self.refused),
            None => (&mut self.refused, &mut self.read),
        };
        known.insert(project);
        other.remove(&project);
        if let Some(incidents) = incidents {
            self.all.retain(|known| known.project_id != project);
            self.texts.retain(|(of, _), _| *of != project);
            self.texts.extend(incidents.iter().map(|one| ((project, one.id), text(one))));
            self.all.extend(incidents);
        }
    }

    /// One that is no longer as it was. That of a project nobody read is not for the window.
    pub fn put(&mut self, incident: Incident) {
        self.changes += 1;
        if !self.read.contains(&incident.project_id) {
            return;
        }
        match self.all.iter_mut().find(|known| (known.project_id, known.id) == (incident.project_id, incident.id)) {
            // An older copy never undoes a newer one.
            Some(known) if known.updated_at > incident.updated_at => {}
            known => {
                self.texts.insert((incident.project_id, incident.id), text(&incident));
                match known {
                    Some(known) => *known = incident,
                    None => self.all.push(incident),
                }
            }
        }
    }

    /// Whether one of these projects has not answered yet.
    pub fn waits(&self, mut projects: impl Iterator<Item = ProjectId>) -> bool {
        projects.any(|project| !self.read.contains(&project) && !self.refused.contains(&project))
    }

    /// Those whose incidents the core would not say.
    pub fn refused(&self) -> Vec<ProjectId> {
        self.refused.iter().copied().collect()
    }

    pub fn is_whole(&self) -> bool {
        self.refused.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stand {
    #[default]
    Active,
    Resolved,
    All,
}

/// Which ones the list shows.
#[derive(Clone, Default)]
pub struct Filter {
    pub stand: Stand,
    pub project: Option<(Seat, ProjectId)>,
    pub priority: Option<Priority>,
    /// Those that agents reported, or those that people did.
    pub by_agents: Option<bool>,
    pub tag: Option<String>,
    pub words: String,
}

impl Filter {
    /// Whether it leaves out more than its tab does.
    pub fn narrows(&self) -> bool {
        self.priority.is_some() || self.by_agents.is_some() || self.tag.is_some() || !self.words.trim().is_empty()
    }

    fn keeps(&self, seat: Seat, incident: &Incident) -> bool {
        self.project.is_none_or(|project| project == (seat, incident.project_id))
            && self.priority.is_none_or(|priority| priority == incident.priority)
            && self.by_agents.is_none_or(|agents| agents == (incident.reporter.kind == ActorKind::Agent))
            && self.tag.as_ref().is_none_or(|tag| incident.tags.contains(tag))
    }

    pub fn shows(&self, incident: &Incident) -> bool {
        match self.stand {
            Stand::Active => is_active(incident),
            Stand::Resolved => !is_active(incident),
            Stand::All => true,
        }
    }
}

pub fn is_active(incident: &Incident) -> bool {
    incident.status != IncidentStatus::Resolved
}

pub fn is_urgent(incident: &Incident) -> bool {
    is_active(incident) && matches!(incident.priority, Priority::P0 | Priority::P1)
}

/// All that is said in it, to look for words in.
fn text(incident: &Incident) -> String {
    let people = [Some(&incident.reporter.label), incident.assignee.as_ref().map(|actor| &actor.label)];
    let texts = [&incident.title, &incident.body, &incident.machine].into_iter().chain(people.into_iter().flatten());
    let texts = texts.chain(incident.resolution.as_ref().map(|resolution| &resolution.text)).chain(&incident.tags);
    texts.map(|text| text.to_lowercase()).collect::<Vec<_>>().join("\n")
}

/// Whether it has all of these words. `!12` is its number, `p0` its priority.
fn says(incident: &Incident, all: &str, words: &str) -> bool {
    words.split_whitespace().all(|word| match word {
        "p0" => incident.priority == Priority::P0,
        "p1" => incident.priority == Priority::P1,
        "p2" => incident.priority == Priority::P2,
        "p3" => incident.priority == Priority::P3,
        _ => word.trim_start_matches(['!', '#']).parse() == Ok(incident.id) || all.contains(word),
    })
}

pub fn sort(incidents: &mut [&Incident]) {
    incidents.sort_by_key(|incident| rank(incident));
}

/// The active ones first and the most urgent of them, then the others from the last that was resolved.
pub fn rank(incident: &Incident) -> impl Ord + use<> {
    let active = is_active(incident);
    let last = Reverse(incident.resolved_at.unwrap_or(incident.created_at));
    (!active, active.then_some(incident.priority), last, Reverse(incident.id))
}

/// The tags that are used most.
pub fn tags<'a>(incidents: impl Iterator<Item = &'a Incident>, most: usize) -> Vec<&'a str> {
    let mut counts = HashMap::<&str, usize>::new();
    incidents.flat_map(|incident| &incident.tags).for_each(|tag| *counts.entry(tag).or_default() += 1);
    let mut tags: Vec<_> = counts.into_iter().collect();
    tags.sort_by_key(|(tag, count)| (Reverse(*count), *tag));
    tags.into_iter().map(|(tag, _)| tag).take(most).collect()
}

/// The tags in what a person wrote. What the core would not take as one is left out.
pub fn tags_in(text: &str) -> Vec<String> {
    let mut tags = Vec::new();
    for word in text.split(|letter: char| letter == ',' || letter.is_whitespace()) {
        let tag = word.trim_start_matches('#').to_lowercase();
        let is_one = tag.starts_with(|letter: char| letter.is_ascii_alphanumeric())
            && tag.len() <= TAG
            && tag.chars().all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '.' | '-'));
        if is_one && tags.len() < TAGS && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::HOME;
    use serde_json::json;

    fn project() -> ProjectId {
        "prj_00000000000000000000".parse().unwrap()
    }

    fn incident(id: u32, priority: &str, status: &str, resolved: Option<i64>) -> Incident {
        let actor = json!({ "kind": "agent", "label": "claude" });
        serde_json::from_value(json!({
            "id": id, "projectId": project(), "threadId": null, "title": format!("Build {id} fails"),
            "body": "", "status": status, "priority": priority, "tags": ["ci"], "machine": "desk", "reporter": actor,
            "assignee": null, "resolution": null, "reports": 1, "createdAt": i64::from(id), "updatedAt": 5,
            "resolvedAt": resolved, "history": [],
        }))
        .unwrap()
    }

    #[test]
    fn the_most_urgent_come_first_and_the_resolved_ones_last() {
        let all = [
            incident(1, "P3", "open", None),
            incident(2, "P0", "resolved", Some(20)),
            incident(3, "P1", "in_progress", None),
            incident(4, "P2", "resolved", Some(30)),
            incident(5, "P1", "open", None),
        ];
        let mut list: Vec<_> = all.iter().collect();
        sort(&mut list);
        assert_eq!(list.iter().map(|incident| incident.id).collect::<Vec<_>>(), [5, 3, 1, 4, 2]);
    }

    #[test]
    fn words_a_number_and_a_priority_find_one() {
        let mut register = Register::default();
        register.read(project(), Some(vec![incident(12, "P0", "open", None)]));
        let finds =
            |words: &str| register.found(HOME, &Filter { words: words.into(), ..Filter::default() }).count() == 1;
        assert!(["", "BUILD fails", "!12", "#12", "p0 ci", "desk claude"].into_iter().all(finds));
        assert!(!["!1", "p1", "build passes"].into_iter().any(finds));
    }

    #[test]
    fn only_what_the_core_takes_is_a_tag() {
        assert_eq!(tags_in("#CI, build-2  été ci -no ."), ["ci", "build-2"]);
        assert_eq!(tags_in(&(0..20).map(|n| format!("t{n} ")).collect::<String>()).len(), TAGS);
    }

    #[test]
    fn an_older_copy_undoes_nothing() {
        let mut register = Register::default();
        register.put(incident(1, "P0", "open", None));
        assert!(register.all.is_empty(), "its project was not read");
        register.read(project(), Some(vec![incident(1, "P0", "open", None)]));
        register.put(Incident { updated_at: api::Time(4), title: "Old".into(), ..incident(1, "P0", "open", None) });
        assert_eq!(register.all[0].title, "Build 1 fails");
        register.put(Incident { updated_at: api::Time(6), title: "New".into(), ..incident(1, "P0", "open", None) });
        assert_eq!(register.all[0].title, "New");
        let finds = |words: &str| register.found(HOME, &Filter { words: words.into(), ..Filter::default() }).count();
        assert_eq!((finds("new"), finds("build")), (1, 0), "it is looked for in what it says now");
    }
}
