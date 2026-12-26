//! A conversation from another machine: made ready down to its last file, then shown once that one says so.

use super::{
    DOOR_CLOSED,
    arrivals::{self, EXPIRED, Place, Stage, add, give_up, hold, write_history},
    offer::{self, Agent, Answer, Asked, Commit, History, Identity, Match, Offer, Work},
    scratch, work,
};
use crate::{
    App, accounts,
    error::{Error, Result, refuse},
    group::{self, Member},
    projects,
    providers::models,
    settings::settings,
    store::Db,
    threads, worktrees,
};
use api::{
    DONE, Time,
    accounts::Account,
    moves::{End, Link, Notice},
    projects::Project,
    providers::{Model, resolve},
    threads::{Thread, TitleSource},
    worktrees::Start,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::fs;

/// All that a conversation will be.
#[derive(Clone, Serialize, Deserialize)]
pub struct Ready {
    pub place: Option<work::Place>,
    thread: Thread,
    project: Project,
    from: Link,
    history: History,
}

impl Ready {
    fn link(&self) -> Link {
        Link {
            thread_id: self.thread.id.to_string(),
            title: self.thread.title.clone(),
            project_id: self.project.id.to_string(),
            project: self.project.name.clone(),
            machine: None,
        }
    }
}

/// Lets a machine send something only if a person allowed it here.
fn gate(db: &Db) -> Result<()> {
    if settings(db)?.group_threads { Ok(()) } else { Err(Error::Refused(DOOR_CLOSED.into())) }
}

/// One step of a move that comes here. Whoever asks may stop waiting: what was begun still ends one way or the other.
pub async fn hear(app: &'static App, from: Member, asked: Asked) -> Result<Answer> {
    host::task::spawn(answer(app, from, asked)).await?
}

async fn answer(app: &'static App, from: Member, asked: Asked) -> Result<Answer> {
    let id = match &asked {
        Asked::Find { identity, candidates } => {
            app.read(|view| gate(view))?;
            offer::check_find(identity, candidates)?;
            return find(app, identity, candidates).await.map(Answer::Found);
        }
        Asked::Chunk { id, .. } | Asked::Activate { id } | Asked::Discard { id } => id,
        Asked::Prepare(offer) => &offer.id,
    };
    offer::check_id(id)?;
    let id = format!("{}/{id}", from.card.core_id);
    // Its steps come one after the other, those that come twice too.
    let _alone = app.repositories.lock(scratch(app, &id)).await;
    let is_last = matches!(asked, Asked::Activate { .. });
    let stage = app.read(|view| arrivals::stage(view, &id))?;
    let made = match (asked, stage) {
        (Asked::Chunk { .. } | Asked::Discard { .. }, Some(Stage::Here { .. } | Stage::Refused { .. })) => {
            return Ok(Answer::Done(DONE));
        }
        (_, Some(Stage::Here { thread })) => Ok(thread),
        (Asked::Prepare(_), Some(Stage::Refused { reason })) => return Err(Error::Refused(reason)),
        (_, Some(Stage::Refused { reason })) => return Ok(Answer::Refused { refused: reason }),
        (Asked::Discard { .. }, _) => {
            give_up(app, &id, "The source discarded this move").await?;
            return Ok(Answer::Done(DONE));
        }
        (Asked::Chunk { index, data, .. }, None | Some(Stage::Receiving)) => {
            keep(app, &id, index, &data).await?;
            return Ok(Answer::Done(DONE));
        }
        // It came twice, and all of them did.
        (Asked::Chunk { .. }, _) => return Ok(Answer::Done(DONE)),
        (Asked::Prepare(_), Some(Stage::Ready(ready))) => Ok(ready.link()),
        (Asked::Prepare(offer), None | Some(Stage::Receiving)) => prepare(app, &id, &from, *offer).await,
        (Asked::Activate { .. }, Some(Stage::Ready(ready))) => publish(app, &id, &from, &ready).await,
        // The core ended in the middle of it, or it waited for too long.
        _ => Err(Error::Refused(EXPIRED.into())),
    };
    match made {
        Ok(thread) => Ok(Answer::Thread { thread }),
        Err(Error::Refused(refused)) if is_last => {
            give_up(app, &id, &refused).await?;
            Ok(Answer::Refused { refused })
        }
        // It may be shown when that is asked again.
        Err(error) if is_last => Err(error),
        Err(error) => {
            give_up(app, &id, &error.problem().message).await?;
            Err(error)
        }
    }
}

/// The projects here that are the one another machine names. One that was put away comes back with the conversation.
async fn find(app: &'static App, identity: &Identity, candidates: &[Commit]) -> Result<Vec<Match>> {
    let all = "WHERE data ->> 'kind' IS NULL ORDER BY coalesce(data ->> 'archived', 0), rowid";
    let looked = app.read(|view| view.rows::<Project>(all, []))?.into_iter().map(|project| async move {
        // One whose folder is gone or cannot be read takes no conversation.
        let (_, head) = work::identity(project.path.as_ref()).await.ok().filter(|(own, _)| own.is(identity))?;
        let base = if head.is_some() { work::known(project.path.as_ref(), candidates).await.ok()? } else { None };
        Some(Match { project_id: project.id.to_string(), project: project.name, head, base })
    });
    Ok(stream::iter(looked).buffered(4).filter_map(std::future::ready).collect().await)
}

/// Adds a piece to those that came before it.
async fn keep(app: &'static App, id: &str, index: usize, data: &str) -> Result<()> {
    app.write(|tx| {
        gate(tx)?;
        hold(tx, id)
    })?;
    let piece = BASE64_STANDARD.decode(data).ok().filter(|piece| (1..=offer::PIECE).contains(&piece.len()));
    let Some(piece) = piece else { refuse!("data: expected one Git chunk encoded as base64") };
    let at = index.saturating_mul(offer::PIECE);
    let end = at.saturating_add(piece.len());
    if end > offer::MOST {
        return Err(offer::too_large());
    }
    let folder = scratch(app, id);
    fs::create_dir_all(&folder).await?;
    if add(&folder.join("work"), at as u64, &piece)? < end as u64 {
        refuse!("Git chunk arrived out of order");
    }
    Ok(())
}

/// Makes a conversation ready, down to the last file.
async fn prepare(app: &'static App, id: &str, from: &Member, offer: Offer) -> Result<Link> {
    offer.check()?;
    let (project, mut thread) = app.write(|tx| {
        gate(tx)?;
        hold(tx, id)?;
        let project = tx.get::<Project>(offer.project_id.parse().map_err(Error::Refused)?)?;
        let Some(thread) = runs_on(tx, app, &offer.agent)? else {
            refuse!("No agent is signed in on {}", group::own_name());
        };
        Ok((project, thread))
    })?;
    let (identity, head) = work::identity(project.path.as_ref()).await?;
    if !offer.identity.is(&identity) || offer.workspace.is_some() != head.is_some() || project.kind.is_some() {
        refuse!("The destination folder no longer matches the source project");
    }
    (thread.project_id, thread.cwd) = (Some(project.id), projects::folder_of(&project, &offer.from.title)?);
    (thread.title, thread.title_source) = (offer.from.title.clone(), TitleSource::User);
    let place = match &offer.workspace {
        Some(work) => Some(settle(app, id, &project, &mut thread, work).await?),
        None => None,
    };
    let _ = fs::remove_dir_all(scratch(app, id)).await;
    thread.move_note = Some(notice(&from.card.name, &offer.from, &project, &thread.cwd));
    let ready = Ready { place, thread, project, from: offer.from, history: offer.history };
    let link = ready.link();
    app.write(|tx| arrivals::put(tx, id, Stage::Ready(Box::new(ready))))?;
    Ok(link)
}

/// Puts the files of a conversation in a worktree of its own.
async fn settle(
    app: &'static App,
    id: &str,
    project: &Project,
    thread: &mut Thread,
    work: &Work,
) -> Result<work::Place> {
    let folder = scratch(app, id);
    fs::create_dir_all(&folder).await?;
    let data = fs::read(folder.join("work")).await.unwrap_or_default();
    let _alone = worktrees::gate(app, &project.path).await;
    let own: String = thread.id.as_str().chars().rev().take(8).collect();
    let branch = work::free_branch(project.path.as_ref(), work.branch.as_deref(), &own).await?;
    let path = worktrees::place(app, project, &branch).await?;
    let head = work.head.0.clone();
    let mut place = work::Place { project: project.path.clone().into(), path, branch, head, tree: None };
    let noted = Stage::Placing { place: Place::Worktree(place.clone()) };
    app.write(|tx| arrivals::put(tx, id, noted))?;
    place.tree = Some(work::unpack(&place, work, &data, &folder).await?);
    thread.cwd = work::inside(&place, &work.subdirectory).await?.to_string_lossy().into_owned();
    thread.branch = Some(place.branch.clone());
    thread.worktree_start = Some(Start { commit: place.head.clone(), fallback: None, diverged: None });
    Ok(place)
}

/// What its agent has to know of it.
fn notice(machine: &str, from: &Link, project: &Project, cwd: &str) -> Notice {
    let quoted = |text: &str| Value::from(text).to_string();
    let note = format!(
        "This conversation moved from {}. The working directory is now {}. The recent messages below came from the \
         other machine. Recheck machine-specific paths and tool results here before using them.\n\n",
        quoted(machine),
        quoted(cwd)
    );
    let from = End { project_id: from.project_id.clone(), name: from.project.clone(), cwd: String::new() };
    let to = End { project_id: project.id.to_string(), name: project.name.clone(), cwd: cwd.into() };
    Notice { from, to, note, at: Time::now(), by: None }
}

/// A blank conversation with the same agent if it is signed in here, or else with one that is.
pub fn runs_on(db: &Db, app: &App, asked: &Agent) -> Result<Option<Thread>> {
    let accounts = db.rows::<Account>("ORDER BY rowid", [])?;
    let known = app.providers.available();
    let signed_in = |id: &str| accounts::first_choice(accounts.iter().filter(|account| account.provider_id == id));
    let same = known.iter().find(|provider| provider.id == asked.provider_id);
    let other = || known.iter().filter_map(|provider| Some((provider, signed_in(&provider.id)?))).next();
    let found = same.and_then(|provider| Some((provider, signed_in(&provider.id)?))).or_else(other);
    let Some((provider, account)) = found else { return Ok(None) };
    let mut thread = threads::blank(Time::now(), account, String::new());
    if provider.id == asked.provider_id {
        let own = match models::offered(db, provider, account.id)? {
            Some(offered) => same_model(&offered, asked),
            None => asked.model.clone().map(|model| (model, asked.effort.clone())),
        };
        if let Some((model, effort)) = own {
            (thread.model, thread.effort, thread.speed) = (Some(model), effort, asked.speed.clone());
        }
    }
    Ok(Some(thread))
}

/// The model of an agent by the name it has here, and how hard it thinks if it still can. Its old name may say that too.
fn same_model(offered: &[Model], asked: &Agent) -> Option<(String, Option<String>)> {
    let (model, alias) = resolve(offered, asked.model.as_deref()?)?;
    let effort = asked.effort.as_ref().or(alias.and_then(|alias| alias.effort.as_ref()));
    let is_level = |effort: &&String| model.effort.iter().flat_map(|all| &all.levels).any(|level| level.id == **effort);
    Some((model.id.clone(), effort.filter(is_level).cloned()))
}

/// Shows a conversation to everybody, or refuses to. From then on it lives here.
async fn publish(app: &'static App, id: &str, from: &Member, ready: &Ready) -> Result<Link> {
    let now = app.read(|view| {
        gate(view)?;
        group::member(view, &from.card.core_id)?;
        view.find::<Project>(ready.project.id)
    })?;
    if now.is_none_or(|now| now.path != ready.project.path) {
        refuse!("The destination project changed during the move");
    }
    if let Some(place) = &ready.place
        && !work::is_untouched(place).await
    {
        refuse!("The destination checkout changed during the move");
    }
    app.write(|tx| {
        let thread = Thread { created_at: tx.now, updated_at: tx.now, ..ready.thread.clone() };
        threads::open_new(tx, &thread)?;
        write_history(tx, &thread, &ready.history, "thread")?;
        arrivals::put(tx, id, Stage::Here { thread: ready.link() })?;
        Ok(ready.link())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_model_is_found_by_its_old_names_and_thinks_as_hard_as_it_can_here() {
        let levels = json!([{ "id": "low", "label": "Low" }, { "id": "xhigh", "label": "Extra high" }]);
        let offered: Vec<Model> = serde_json::from_value(json!([
            { "id": "plain", "name": "Plain" },
            { "id": "deep", "name": "Deep", "effort": { "levels": levels },
              "aliases": [{ "id": "deep-xhigh", "effort": "xhigh" }, { "id": "deep-old" }] },
        ]))
        .unwrap();
        for (model, effort, own) in [
            ("deep", Some("low"), Some(("deep", Some("low")))),
            ("deep", Some("max"), Some(("deep", None))),
            ("deep-xhigh", None, Some(("deep", Some("xhigh")))),
            ("deep-xhigh", Some("low"), Some(("deep", Some("low")))),
            ("deep-old", None, Some(("deep", None))),
            ("plain", Some("low"), Some(("plain", None))),
            ("gone", Some("low"), None),
        ] {
            let asked = json!({ "providerId": "echo", "model": model, "effort": effort, "speed": null, "permissionMode": "default" });
            let found = same_model(&offered, &serde_json::from_value(asked).unwrap());
            let found = found.as_ref().map(|(model, effort)| (&**model, effort.as_deref()));
            assert_eq!(found, own, "{model} {effort:?}");
        }
    }
}
