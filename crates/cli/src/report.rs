//! `boite report` and `boite incidents`: what went wrong in the project of a thread, for its agents and its owner.

use crate::{
    args::{Args, listed},
    boite::{Boite, Said, word},
    rows, usage,
};
use anyhow::Result;
use api::{
    Empty, ProjectId, ThreadId, agent,
    incidents::{
        Create, CreateParams, Fix, FixParams, Incident, IncidentStatus, List, ListParams, Oneself, Scope, Update,
        UpdateParams,
    },
    projects,
    threads::ThreadParams,
};
use serde::de::DeserializeOwned;

const TITLE: &str = "report needs a title: boite report \"<what broke>\" [--body <text>] [--priority P0..P3] [--tag <t>] \
     [--project <the one that can fix it>]";
const ACTIONS: &str = "list, show, take, release, resolve, reopen, note or fix";

pub async fn report(boite: Boite) -> Result<Said> {
    let args = &boite.args;
    let title = boite.text(0, TITLE)?.trim().to_string();
    let priority = args.text("--priority").map(str::to_uppercase);
    let asked = CreateParams {
        scope: scope(&boite).await?,
        title,
        body: args.text("--body").map(Into::into),
        priority: priority.map(|named| one_of("--priority", &named, "P0, P1, P2, P3")).transpose()?,
        tags: tags(args),
        fingerprint: args.text("--fingerprint").map(Into::into),
    };
    let created = boite.call::<Create>(asked).await?;
    let what = if created.duplicate { "reported again" } else { "reported" };
    let to = args.text("--project").map(|named| format!(" to {named}")).unwrap_or_default();
    Said::new([format!("{what}{to}: {}", row(&created.incident))], &created)
}

pub async fn list(boite: Boite) -> Result<Said> {
    if let Some(action) = boite.args.words.first().filter(|word| *word != "list") {
        usage!("incidents: unknown action {action}; {ACTIONS}");
    }
    boite.no_more_than(1)?;
    let status = |name: &str| one_of("--status", &name.replace('-', "_"), "a list of open, in_progress, resolved");
    let args = &boite.args;
    let asked = ListParams {
        scope: scope(&boite).await?,
        status: args.text("--status").map(|all| listed(all).map(status).collect::<Result<_>>()).transpose()?,
        query: args.text("--query").map(Into::into),
        tags: tags(args),
        ..ListParams::default()
    };
    let found = boite.call::<List>(asked).await?;
    let counts = found.counts;
    let head =
        format!("incidents: {} open, {} in progress, {} resolved", counts.open, counts.in_progress, counts.resolved);
    Said::new([head].into_iter().chain(found.incidents.iter().map(row)), &found)
}

pub async fn show(boite: Boite) -> Result<Said> {
    let id = number(&boite)?;
    let asked = ListParams { scope: scope(&boite).await?, ids: Some(vec![id]), ..ListParams::default() };
    let found = boite.call::<List>(asked).await?.incidents.pop();
    let Some(incident) = found else { usage!("no incident !{id} in this project") };
    let mut lines = vec![row(&incident), format!("reported by {} on {}", incident.reporter.label, incident.machine)];
    if !incident.body.is_empty() {
        lines.extend([String::new(), incident.body.clone()]);
    }
    if let Some(resolution) = &incident.resolution {
        lines.extend([String::new(), format!("resolved by {}: {}", resolution.by.label, resolution.text)]);
    }
    lines.push(String::new());
    for entry in &incident.history {
        let mut line = format!("{} {} {}", entry.at.iso(), entry.actor.label, word(&entry.action));
        line.extend(entry.to.iter().map(|to| format!(" {to}")));
        line.extend(entry.note.iter().filter_map(|note| note.lines().next()).map(|note| format!(": {note}")));
        lines.push(line);
    }
    Said::new(lines, &incident)
}

pub async fn take(boite: Boite) -> Result<Said> {
    change(boite, |_| Ok(UpdateParams { assign: Some(Some(Oneself::Itself)), ..UpdateParams::default() })).await
}

pub async fn release(boite: Boite) -> Result<Said> {
    change(boite, |_| Ok(UpdateParams { assign: Some(None), ..UpdateParams::default() })).await
}

pub async fn resolve(boite: Boite) -> Result<Said> {
    change(boite, |boite| {
        let resolution = Some(why(boite, "what was done or found")?);
        Ok(UpdateParams { status: Some(IncidentStatus::Resolved), resolution, ..UpdateParams::default() })
    })
    .await
}

pub async fn reopen(boite: Boite) -> Result<Said> {
    change(boite, |boite| {
        let note = Some(why(boite, "why it is not resolved")?);
        Ok(UpdateParams { status: Some(IncidentStatus::Open), note, ..UpdateParams::default() })
    })
    .await
}

pub async fn note(boite: Boite) -> Result<Said> {
    change(boite, |boite| Ok(UpdateParams { note: Some(why(boite, "text")?), ..UpdateParams::default() })).await
}

/// One pull request may fix several.
pub async fn fix(boite: Boite) -> Result<Said> {
    let Some(url) = boite.args.text("--pr") else {
        usage!("incidents fix needs --pr <url>, the pull request whose merge closes it");
    };
    boite.word(0, "an incident number such as 12 or !12")?;
    let numbers = boite.args.words.iter().map(|word| numbered(word)).collect::<Result<Vec<_>>>()?;
    let scope = scope(&boite).await?;
    let (mut fixing, mut refused) = (vec![], vec![]);
    for incident_id in numbers {
        match boite.call::<Fix>(FixParams { scope, incident_id, url: url.into() }).await {
            Ok(done) => fixing.push(done),
            Err(why) => refused.push(why),
        }
    }
    // What was done for the others is said all the same.
    if fixing.is_empty()
        && let Some(why) = refused.pop()
    {
        return Err(why);
    }
    let lines = fixing.iter().map(|it| match it.closed {
        true => format!("!{} is closed: {} is merged into {}", it.incident_id, it.url, it.base),
        false => format!("!{} closes once {} is merged into {}", it.incident_id, it.url, it.base),
    });
    let said = Said::new(lines, &fixing)?;
    let errors: String = refused.iter().map(|why| format!("error: {why}\n")).collect();
    Ok(Said { code: i32::from(!errors.is_empty()), errors, ..said })
}

/// What whoever just linked a pull request may not know: that it can close some of what is open.
pub async fn waiting(boite: &Boite, thread: ThreadId) -> Option<String> {
    let status = Some(vec![IncidentStatus::Open, IncidentStatus::InProgress]);
    let scope = Scope { thread_id: Some(thread), project_id: None };
    // Where there is no register, there is nothing to say.
    let open = boite.ask::<List>(&ListParams { scope, status, ..ListParams::default() }).await.ok()?.counts;
    let count = open.open + open.in_progress;
    (count > 0).then(|| {
        format!(
            "{count} open incidents in this project (boite incidents --query <words>). For each one it fixes: boite \
             incidents fix <n> --pr <url>, and the merge closes it. Name none of them on GitHub."
        )
    })
}

async fn change(boite: Boite, what: impl Fn(&Boite) -> Result<UpdateParams>) -> Result<Said> {
    let (incident_id, scope) = (number(&boite)?, scope(&boite).await?);
    let incident = boite.call::<Update>(UpdateParams { incident_id, scope, ..what(&boite)? }).await?;
    Said::new([row(&incident)], &incident)
}

fn row(incident: &Incident) -> String {
    let Incident { id, priority, status, title, tags, reports, .. } = incident;
    let who = incident.assignee.as_ref().map(|actor| format!(" @{}", actor.label)).unwrap_or_default();
    let tags = if tags.is_empty() { String::new() } else { format!(" [{}]", tags.join(", ")) };
    let times = if *reports > 1 { format!(" (x{reports})") } else { String::new() };
    format!("!{id} {priority:?} {status}{who} {title}{tags}{times}")
}

/// The thread of the agent, or what the owner names.
async fn scope(boite: &Boite) -> Result<Scope> {
    let project_id = match boite.args.text("--project") {
        Some(named) => Some(project(boite, named).await?),
        None => None,
    };
    let thread_id: Option<ThreadId> = match project_id {
        Some(_) if boite.agent.is_none() && !boite.args.has("--thread") => None,
        _ => Some(boite.thread()?),
    };
    Ok(Scope { thread_id, project_id })
}

/// A project by its id, or as an agent knows it: by its name or its folder.
async fn project(boite: &Boite, named: &str) -> Result<ProjectId> {
    if let Ok(id) = named.parse() {
        return Ok(id);
    }
    let known = match boite.agent {
        Some(thread_id) => boite.call::<agent::Projects>(ThreadParams { thread_id }).await?,
        None => {
            let all = boite.call::<projects::List>(Empty {}).await?;
            return Ok(rows::of_owner(&all, named)?.id);
        }
    };
    Ok(rows::project(&known, named, |one| [one.id.as_str(), &one.path, &one.name])?.id)
}

fn number(boite: &Boite) -> Result<u32> {
    let id = numbered(boite.args.words.first().map_or("nothing", String::as_str))?;
    boite.no_more_than(1).map(|()| id)
}

fn numbered(word: &str) -> Result<u32> {
    match word.strip_prefix('!').unwrap_or(word).parse() {
        Ok(id) if id > 0 => Ok(id),
        _ => usage!("incidents needs an incident number such as 12 or !12, not {word}"),
    }
}

fn why(boite: &Boite, what: &str) -> Result<String> {
    match boite.args.text("--why").or(boite.args.text("--note")) {
        Some(why) => Ok(why.into()),
        None => usage!("{} needs --why <{what}>", boite.called),
    }
}

fn one_of<T: DeserializeOwned>(option: &str, named: &str, among: &str) -> Result<T> {
    match api::from_value(&named.into()) {
        Ok(one) => Ok(one),
        Err(_) => usage!("{option} is {among}, not {named}"),
    }
}

/// Each `--tag` names one, or several with commas between.
fn tags(args: &Args) -> Option<Vec<String>> {
    let tags: Vec<_> = args.all("--tag").flat_map(listed).map(String::from).collect();
    (!tags.is_empty()).then_some(tags)
}
