//! What went wrong in each project, for its owner and its agents to take and to close.
//!
//! An experiment: without the setting `incidents` every method refuses. Nobody says who they are: the reporter, the
//! assignee and every change come from the connection. An incident is never removed, so the next number is one more
//! than the last.

mod change;
mod fixes;

pub use fixes::{due, merged};

use crate::{
    Caller,
    devices::Paired,
    error::{Result, refuse},
    mochis::{self, triggers},
    order,
    router::Routes,
    server,
    settings::settings,
    store::{Db, Row, Tx},
    talk,
    veil::mask,
    words,
};
use api::{
    ProjectId, ThreadId,
    incidents::{
        Action, Actor, ActorKind, Changed, Counts, Create, CreateParams, Created, Fix, Incident, IncidentStatus,
        LEFT_OPEN, LISTED, LONGEST_BODY, LONGEST_NOTE, LONGEST_TITLE, List, ListParams, Listed, Priority,
        SHORTEST_RESOLUTION, Scope, TAGS, Update, UpdateParams,
    },
    projects::Project,
    threads::Thread,
};
use change::Change;
use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fmt::{self, Display, Formatter},
    mem::replace,
};

/// Characters of the words that make two reports the same, and of what a report that came again leaves in the history.
const LONGEST_FINGERPRINT: usize = 200;
const GLIMPSE: usize = 500;
/// Characters of a tag.
const LONGEST_TAG: usize = 32;

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(|view, asked| list(view, view.caller, asked));
    routes.write::<Create>(create);
    routes.write::<Update>(update);
    routes.call::<Fix, _>(fixes::fix);
}

/// What the journal calls an incident: its number alone says little.
#[derive(Clone, Copy)]
pub struct Name(ProjectId, u32);

impl Display for Name {
    fn fmt(&self, to: &mut Formatter) -> fmt::Result {
        write!(to, "{}!{}", self.0, self.1)
    }
}

impl Row for Incident {
    const TABLE: &'static str = "incidents";
    const NAME: &'static str = "incident";
    type Id = Name;

    fn id(&self) -> Name {
        Name(self.project_id, self.id)
    }
}

/// Takes over the incidents that a project had elsewhere. One that is here already is known by when it was reported, for
/// another may have its number since.
pub fn take_over(tx: &mut Tx, project_id: ProjectId, incidents: Vec<Incident>) -> Result<()> {
    let here = tx.rows::<Incident>("WHERE project = ?1", [project_id])?;
    let mut here: Vec<_> = here.iter().map(|one| (one.id, one.created_at)).collect();
    let mut taken: BTreeSet<_> = here.iter().map(|(id, _)| *id).collect();
    for incident in incidents {
        let (known, at) = ((incident.id, incident.created_at), incident.created_at);
        let same = here.iter().position(|one| *one == known).or_else(|| here.iter().position(|one| one.1 == at));
        let next = taken.last().filter(|_| taken.contains(&incident.id)).map(|last| last + 1);
        let id = same.map(|same| here.remove(same).0).or(next).unwrap_or(incident.id);
        taken.insert(id);
        tx.put(&Incident { project_id, id, ..incident })?;
    }
    Ok(())
}

/// The project a call is about. An agent reaches that of its conversation, whatever it names.
fn project(db: &Db, caller: Caller, Scope { thread_id, project_id }: Scope) -> Result<ProjectId> {
    if !settings(db)?.incidents {
        refuse!(
            "incidents are off: the owner turns them on in Settings > Experiments > Incidents, or an agent asks with \
             `boite settings request incidents true --why \"...\"`"
        );
    }
    let of_thread = match thread_id {
        Some(thread) => db.get::<Thread>(thread)?.project_id,
        None if caller.is_agent() => refuse!("incidents: an agent names its own thread"),
        None => None,
    };
    // A mochi is in no project, and works in all of them, but for the one that Boite came with.
    let mochi = thread_id.map_or(Ok(None), |thread| mochis::of_thread(db, thread))?;
    let is_mochi = mochi.is_some_and(|mochi| mochi.profile.builtin.is_none());
    match (of_thread, project_id) {
        (None, Some(named)) if is_mochi && triggers::is_open(db, named)? => Ok(named),
        (Some(own), Some(named)) if own != named => {
            refuse!("incidents: thread {} reaches only its own project, not {named}", thread_id.expect("it has one"))
        }
        (None, Some(named)) if thread_id.is_none() => Ok(db.get::<Project>(named)?.id),
        (Some(own), _) => Ok(own),
        (None, _) if is_mochi => refuse!("incidents: name the project they are in, with `--project <id>`"),
        (None, _) if thread_id.is_some() => refuse!("incidents belong to a project, and this conversation has none"),
        (None, _) => refuse!("incidents: threadId or projectId is required"),
    }
}

/// The same for what an agent may leave in another project than its own, and whether it is another: then it reads
/// nothing of it. It reaches the projects whose conversations it may write to.
fn place(db: &Db, caller: Caller, scope: Scope) -> Result<(ProjectId, bool)> {
    let (Caller::Agent(thread), Some(named)) = (caller, scope.project_id) else {
        return Ok((project(db, caller, scope)?, false));
    };
    let is_own = db.get::<Thread>(thread)?.project_id == Some(named);
    if is_own || !settings(db)?.incidents || mochis::of_thread(db, thread)?.is_some() {
        return Ok((project(db, caller, scope)?, false));
    }
    talk::may_leave(db, thread)?;
    if !triggers::is_open(db, named)? {
        refuse!("incidents: {named} is no project at work here; boite projects lists them");
    }
    Ok((named, true))
}

/// Who asks, as others will read it. Those of another project do not read what its conversation is called.
fn actor(tx: &Tx, is_far: bool) -> Result<Actor> {
    let of = |kind, label: &str| Actor { kind, label: label.into(), thread_id: None, model: None, device_id: None };
    Ok(match tx.caller {
        Caller::Core | Caller::Owner => of(ActorKind::Owner, "Owner"),
        Caller::Paired(session, _) => {
            let name = tx.find::<Paired>(session)?.map(|device| device.session.client.name);
            let label = name.filter(|name| !name.is_empty()).unwrap_or_else(|| "Paired device".into());
            Actor { device_id: Some(session.to_string()), ..of(ActorKind::Device, &label) }
        }
        // No permission opens the incidents.
        Caller::Plugin(plugin) => of(ActorKind::Owner, plugin.id),
        Caller::Agent(thread) => {
            let Thread { title, provider_id, model, .. } = tx.get(thread)?;
            let model = [Some(provider_id), model].into_iter().flatten().filter(|name| !name.is_empty());
            let model = Some(model.collect::<Vec<_>>().join("/")).filter(|model| !model.is_empty());
            let is_private = is_private(tx, thread);
            let label = match &*title {
                _ if is_far => "Agent of another project",
                _ if is_private => "Agent",
                "" => "Agent",
                title => title,
            };
            Actor { thread_id: Some(thread).filter(|_| !is_private), model, ..of(ActorKind::Agent, label) }
        }
    })
}

/// Of an incognito conversation nothing says that it was ever there, not even its name on what it reported.
fn is_private(tx: &Tx, thread: ThreadId) -> bool {
    tx.app.hub.lock().live().is_private(thread)
}

fn list(db: &Db, caller: Caller, asked: ListParams) -> Result<Listed> {
    let project = project(db, caller, asked.scope)?;
    let mut incidents = db.rows::<Incident>("WHERE project = ?1", [project])?;
    let count = |status| incidents.iter().filter(|it| it.status == status).count();
    let counts = Counts {
        open: count(IncidentStatus::Open),
        in_progress: count(IncidentStatus::InProgress),
        resolved: count(IncidentStatus::Resolved),
    };
    let tags = asked.tags.as_deref().map(tags).transpose()?.unwrap_or_default();
    let words = asked.query.as_deref().unwrap_or_default().to_lowercase();
    incidents.retain(|it| {
        let has_part = || asked.scope.thread_id.is_some_and(|thread| took_part(it, thread));
        let says = |word: &str| {
            let number = format!("!{}", it.id);
            [&number, &it.title, &it.body].into_iter().chain(&it.tags).any(|text| text.to_lowercase().contains(word))
        };
        (asked.participated != Some(true) || has_part())
            && asked.status.as_ref().is_none_or(|among| among.contains(&it.status))
            && asked.priority.as_ref().is_none_or(|among| among.contains(&it.priority))
            && asked.ids.as_ref().is_none_or(|among| among.contains(&it.id))
            && tags.iter().all(|tag| it.tags.contains(tag))
            && words.split_whitespace().all(says)
    });
    let next_before_id = asked.before_id.and_then(|before| page(&mut incidents, before));
    order::by_key(&mut incidents, |it| match it.status {
        IncidentStatus::Resolved => (true, Priority::P0, Reverse(it.resolved_at)),
        _ => (false, it.priority, Reverse(Some(it.created_at))),
    });
    incidents.truncate(LISTED);
    Ok(Listed { incidents, next_before_id, counts })
}

/// Keeps the last numbers below one, which no change can move to another page, and says where the next page begins.
fn page(incidents: &mut Vec<Incident>, before: u32) -> Option<u32> {
    incidents.retain(|it| before == 0 || it.id < before);
    order::by_key(incidents, |it| Reverse(it.id));
    let more = incidents.len() > LISTED;
    incidents.truncate(LISTED);
    incidents.last().filter(|_| more).map(|it| it.id)
}

/// Whether the agent of a conversation reported or resolved it.
fn took_part(incident: &Incident, thread: ThreadId) -> bool {
    let resolved = incident.history.iter().filter(|entry| entry.action == Action::Resolved).map(|entry| &entry.actor);
    let mut actors = resolved.chain([&incident.reporter]).chain(incident.resolution.as_ref().map(|it| &it.by));
    incident.resolver_thread_ids.contains(&thread) || actors.any(|actor| actor.thread_id == Some(thread))
}

fn create(tx: &mut Tx, asked: CreateParams) -> Result<Created> {
    let (caller, now) = (tx.caller, tx.now);
    let (project_id, is_far) = place(tx, caller, asked.scope)?;
    let actor = actor(tx, is_far)?;
    let thread_id = asked.scope.thread_id.filter(|thread| !is_private(tx, *thread));
    let title = title(&asked.title)?;
    let body = asked.body.map_or_else(|| Ok(String::new()), |body| text(&body, "body", LONGEST_BODY))?;
    let tags = asked.tags.as_deref().map(tags).transpose()?.unwrap_or_default();
    let fingerprint = asked.fingerprint.map(|it| needed(&it, "fingerprint", LONGEST_FINGERPRINT)).transpose()?;
    let priority = asked.priority.unwrap_or_default();

    // As its reporter said it.
    let reported = |id| {
        let mut incident = Incident {
            id,
            project_id,
            thread_id,
            title: title.clone(),
            body: body.clone(),
            status: IncidentStatus::Open,
            priority,
            tags: tags.clone(),
            machine: server::machine_name(),
            reporter: actor.clone(),
            resolver_thread_ids: vec![],
            assignee: None,
            resolution: None,
            fix: None,
            reports: 1,
            fingerprint: fingerprint.clone(),
            created_at: now,
            updated_at: now,
            resolved_at: None,
            history: vec![],
        };
        let mut first = Change::new(now, actor.clone(), &mut incident);
        first.add(Action::Created, None, Some(format!("{priority:?}")), None);
        incident
    };

    let open = tx.rows::<Incident>("WHERE project = ?1 AND status <> 'resolved'", [project_id])?;
    let (count, wanted) = (open.len(), key(&title, fingerprint.as_deref()));
    if let Some(mut same) = open.into_iter().find(|it| key(&it.title, it.fingerprint.as_deref()) == wanted) {
        same.reports += 1;
        let glimpse = Some(words::start(&body, GLIMPSE)).filter(|body| !body.is_empty());
        let mut change = Change::new(now, actor.clone(), &mut same);
        change.add(Action::ReportedAgain, None, None, glimpse);
        if priority < change.incident.priority {
            change.prioritise(priority);
        }
        let fresh: Vec<_> = tags.iter().filter(|tag| !same.tags.contains(tag)).cloned().collect();
        same.tags.extend(fresh);
        same.tags.truncate(TAGS);
        save(tx, &same, Action::ReportedAgain, true)?;
        // What was there is for its own project to read.
        let incident = if is_far { reported(same.id) } else { same };
        return Ok(Created { incident, duplicate: true });
    }
    if is_far && count >= LEFT_OPEN {
        refuse!("that project holds as many open incidents as agents may report");
    }
    if caller.is_agent() && count >= LEFT_OPEN {
        refuse!(
            "an agent reports an incident only while the project holds fewer than {LEFT_OPEN} open ones, this one has \
             {count}"
        );
    }
    let last = tx.one::<Option<u32>>("SELECT max(number) FROM incidents WHERE project = ?1", [project_id])?.flatten();
    let incident = reported(last.unwrap_or(0) + 1);
    save(tx, &incident, Action::Created, true)?;
    Ok(Created { incident, duplicate: false })
}

fn update(tx: &mut Tx, asked: UpdateParams) -> Result<Incident> {
    let project = project(tx, tx.caller, asked.scope)?;
    let Some(mut incident) = tx.find::<Incident>(Name(project, asked.incident_id))? else {
        refuse!("no incident !{} in this project", asked.incident_id);
    };
    let note = asked.note.as_deref().map(|note| needed(note, "note", LONGEST_NOTE)).transpose()?;
    let resolution = asked.resolution.as_deref().map(|why| needed(why, "resolution", LONGEST_NOTE)).transpose()?;
    let was = incident.status;
    check(&incident, &asked, resolution.as_deref())?;

    let mut change = Change::new(tx.now, actor(tx, false)?, &mut incident);
    if let Some(title) = asked.title.as_deref().map(title).transpose()?.filter(|it| *it != change.incident.title) {
        let old = replace(&mut change.incident.title, title);
        change.add(Action::Edited, Some(old), Some("title".into()), None);
    }
    let body = asked.body.map(|body| text(&body, "body", LONGEST_BODY)).transpose()?;
    if let Some(body) = body.filter(|it| *it != change.incident.body) {
        change.incident.body = body;
        change.add(Action::Edited, None, Some("body".into()), None);
    }
    let raised = asked.priority.is_some_and(|priority| priority < change.incident.priority);
    if let Some(priority) = asked.priority.filter(|it| *it != change.incident.priority) {
        change.prioritise(priority);
    }
    if let Some(tags) = asked.tags.as_deref().map(tags).transpose()?.filter(|it| *it != change.incident.tags) {
        let old = replace(&mut change.incident.tags, tags).join(",");
        change.add(Action::Tags, Some(old), Some(change.incident.tags.join(",")), None);
    }
    if let Some(taken) = asked.assign {
        change.assign(taken.is_some());
    }
    // To take an open one is to begin with it.
    let begins = matches!(asked.assign, Some(Some(_))) && was == IncidentStatus::Open;
    match asked.status.or(begins.then_some(IncidentStatus::InProgress)).filter(|status| *status != was) {
        Some(IncidentStatus::Resolved) => change.resolve(resolution.unwrap_or_default()),
        Some(status) => change.go_on(status, note),
        None if note.is_some() => change.add(Action::Note, None, None, note),
        None => {}
    }
    if let Some(last) = change.last {
        incident.updated_at = tx.now;
        save(tx, &incident, last, raised || was == IncidentStatus::Resolved)?;
    }
    Ok(incident)
}

/// What a change of status has to come with.
fn check(incident: &Incident, asked: &UpdateParams, resolution: Option<&str>) -> Result<()> {
    let (id, is_over) = (incident.id, incident.status == IncidentStatus::Resolved);
    match (asked.status, resolution) {
        (Some(IncidentStatus::Resolved), None) if !is_over => refuse!(
            "incidents: resolving !{id} needs resolution, the explanation of what was done or found (at least \
             {SHORTEST_RESOLUTION} characters)"
        ),
        (Some(IncidentStatus::Resolved), Some(why)) if why.chars().count() < SHORTEST_RESOLUTION => refuse!(
            "incidents: a resolution is at least {SHORTEST_RESOLUTION} characters, this one is {}",
            why.chars().count()
        ),
        (Some(IncidentStatus::Resolved), _) => {}
        (_, Some(_)) => refuse!("incidents: resolution goes with status resolved"),
        (Some(_), None) if is_over && asked.note.is_none() => {
            refuse!("incidents: reopening !{id} needs note, why it is not resolved")
        }
        (None, None) if is_over && matches!(asked.assign, Some(Some(_))) => {
            refuse!("incidents: !{id} is resolved; reopen it with status open and a note first")
        }
        _ => {}
    }
    Ok(())
}

/// `matters`: the change is one that calls for somebody, if the incident is urgent.
fn save(tx: &mut Tx, incident: &Incident, change: Action, matters: bool) -> Result<()> {
    let critical = matters && incident.status != IncidentStatus::Resolved && incident.priority <= Priority::P1;
    tx.put(incident)?;
    tx.emit(&Changed { project_id: incident.project_id, incident: incident.clone(), change, critical });
    triggers::of_incident(tx, incident, change, critical)
}

/// What makes two reports the same one.
fn key(title: &str, fingerprint: Option<&str>) -> (bool, String) {
    let said = fingerprint.unwrap_or(title).to_lowercase();
    (fingerprint.is_some(), words::line(&said))
}

/// What somebody wrote, without a secret it may have.
fn text(said: &str, what: &str, most: usize) -> Result<String> {
    let text = mask(said.trim());
    let length = text.chars().count();
    if length > most {
        refuse!("incidents: {what} is at most {most} characters, this one is {length}");
    }
    Ok(text)
}

fn needed(said: &str, what: &str, most: usize) -> Result<String> {
    let text = text(said, what, most)?;
    if text.is_empty() {
        refuse!("incidents: {what} must not be empty");
    }
    Ok(text)
}

fn title(said: &str) -> Result<String> {
    Ok(words::line(&needed(said, "title", LONGEST_TITLE)?))
}

fn tags(said: &[String]) -> Result<Vec<String>> {
    let mut tags = vec![];
    for tag in said.iter().map(|tag| tag.trim().to_lowercase()) {
        let is_plain = |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit();
        if !tag.starts_with(is_plain)
            || tag.len() > LONGEST_TAG
            || !tag.chars().all(|letter| is_plain(letter) || matches!(letter, '-' | '.'))
        {
            refuse!(
                "incidents: a tag is lower case letters, digits, \"-\" and \".\", at most {LONGEST_TAG} characters, \
                 not {tag:?}"
            );
        }
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    if tags.len() > TAGS {
        refuse!("incidents: at most {TAGS} tags, not {}", tags.len());
    }
    Ok(tags)
}
