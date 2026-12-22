//! Conversations that another machine sends here. Each comes in steps, and is seen by nobody before the last.
//!
//! What was decided of one is written down for good: a question that comes late, or by a second address, has the
//! answer of the first. Until then it is held for a while only, and what it left here is taken back.

use super::{
    DOOR_CLOSED, nests,
    offer::{self, Agent, Answer, Asked, Commit, Identity, Match, Offer},
    scratch,
    work::{self, Place},
};
use crate::{
    App, accounts,
    error::{Error, Result, log, refuse},
    group::{self, Member},
    messages, projects,
    providers::models,
    settings::settings,
    store::{Db, Row, Tx, View},
    threads,
    timers::{self, Timer},
    turns, worktrees,
};
use api::{
    DONE, MessageId, Time, TurnId,
    accounts::Account,
    messages::{Head, MessageState, Role},
    moves::{End, Link, Notice},
    projects::Project,
    threads::{Thread, TitleSource},
    worktrees::Start,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path, time::Duration};
use tokio::{fs, io::AsyncWriteExt};

/// How long something is held for a machine that says nothing more, and how much at once.
const LEASE: Duration = Duration::from_secs(120);
const MOST: i64 = 8;
const GIVEN_UP: &str = "The source discarded this move";
const EXPIRED: &str = "The prepared move expired. Try moving the thread again.";
const CHANGED: &str = "The destination checkout changed during the move";

#[derive(Serialize, Deserialize)]
struct Arrival {
    /// The machine it comes from, and its name there.
    id: String,
    stage: Stage,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "camelCase")]
enum Stage {
    /// Its files come, piece by piece.
    Receiving,
    /// They are put in their place.
    Placing {
        place: Option<Place>,
    },
    /// It waits for the word of the other machine.
    Ready(Box<Ready>),
    Here {
        thread: Link,
    },
    Refused {
        reason: String,
    },
}

/// All that a conversation will be.
#[derive(Clone, Serialize, Deserialize)]
struct Ready {
    place: Option<Place>,
    thread: Thread,
    project: Project,
    from: Link,
    history: offer::History,
}

impl Row for Arrival {
    const TABLE: &'static str = "arrivals";
    const NAME: &'static str = "conversation from another machine";
    type Id = String;

    fn id(&self) -> String {
        self.id.clone()
    }
}

/// Lets a machine send something only if a person allowed it here.
fn gate(db: &Db) -> Result<()> {
    if settings(db)?.group_threads { Ok(()) } else { Err(Error::Refused(DOOR_CLOSED.into())) }
}

/// One step of a move that comes here. Whoever asks may stop waiting: what was begun still ends one way or the other.
pub async fn hear(app: &'static App, from: Member, asked: Asked) -> Result<Answer> {
    tokio::spawn(answer(app, from, asked)).await?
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
    let stage = app.read(|view| view.find::<Arrival>(id.clone()))?.map(|known| known.stage);
    match (asked, stage) {
        (Asked::Chunk { .. } | Asked::Discard { .. }, Some(Stage::Here { .. } | Stage::Refused { .. })) => {
            Ok(Answer::Done(DONE))
        }
        (_, Some(Stage::Here { thread })) => Ok(Answer::Thread { thread }),
        (Asked::Prepare(_), Some(Stage::Refused { reason })) => Err(Error::Refused(reason)),
        (_, Some(Stage::Refused { reason })) => Ok(Answer::Refused { refused: reason }),
        (Asked::Discard { .. }, stage) => {
            give_up(app, &id, stage, GIVEN_UP).await?;
            Ok(Answer::Done(DONE))
        }
        (Asked::Activate { .. }, Some(Stage::Ready(ready))) => match publish(app, &id, &from, &ready).await? {
            Ok(thread) => Ok(Answer::Thread { thread }),
            Err(refused) => {
                give_up(app, &id, Some(Stage::Ready(ready)), &refused).await?;
                Ok(Answer::Refused { refused })
            }
        },
        (Asked::Activate { .. }, stage) => {
            give_up(app, &id, stage, EXPIRED).await?;
            Ok(Answer::Refused { refused: EXPIRED.into() })
        }
        (Asked::Chunk { index, data, .. }, None | Some(Stage::Receiving)) => {
            hold(app, &id)?;
            keep(&scratch(app, &id), index, &data).await?;
            Ok(Answer::Done(DONE))
        }
        // It came twice, and all of them did.
        (Asked::Chunk { .. }, _) => Ok(Answer::Done(DONE)),
        (Asked::Prepare(_), Some(Stage::Ready(ready))) => Ok(Answer::Thread { thread: link(&ready) }),
        // The core ended in the middle of it.
        (Asked::Prepare(_), stage @ Some(Stage::Placing { .. })) => {
            give_up(app, &id, stage, EXPIRED).await?;
            Err(Error::Refused(EXPIRED.into()))
        }
        (Asked::Prepare(offer), stage) => match prepare(app, &id, &from, *offer).await {
            Ok(thread) => Ok(Answer::Thread { thread }),
            Err(error) => {
                let stage = app.read(|view| view.find::<Arrival>(id.clone()))?.map(|known| known.stage).or(stage);
                give_up(app, &id, stage, &error.problem().message).await?;
                Err(error)
            }
        },
        (Asked::Find { .. }, _) => unreachable!("it was answered"),
    }
}

/// The projects here that are the one another machine names.
async fn find(app: &'static App, identity: &Identity, candidates: &[Commit]) -> Result<Vec<Match>> {
    let all = "WHERE NOT coalesce(data ->> 'archived', 0) AND data ->> 'kind' IS NULL ORDER BY rowid";
    let looked = app.read(|view| view.rows::<Project>(all, []))?.into_iter().map(|project| async move {
        // One whose folder is gone or cannot be read takes no conversation.
        let (own, head) = work::identity(project.path.as_ref()).await.ok().filter(|(own, _)| own.is(identity))?;
        drop(own);
        let base = match head {
            Some(_) => work::known(project.path.as_ref(), candidates).await.ok()?,
            None => None,
        };
        Some(Match { project_id: project.id.to_string(), project: project.name, head, base })
    });
    Ok(stream::iter(looked).buffered(4).filter_map(std::future::ready).collect().await)
}

/// Notes that a machine still sends something, or refuses to begin with more of it.
fn hold(app: &'static App, id: &str) -> Result<()> {
    app.write(|tx| {
        gate(tx)?;
        if tx.find::<Arrival>(id.into())?.is_none() {
            let open = "SELECT count(*) FROM arrivals WHERE stage NOT IN ('here', 'refused') AND id NOT LIKE '%/bot/%'";
            if tx.one::<i64>(open, [])?.unwrap_or_default() >= MOST {
                refuse!("This machine is receiving too many thread moves. Try again shortly.");
            }
            tx.put(&Arrival { id: id.into(), stage: Stage::Receiving })?;
        }
        lease(tx, id)
    })
}

fn lease(tx: &mut Tx, id: &str) -> Result<()> {
    timers::set(tx, &Timer::Arrival(id.into()), tx.now + LEASE)
}

/// Adds a piece to those that came before it. One that came already is the same.
async fn keep(folder: &Path, index: usize, data: &str) -> Result<()> {
    let piece = BASE64_STANDARD.decode(data).ok().filter(|piece| (1..=offer::PIECE).contains(&piece.len()));
    let Some(piece) = piece else { refuse!("data: expected one Git chunk encoded as base64") };
    let at = index.saturating_mul(offer::PIECE);
    if at.saturating_add(piece.len()) > offer::MOST {
        return Err(offer::too_large());
    }
    fs::create_dir_all(folder).await?;
    let file = folder.join("work");
    let known = fs::read(&file).await.unwrap_or_default();
    if known.get(at..at + piece.len()) == Some(&piece) {
        return Ok(());
    }
    if known.len() != at {
        refuse!("Git chunk arrived out of order");
    }
    let mut file = fs::OpenOptions::new().create(true).append(true).open(file).await?;
    file.write_all(&piece).await?;
    Ok(file.flush().await?)
}

/// Makes a conversation ready, down to the last file.
async fn prepare(app: &'static App, id: &str, from: &Member, offer: Offer) -> Result<Link> {
    offer.check()?;
    hold(app, id)?;
    let project = app.read(|view| view.get::<Project>(offer.project_id.parse().map_err(Error::Refused)?))?;
    let (identity, head) = work::identity(project.path.as_ref()).await?;
    if !offer.identity.is(&identity) || offer.workspace.is_some() != head.is_some() || project.kind.is_some() {
        refuse!("The destination folder no longer matches the source project");
    }
    let now = Time::now();
    let mut thread = app.read(|view| runs_on(view, &offer.agent, now))?;
    (thread.project_id, thread.cwd) = (Some(project.id), projects::folder_of(&project)?);
    (thread.title, thread.title_source) = (offer.from.title.clone(), TitleSource::User);
    let folder = scratch(app, id);
    let place = match &offer.workspace {
        Some(work) => {
            let data = fs::read(folder.join("work")).await.unwrap_or_default();
            fs::create_dir_all(&folder).await?;
            let _alone = app.repositories.lock(project.path.clone().into()).await;
            let own: String = thread.id.as_str().chars().rev().take(8).collect();
            let branch = work::free_branch(project.path.as_ref(), work.branch.as_deref(), &own).await?;
            let path = worktrees::place(app, &project, &branch).await?;
            let head = work.head.0.clone();
            let mut place = Place { project: project.path.clone().into(), path, branch, head, tree: None };
            // Written before it is made, for whoever has to take it back.
            let noted = Stage::Placing { place: Some(place.clone()) };
            app.write(|tx| tx.put(&Arrival { id: id.into(), stage: noted }))?;
            place.tree = Some(work::unpack(&place, work, &data, &folder).await?);
            thread.cwd = work::inside(&place, &work.subdirectory).await?.to_string_lossy().into_owned();
            thread.branch = Some(place.branch.clone());
            thread.worktree_start = Some(Start { commit: place.head.clone(), fallback: None });
            Some(place)
        }
        None => None,
    };
    let _ = fs::remove_dir_all(&folder).await;
    thread.move_note = Some(arrived(&from.card.name, &offer.from, &project, &thread.cwd));
    let ready = Ready { place, thread, project, from: offer.from, history: offer.history };
    let link = link(&ready);
    app.write(|tx| {
        tx.put(&Arrival { id: id.into(), stage: Stage::Ready(Box::new(ready)) })?;
        lease(tx, id)
    })?;
    Ok(link)
}

fn link(Ready { thread, project, .. }: &Ready) -> Link {
    Link {
        thread_id: thread.id.to_string(),
        title: thread.title.clone(),
        project_id: project.id.to_string(),
        project: project.name.clone(),
        machine: None,
    }
}

/// What its agent has to know of it.
fn arrived(machine: &str, from: &Link, project: &Project, cwd: &str) -> Notice {
    let quoted = |text: &str| Value::from(text).to_string();
    let note = format!(
        "This conversation moved from {}. The working directory is now {}. The recent messages below came from the \
         other machine. Recheck machine-specific paths and tool results here before using them.\n\n",
        quoted(machine),
        quoted(cwd)
    );
    Notice {
        from: End { project_id: from.project_id.clone(), name: from.project.clone(), cwd: String::new() },
        to: End { project_id: project.id.to_string(), name: project.name.clone(), cwd: cwd.into() },
        note,
        at: Time::now(),
        by: None,
    }
}

/// A blank conversation with the same agent if it is signed in here, or else with one that is.
pub fn runs_on(db: &View, asked: &Agent, now: Time) -> Result<Thread> {
    let accounts = db.rows::<Account>("ORDER BY rowid", [])?;
    let known = db.app.providers.available();
    let signed_in = |id: &str| accounts::first_choice(accounts.iter().filter(|account| account.provider_id == id));
    let same = known.iter().find(|provider| provider.id == asked.provider_id);
    let other = || known.iter().filter_map(|provider| Some((provider, signed_in(&provider.id)?))).next();
    let found = same.and_then(|provider| Some((provider, signed_in(&provider.id)?))).or_else(other);
    let Some((provider, account)) = found else {
        refuse!("No agent is signed in on {}", group::own_name());
    };
    let mut thread = threads::blank(now, account, String::new());
    let offered = models::offered(db, provider, account.id)?;
    let is_offered = |model: &String| offered.as_ref().is_none_or(|all| all.iter().any(|it| it.id == *model));
    if provider.id == asked.provider_id
        && let Some(model) = asked.model.clone().filter(is_offered)
    {
        (thread.model, thread.effort, thread.speed) = (Some(model), asked.effort.clone(), asked.speed.clone());
    }
    Ok(thread)
}

/// Shows a conversation to everybody, or says why it cannot be. From then on it lives here.
async fn publish(app: &'static App, id: &str, from: &Member, ready: &Ready) -> Result<Result<Link, String>> {
    let allowed = app.read(|view| {
        gate(view)?;
        group::member(view, &from.card.core_id)?;
        Ok(view.find::<Project>(ready.project.id)?.is_some_and(|now| now.path == ready.project.path))
    });
    match allowed {
        Ok(true) => {}
        Ok(false) => return Ok(Err("The destination project changed during the move".into())),
        Err(Error::Refused(why)) => return Ok(Err(why)),
        Err(error) => return Err(error),
    }
    if let Some(place) = &ready.place
        && !work::is_untouched(place).await
    {
        return Ok(Err(CHANGED.into()));
    }
    app.write(|tx| {
        let thread = Thread { created_at: tx.now, updated_at: tx.now, ..ready.thread.clone() };
        threads::open_new(tx, &thread)?;
        write_history(tx, &thread, &ready.history, "thread")?;
        let thread = link(ready);
        tx.put(&Arrival { id: id.into(), stage: Stage::Here { thread: thread.clone() } })?;
        timers::unset(tx, &Timer::Arrival(id.into()))?;
        Ok(Ok(thread))
    })
}

/// What was said elsewhere, as turns that are over.
pub fn write_history(tx: &mut Tx, thread: &Thread, history: &offer::History, came: &str) -> Result<()> {
    let mut turns = BTreeMap::<usize, (TurnId, Time, Time)>::new();
    for said in &history.messages {
        let turn = turns.entry(said.turn).or_insert_with(|| (TurnId::new(), said.at, said.at));
        turn.2 = turn.2.max(said.at);
    }
    for (id, began, ended) in turns.values() {
        turns::add_past(tx, thread, *id, *began, *ended)?;
    }
    let mut add = |role, text: String, turn_id, created_at| {
        let state = MessageState::Complete;
        messages::add(
            tx,
            Head { id: MessageId::new(), thread_id: thread.id, turn_id, role, state, created_at },
            &[text.into()],
        )
    };
    if let Some(first) = history.messages.first().filter(|_| history.omitted > 0) {
        let text = format!("{} older messages stayed on the machine this {came} came from.", history.omitted);
        add(Role::System, text, turns[&first.turn].0, first.at)?;
    }
    for said in &history.messages {
        add(said.role, said.text.clone(), turns[&said.turn].0, said.at)?;
    }
    Ok(())
}

/// Nothing will come of it: what it left here goes, then it is said once and for all.
async fn give_up(app: &'static App, id: &str, stage: Option<Stage>, reason: &str) -> Result<()> {
    let place = match stage {
        Some(Stage::Placing { place }) => place,
        Some(Stage::Ready(ready)) => ready.place,
        _ => None,
    };
    if let Some(place) = place {
        let _alone = app.repositories.lock(place.project.clone()).await;
        if let Err(error) = work::remove(&place).await {
            log!("moves: {}", error.problem().message);
        }
    }
    let _ = fs::remove_dir_all(scratch(app, id)).await;
    app.write(|tx| {
        tx.put(&Arrival { id: id.into(), stage: Stage::Refused { reason: reason.into() } })?;
        timers::unset(tx, &Timer::Arrival(id.into()))
    })
}

/// A machine said nothing for long. It may be about to: then it counts from there.
pub fn expire(tx: &mut Tx, id: String) {
    tx.then(move |app| {
        tokio::spawn(async move {
            let _alone = app.repositories.lock(scratch(app, &id)).await;
            if nests::is_one(&id) {
                return nests::expire(app, &id).await;
            }
            let timer = serde_json::to_string(&Timer::Arrival(id.clone()));
            let known = app.read(|view| {
                let again = view.one::<i64>("SELECT 1 FROM timers WHERE what = ?1", [timer?])?;
                Ok(view.find::<Arrival>(id.clone())?.map(|known| known.stage).filter(|_| again.is_none()))
            });
            let over = match known {
                Ok(Some(Stage::Here { .. } | Stage::Refused { .. }) | None) => return,
                Ok(stage) => give_up(app, &id, stage, EXPIRED).await,
                Err(error) => Err(error),
            };
            over.unwrap_or_else(|error| log!("moves: {error:?}"));
        });
    });
}

/// The core starts. What it was cut in is not whole.
pub fn recover(tx: &mut Tx) -> Result<()> {
    let cut: Vec<String> = tx.all("SELECT id FROM arrivals WHERE stage = 'placing'", [], |row| row.get(0))?;
    for id in cut {
        if nests::is_one(&id) {
            nests::recover(tx, id)?;
            continue;
        }
        timers::set(tx, &Timer::Arrival(id), tx.now)?;
    }
    Ok(())
}

/// What the Boite before this one answered to a machine.
pub fn answered(tx: &mut Tx, id: String, answer: Value) -> Result<()> {
    let stage = match serde_json::from_value(answer)? {
        Answer::Thread { thread } => Stage::Here { thread },
        Answer::Refused { refused } => Stage::Refused { reason: refused },
        _ => return Ok(()),
    };
    tx.put(&Arrival { id, stage })
}
