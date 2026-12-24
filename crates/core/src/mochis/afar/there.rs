//! What a mochi here asks the machine of other projects for. That machine decides, and its answer changes the desk.

use super::{
    desk, here,
    leases::{self, describe, projects, reason},
    reached, version, wire,
    wire::Lease,
};
use crate::{
    App, agent,
    error::{Error, Result, refuse},
    group::{
        self, Member,
        ask::{self, OUT, Operation},
    },
    mochis::{Mochi, of_thread, pass::reader},
    router::Ctx,
    store::View,
    team::{
        Wanted,
        far::{self, there as elsewhere, unread, wire::Runs},
    },
    token,
};
use api::{
    DONE, Done, ThreadId,
    agent::{SpawnThreadParams, Spawned, ThreadLink},
    letters::LetterStatus,
    mochis::{Origin, Watch},
    residents::{ActParams, Acted, AnswerParams, Detail, ListParams, ReadParams, Row, SendParams, Sent},
    threads::Thread,
};
use serde_json::Value;

/// A mochi here, and the machine that it asks for something.
struct Asker {
    app: &'static App,
    mochi: Mochi,
    to: Member,
    /// How agents name that machine.
    called: String,
}

/// What a mochi reads when it asked in vain, but for the machine.
#[derive(Clone, Copy)]
struct Words {
    /// "... is too old to `what`".
    what: &'static str,
    away: &'static str,
}

const READS: Words = Words {
    what: "let a mochi of another machine look after its projects",
    away: "its events reach you once it is back",
};
const STARTS: Words = Words {
    what: "start threads for a mochi of another machine",
    away: "the same --request-id later answers the thread if it started there",
};

impl Asker {
    /// The mochi of a conversation, for the method `what`.
    fn new(app: &'static App, thread: ThreadId, machine: &str, what: &str) -> Result<Self> {
        app.read(|view| {
            let Some(mochi) = of_thread(view, thread)? else {
                refuse!("{what}: expected the conversation of a personal mochi");
            };
            let to = far::named(view, machine, what)?;
            if !leases::is_one(&mochi) {
                let (own, name) = (mochi.name(), &to.card.name);
                refuse!(
                    "{what}.machine: {own} is not a personal mochi, so it does not look after the projects of {name}"
                );
            }
            let called = far::called(&group::others(view, app)?, &to);
            Ok(Self { app, mochi, to, called })
        })
    }

    /// The same for what is only read, which a pass does in the place of its mochi.
    fn reading(app: &'static App, thread: ThreadId, machine: &str, what: &str) -> Result<Self> {
        Self::new(app, app.read(|view| reader(view, thread))?, machine, what)
    }

    fn id(&self) -> &str {
        &self.to.card.core_id
    }

    /// Asks with what the mochi follows there. Gives the version of that too.
    async fn ask<O: Operation>(&self, words: Words, body: impl FnOnce(Lease) -> O::Body) -> Result<(O::Answer, i64)> {
        let (lease, v) = self.app.write(|tx| {
            let v = version(tx)?;
            Ok((leases::of(tx, &self.mochi, self.id(), v)?, v))
        })?;
        let answer = ask::ask::<O>(self.app, &self.to, &body(lease)).await;
        reached(self.app, self.id(), answer.as_ref().err().map(|error| describe(&self.to, error)))?;
        Ok((answer.map_err(|error| self.failure(error, words))?, v))
    }

    fn failure(&self, error: Error, Words { what, away }: Words) -> Error {
        let (name, called) = (&self.to.card.name, &self.called);
        let refused = match error {
            Error::Unavailable(why) => {
                return Error::Unavailable(format!("{called} is unreachable ({}); {away}", reason(name, &why)));
            }
            Error::Refused(why) if why == here::OFF => format!(
                "{name} does not let the mochis of the other machines of its group look after its projects; propose \
                 the switch to the user with boite settings request groupBots true --machine {called} --why \"<what \
                 you look after there>\""
            ),
            Error::Refused(why) if why == OUT => format!("{name} removed this machine from its group"),
            Error::Refused(why) if far::is_unknown(&why) => {
                format!("Boite on {name} is too old to {what}; the owner updates it in Settings, Machines and updates")
            }
            Error::Refused(why) => format!("{called}: {why}"),
            _ => return unread(&self.to),
        };
        Error::Refused(refused)
    }

    fn no_thread(&self) -> Error {
        Error::Unavailable(format!("{} sent no thread", self.to.card.name))
    }

    fn placed(&self, row: Row) -> Row {
        Row { machine: Some(self.called.clone()), ..row }
    }

    fn follow(&self, row: Row, origin: Origin, revision: i64, asked: i64) -> Result<()> {
        let mochi = self.mochi.profile.id;
        self.app.write(|tx| desk::follow(tx, mochi, self.id(), row, origin, revision, asked))
    }

    fn stands(&self, row: &Row, revision: i64) -> Result<()> {
        self.app.write(|tx| desk::stands(tx, self.mochi.profile.id, self.id(), row.clone(), false, revision))
    }

    /// A conversation there, with the revision of what is said of it and the version of the question.
    async fn detail(&self, target: ThreadId) -> Result<(Detail, i64, i64)> {
        let (told, v) = self.ask::<ask::BotThread>(READS, |lease| wire::Thread { lease, target }).await?;
        let revision = revision(&told);
        let detail = serde_json::from_value::<Detail>(told).map_err(|_| self.no_thread())?;
        Ok((detail, revision, v))
    }
}

fn revision(told: &Value) -> i64 {
    told["revision"].as_i64().unwrap_or_default()
}

pub async fn list(app: &'static App, asked: ListParams, machine: &str) -> Result<Vec<Row>> {
    let asker = Asker::reading(app, asked.thread_id, machine, "resident.threads")?;
    let (project, archived) = (asked.project, asked.archived == Some(true));
    let body = |lease| wire::Threads { lease, project, archived, check_only: false };
    let rows = match asker.ask::<ask::BotThreads>(READS, body).await?.0 {
        wire::Rows::Are(rows) => rows,
        wire::Rows::May(_) => vec![],
    };
    Ok(rows.into_iter().map(|row| asker.placed(row)).collect())
}

pub async fn read(app: &'static App, asked: ReadParams, machine: &str) -> Result<Detail> {
    let asker = Asker::reading(app, asked.thread_id, machine, "resident.thread")?;
    let (detail, revision, _) = asker.detail(asked.target).await?;
    asker.stands(&detail.thread, revision)?;
    Ok(Detail { thread: asker.placed(detail.thread), ..detail })
}

pub async fn act(app: &'static App, asked: ActParams, machine: &str) -> Result<Acted> {
    let ActParams { on: ReadParams { thread_id, target, .. }, action, title, project, recovery } = asked;
    let asker = Asker::new(app, thread_id, machine, "resident.act")?;
    let body = |lease| wire::Act { lease, target, action, title, project, recovery };
    let wire::Done { thread, revision, .. } = asker.ask::<ask::BotAct>(READS, body).await?.0;
    let row = thread.ok_or_else(|| asker.no_thread())?;
    asker.stands(&row, revision)?;
    Ok(Acted { thread: asker.placed(row) })
}

pub async fn answer(app: &'static App, asked: AnswerParams, machine: &str) -> Result<Done> {
    let AnswerParams { on: ReadParams { thread_id, target, .. }, question_id, option_ids, text, skip } = asked;
    let asker = Asker::new(app, thread_id, machine, "resident.answer")?;
    let skip = skip == Some(true);
    let body = |lease| wire::Answer { lease, target, question_id, option_ids, text, skip };
    let (wire::Done { thread, revision, .. }, v) = asker.ask::<ask::BotAnswer>(READS, body).await?;
    let found = match thread {
        Some(row) => Some((row, revision, v)),
        // An older Boite took the answer and says nothing of the conversation.
        None => asker.detail(target).await.ok().map(|(detail, revision, v)| (detail.thread, revision, v)),
    };
    // It answered for its person: that one is on its desk from now on.
    if let Some((row, revision, v)) = found {
        asker.follow(row, Origin::Touched, revision, v)?;
    }
    Ok(DONE)
}

pub async fn send(ctx: Ctx, asked: SendParams) -> Result<Sent> {
    let SendParams { thread_id, machine, target, text, request_id } = asked;
    if request_id.is_empty() || request_id.chars().count() > 128 {
        return Err(Error::Invalid("resident.send.requestId: expected 1 to 128 characters".into()));
    }
    let asker = Asker::new(ctx.app, thread_id, &machine, "resident.send")?;
    // The same request writes the same letter, which that machine takes once.
    let id = format!("gb-{}", &token::hash(format!("{}\n{request_id}", asker.mochi.profile.id))[..40]);
    let body = |lease| wire::Send { lease, target, text, id: id.clone() };
    let (wire::Sent { followed, thread, revision, .. }, v) = asker.ask::<ask::BotSend>(READS, body).await?;
    if let Some(row) = thread.filter(|_| followed != Some(false)) {
        asker.follow(row, Origin::Touched, revision, v)?;
    }
    Ok(Sent { id, status: LetterStatus::Received })
}

/// Puts a conversation of another machine on the desk of a mochi, or takes it off.
pub async fn watch(
    app: &'static App,
    mochi: Mochi,
    machine: &str,
    target: ThreadId,
    watched: bool,
) -> Result<Option<Watch>> {
    const WHAT: &str = "agents.watch";
    if !watched {
        let to = app.read(|view| far::named(view, machine, WHAT))?;
        app.write(|tx| desk::leave(tx, mochi.profile.id, &to.card.core_id, target))?;
        return Ok(None);
    }
    let asker = Asker::new(app, mochi.thread(), machine, WHAT)?;
    let (Detail { thread: row, .. }, revision, v) = asker.detail(target).await?;
    asker.follow(row, Origin::Followed, revision, v)?;
    app.read(|view| {
        let places = desk::of(view, &mochi, api::Time::now())?;
        let place = places.into_iter().find(|(_, place)| place.machine == asker.id() && place.row.id == target);
        Ok(place.map(|place| desk::shown(app, mochi.profile.id, place)))
    })
}

/// Refuses a mochi whose child may not work in a project of another machine, by the word of that one.
pub async fn may_delegate(app: &'static App, thread: ThreadId, machine: &str, project: &str) -> Result<()> {
    let asker = Asker::new(app, thread, machine, "delegation.spawn")?;
    let body = |lease| wire::Threads { lease, project: Some(project.into()), archived: false, check_only: true };
    match asker.ask::<ask::BotThreads>(READS, body).await?.0 {
        wire::Rows::May(true) => Ok(()),
        _ => refuse!("delegation.spawn.machine: update Boite on that machine before delegating there"),
    }
}

/// The machine and the project of `<machine>/<project>`, when that names another machine of the group.
pub fn started_in(view: &View, project: &str) -> Result<Option<(String, String)>> {
    let Some((machine, name)) = project.split_once('/') else { return Ok(None) };
    let is_one = group::others(view, view.app)?.iter().any(|other| far::is_called(other, machine));
    Ok(is_one.then(|| (machine.trim().into(), name.trim().into())))
}

/// The id of a project of another machine. One that machine has not named yet may be new there: it is asked again.
async fn project(asker: &Asker, wanted: &str) -> Result<String> {
    let find = || -> Result<_> {
        let all = asker.app.read(|view| projects(view, asker.id()))?;
        let mut found: Vec<_> = all.iter().filter(|project| project.id == wanted).collect();
        if found.is_empty() {
            found = all.iter().filter(|project| project.name.trim().to_lowercase() == wanted.to_lowercase()).collect();
        }
        let ids: Vec<_> = found.into_iter().map(|project| project.id.clone()).collect();
        if ids.len() > 1 {
            let (many, name) = (ids.len(), &asker.to.card.name);
            refuse!(
                "agent.spawn.project: {many} projects are named {wanted} on {name}; name one by id: {}",
                ids.join(", ")
            );
        }
        Ok(ids.into_iter().next().ok_or(all))
    };
    if let Ok(id) = find()? {
        return Ok(id);
    }
    leases::tell(asker.app, &asker.to).await.map_err(|error| asker.failure(error, STARTS))?;
    match find()? {
        Ok(id) => Ok(id),
        Err(all) => {
            let (name, called) = (&asker.to.card.name, &asker.called);
            let labels: Vec<_> = all.iter().map(|project| format!("{called}/{}", project.name)).collect();
            let there = match labels.len() {
                0 => format!("{called} listed none"),
                _ => format!("there it may start threads in {}", labels.join(", ")),
            };
            refuse!("agent.spawn.project: {wanted} is not an open project of {name}; {there}, and here in any project")
        }
    }
}

/// Has the mochi of `from` start a conversation in a project of another machine, which is on its desk from then on.
pub async fn start(
    ctx: Ctx,
    from: Thread,
    asked: SpawnThreadParams,
    title: String,
    (machine, wanted): (&str, &str),
) -> Result<Spawned> {
    let (app, source) = (ctx.app, from.id);
    let SpawnThreadParams { prompt, worktree, context, request_id, model, effort, speed, .. } = asked;
    let asker = Asker::new(app, source, machine, "agent.spawn")?;
    let project = project(&asker, wanted.trim()).await?;
    let wanted = Wanted { model, effort, speed, ..Wanted::default() };
    let (route, _) = elsewhere::route(app, &from, &asker.to, &wanted).await?;
    let body = |lease| wire::Start {
        lease,
        project,
        prompt: prompt.trim().into(),
        title,
        worktree: worktree == Some(true),
        context,
        request_id,
        agent: Runs { route, permission_mode: from.permission_mode },
    };
    let (told, v) = asker.ask::<ask::BotStart>(STARTS, body).await?;
    let (name, revision) = (&asker.to.card.name, revision(&told));
    if serde_json::from_value::<wire::Withdrawn>(told.clone()).is_ok_and(|told| told.withdrawn) {
        refuse!("The thread already started on {name} before access changed. Do not start it again.");
    }
    let text = told.to_string();
    let read = (serde_json::from_str::<Spawned>(&text), serde_json::from_value::<Row>(told["row"].clone()));
    let (Ok(spawned), Ok(row)) = read else { return Err(unread(&asker.to)) };
    let thread = spawned.thread.read().map_err(|_| unread(&asker.to))?;
    if spawned.address.core_id != asker.id() || row.id != thread.id {
        return Err(unread(&asker.to));
    }
    asker.follow(row, Origin::Started, revision, v)?;
    let (id, project) = (thread.id, spawned.project.clone());
    app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let at = format!("{}/{id}", asker.called);
        let text = format!("Started thread \"{}\" ({at}) in project {project} on {name}.", thread.title);
        let link = ThreadLink {
            thread_id: id,
            title: thread.title.clone(),
            project_id: thread.project_id,
            project: Some(project.clone()),
            machine: Some(name.clone()),
        };
        agent::note(tx, source, text, link)
    })?;
    Ok(Spawned { machine: Some(asker.called.clone()), ..spawned })
}
