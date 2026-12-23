//! Councils: several models answer one request, each alone and read-only, and their answers go back as one letter.
//!
//! A council is one row, the [`Council`] that clients see, and [`perform`] is the only way to write it. What was said in
//! its salon is rows too, each a [`Post`]. A member is a [child](crate::team) of the conversation that started it, whose
//! turns end [here](ended), and it is asked again in the same conversation at each round. So a round goes on whatever
//! happens to the core: its members outlive it, and its end is a [timer](due).
//!
//! The salon is a conversation in which no agent works. It is a child as well, so it leaves and comes back with the
//! conversation that started the council, and is on no list of its own.

mod advance;
mod salon;
mod seats;
mod start;
mod words;

pub use words::MEMBER;

use crate::{
    Caller,
    error::{Error, Result, refuse},
    letters, messages,
    requests::Request,
    router::Routes,
    store::{Db, Document, Row, Tx, View},
    team,
    timers::{self, Timer},
    turns,
};
use advance::Act;
use api::{
    CouncilId, ThreadId, Time,
    council::{
        AUTHOR, Again, AgainParams, Changed, CloseRound, Council, CouncilParams, Councils, Get, List, Member, OWNER,
        OwnParams, Post, SYSTEM, Scores, Start, Status, Stop, Table, Whole, Write,
    },
    letters::{Letter, Origin},
    threads::{AboutParams, Thread},
    turns::{Operation, Turn, TurnStatus},
};
use salon::{blank, post, posts};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What the name of a letter that ends a round starts with.
pub const LETTER: &str = "council:";
/// What a debate that was under way says of its end.
const REPLACED: &str =
    "Debates were replaced by the council, so this one stopped. boite delegate council starts a review.";
/// How many a client sees.
const SHOWN: u32 = 30;

pub fn routes(routes: &mut Routes) {
    routes.call::<Start, _>(start::start);
    routes.write::<Again>(again);
    routes.read::<List>(list);
    routes.read::<Get>(|view, CouncilParams { council_id }| {
        let council = find(view, &council_id)?;
        Ok(Whole { posts: posts(view, council.id)?, council })
    });
    routes.read::<Table>(|view, OwnParams { council_id, .. }| {
        let council = own(view, view.caller, &council_id)?;
        if council.legacy {
            refuse!({ "councilId": council.id }, "a debate from before the council has no scores, so no table");
        }
        Ok(Scores { table: council.table(), council })
    });
    routes.write::<Write>(salon::write);
    routes.write::<CloseRound>(|tx, CouncilParams { council_id }| {
        let council = find(tx, &council_id)?;
        if council.status != Status::Running {
            refuse!({ "councilId": council.id, "status": council.status }, "no round is under way");
        }
        close(tx, council, "closed early")
    });
    routes.write::<Stop>(|tx, OwnParams { council_id, .. }| {
        let council = own(tx, tx.caller, &council_id)?;
        let by = if tx.caller.is_agent() { "the agent that started it" } else { "the user" };
        stop(tx, council, &format!("Stopped by {by}."))
    });
}

/// By salon: whether its last round was asked for between two turns of the conversation that started it. The time this one
/// rested is no part of what the round took.
#[derive(Default, Serialize, Deserialize)]
struct AtRest(bool);

impl Document for AtRest {
    const NAME: &'static str = "council";
    type Id = ThreadId;
}

impl Row for Council {
    const TABLE: &'static str = "councils";
    const NAME: &'static str = "council";
    type Id = CouncilId;

    fn id(&self) -> CouncilId {
        self.id
    }

    fn written(&self, _json: String, tx: &mut Tx) {
        let &Council { id: council_id, parent_thread_id: thread_id, salon_thread_id, version, .. } = self;
        tx.emit(&Changed { council_id, thread_id, salon_thread_id, version });
        team::changed(tx, thread_id);
        if !is_open(self) {
            self.members.iter().filter_map(|member| member.thread_id).for_each(|member| tx.look_at(member));
        }
    }
}

/// Whether it can have another round.
fn is_open(council: &Council) -> bool {
    matches!(council.status, Status::Running | Status::Waiting)
}

/// Whether its members have nothing more to say.
pub fn is_over(db: &Db, council: CouncilId) -> Result<bool> {
    Ok(db.find::<Council>(council)?.is_none_or(|council| !is_open(&council)))
}

/// Writes a council, then does what follows. The row is first, as whatever stops in this transaction reads it again.
/// `changes` is what its members are told of what is new.
fn perform(tx: &mut Tx, council: &mut Council, acts: Vec<Act>, changes: Option<&str>) -> Result<Council> {
    (council.updated_at, council.version) = (tx.now, council.version + 1);
    tx.put(council)?;
    match council.round_deadline {
        Some(at) => timers::set(tx, &Timer::Round(council.id), at)?,
        None => timers::unset(tx, &Timer::Round(council.id))?,
    }
    for act in acts {
        match act {
            Act::Ask(at) => ask(tx, council, &council.members[at], changes)?,
            Act::Stop(thread) => turns::stop_all(tx, thread)?,
            Act::Tidy(thread) => tidy(tx, thread)?,
            Act::Tell(since) => tell(tx, council, since)?,
        }
    }
    tx.get(council.id)
}

/// Nobody reads what a member still does by itself.
fn tidy(tx: &mut Tx, member: ThreadId) -> Result<()> {
    let is_of_a_person = |turn: &Turn| turn.execution.operation.is_none();
    if turns::active(tx, member)?.iter().any(is_of_a_person) { Ok(()) } else { turns::stop_all(tx, member) }
}

fn advance(tx: &mut Tx, mut council: Council) -> Result<Council> {
    let acts = advance::advance(&mut council);
    perform(tx, &mut council, acts, None)
}

fn ask(tx: &mut Tx, council: &Council, member: &Member, changes: Option<&str>) -> Result<()> {
    let Some(thread) = member.thread_id else { return Ok(()) };
    let owner = posts(tx, council.id)?.into_iter().filter(|post| {
        post.author == OWNER && post.round == council.round && post.to.as_ref().is_none_or(|to| *to == member.id)
    });
    let owner = owner.map(|post| post.text).collect::<Vec<_>>();
    // It was put away with the conversation that started the council, which has come back alone.
    if tx.get::<Thread>(thread)?.archived {
        tx.edit(thread, |thread: &mut Thread| (thread.archived, thread.archived_at) = (false, None))?;
    }
    let (prompt, label) = (words::prompt(council, member, changes, &owner), format!("Council round {}", council.round));
    turns::go_on(tx, thread, Operation::Delegation, prompt, &label)
}

/// Sends the answers of a round that began `since` to the conversation that started the council.
fn tell(tx: &mut Tx, council: &Council, since: Time) -> Result<()> {
    let (salon, parent) = (tx.get::<Thread>(council.salon_thread_id)?, tx.get::<Thread>(council.parent_thread_id)?);
    let whole = |member: &Member| {
        let said = member.thread_id.map(|thread| answers(tx, thread, Some(since))).transpose()?.unwrap_or_default();
        let name = |(at, (turn, _)): (usize, &(Turn, String))| {
            let first = if at == 0 { "Whole answer" } else { "Then" };
            format!("\n{first}: boite delegate result {} {}", turn.thread_id, turn.id)
        };
        Ok(said.iter().enumerate().map(name).collect::<String>())
    };
    let whole = council.members.iter().map(whole).collect::<Result<Vec<_>>>()?;
    let text = words::letter(council, &posts(tx, council.id)?, &whole);
    letters::write(tx, &letters::of_team(tx, letter(council), Origin::Result, &salon, &parent, text)?)?;
    turns::read_letters(tx, parent.id)
}

/// The letter that its last round ended with.
fn letter(council: &Council) -> String {
    format!("{LETTER}{}:{}", council.id, council.rounds_done)
}

/// The council whose round a letter tells of.
pub fn of_letter(db: &Db, letter: &Letter) -> Result<Option<Council>> {
    let id = letter.id.strip_prefix(LETTER).and_then(|id| id.split_once(':')?.0.parse::<CouncilId>().ok());
    id.map_or(Ok(None), |id| db.find(id))
}

/// The agent that started a council has the answers of its last round.
pub fn delivered(tx: &mut Tx, mut council: Council) -> Result<()> {
    council.delivered = true;
    perform(tx, &mut council, vec![], None).map(drop)
}

/// What a page shows in place of the letter of a round.
pub fn mark(council: &Council) -> Value {
    json!({ "councilId": council.id, "topic": start::topic(&council.request, 120), "round": council.rounds_done })
}

/// Whether a turn is all that a member has to say in the round, whatever it left running.
pub fn has_answered(db: &Db, turn: &Turn) -> Result<bool> {
    Ok(turn.status == TurnStatus::Done && messages::answer(db, turn.id)?.is_some_and(|said| words::is_closed(&said)))
}

/// A turn of a member is over. What it does outside of a round is for nobody.
pub fn ended(tx: &mut Tx, id: CouncilId, turn: &Turn, member: &Thread) -> Result<()> {
    if team::awaits_its_work(member) {
        return Ok(());
    }
    let why = match turn.status {
        TurnStatus::Stopped => Some("its turn was stopped".into()),
        TurnStatus::Error => {
            let error = turn.error.as_deref().unwrap_or("no reason given");
            Some(format!("its turn failed ({})", start::topic(error, 200)))
        }
        TurnStatus::Done | TurnStatus::Queued | TurnStatus::Running => None,
    };
    let is_late = tx.find::<Council>(id)?.and_then(|council| advance::since(&council)) > Some(turn.queued_at);
    if is_late { Ok(()) } else { through(tx, id, member.id, why) }
}

/// A member will say no more in the round under way, because of `why` if it was to.
pub fn through(tx: &mut Tx, id: CouncilId, member: ThreadId, why: Option<String>) -> Result<()> {
    let Some(mut council) = tx.find::<Council>(id)? else { return Ok(()) };
    let is_it = |one: &Member| one.pending && one.thread_id == Some(member);
    let Some(at) = council.members.iter().position(is_it) else { return Ok(()) };
    settle(tx, &mut council, at, why)?;
    advance(tx, council).map(drop)
}

/// The time of a round is up.
pub fn due(tx: &mut Tx, id: CouncilId) -> Result<()> {
    let is_due = |council: &Council| council.round_deadline.is_some_and(|at| at <= tx.now);
    let Some(council) = tx.find::<Council>(id)?.filter(is_due) else { return Ok(()) };
    let (minutes, s) = (council.timeout_minutes, if council.timeout_minutes == 1 { "" } else { "s" });
    close(tx, council, &format!("no answer within {minutes} minute{s}")).map(drop)
}

/// Ends the round under way without those that are not through with it.
fn close(tx: &mut Tx, mut council: Council, why: &str) -> Result<Council> {
    let mut late = vec![];
    for at in 0..council.members.len() {
        if council.members[at].pending {
            settle(tx, &mut council, at, Some(why.into()))?;
            late.extend(council.members[at].thread_id);
        }
    }
    let council = advance(tx, council)?;
    late.into_iter().try_for_each(|member| turns::stop_all(tx, member))?;
    Ok(council)
}

/// The answer of a member is all that it wrote in the round. The salon says why if that is not what was asked.
fn settle(tx: &mut Tx, council: &mut Council, at: usize, why: Option<String>) -> Result<()> {
    let (Member { id, name, thread_id, .. }, round) = (&council.members[at], council.round);
    let said = thread_id.map(|thread| answers(tx, thread, advance::since(council))).transpose()?.unwrap_or_default();
    let said = said.into_iter().map(|(_, said)| said).collect::<Vec<_>>().join("\n\n");
    let said = Some(said).filter(|said| !said.trim().is_empty());
    let why = why.or_else(|| said.is_none().then(|| "its answer was empty".into()));
    if let Some(said) = &said {
        let to_it = |post: &Post| post.author == OWNER && post.round == round && post.to.as_ref() == Some(id);
        let in_reply_to = posts(tx, council.id)?.into_iter().rfind(to_it).map(|post| post.id);
        post(tx, Post { in_reply_to, ..blank(tx, council, id, words::kept(said)) })?;
    }
    if let Some(why) = why {
        let text = match said {
            Some(_) => format!("{name} did not finish round {round}: {why}. Its answer is what it wrote before."),
            None => format!("{name} did not answer round {round}: {why}."),
        };
        post(tx, blank(tx, council, SYSTEM, text))?;
    }
    advance::heard(council, at, said.is_some(), said.as_deref().and_then(words::score));
    Ok(())
}

/// What a member wrote in the round that began `since`, turn by turn.
fn answers(db: &Db, member: ThreadId, since: Option<Time>) -> Result<Vec<(Turn, String)>> {
    let turns = "WHERE thread = ?1 AND queued >= ?2 AND status = 'done'
                   AND coalesce(data -> 'execution' ->> 'operation', '') != 'compact' ORDER BY queued, rowid";
    let said = |turn: Turn| Ok(messages::answer(db, turn.id)?.map(|said| (turn, said)));
    db.rows::<Turn>(turns, (member, since))?.into_iter().filter_map(|turn| said(turn).transpose()).collect()
}

/// Ends the round that a conversation has under way, and its council. Says whether there was one.
pub fn stop_round(tx: &mut Tx, thread: ThreadId, why: &str) -> Result<bool> {
    let open = tx.rows::<Council>("WHERE thread = ?1 AND state = 'running'", [thread])?;
    let any = !open.is_empty();
    open.into_iter().try_for_each(|council| stop(tx, council, why).map(drop))?;
    Ok(any)
}

pub fn has_round(db: &Db, thread: ThreadId) -> Result<bool> {
    let open = "SELECT 1 FROM councils WHERE thread = ?1 AND state = 'running' LIMIT 1";
    Ok(db.one::<i64>(open, [thread])?.is_some())
}

fn stop(tx: &mut Tx, mut council: Council, why: &str) -> Result<Council> {
    let acts = advance::stop(&mut council, why, tx.now);
    if council.finished_at != Some(tx.now) {
        return Ok(council);
    }
    if council.status == Status::Stopped {
        post(tx, blank(tx, &council, SYSTEM, why.into()))?;
    }
    if !council.delivered {
        letters::reword(tx, &letter(&council), &words::again(council.id), words::CLOSED)?;
    }
    perform(tx, &mut council, acts, None)
}

/// Takes over a council of the core before this one, with its own among `said`. If there is a reason `why`, no round of it
/// goes on here. Whoever has not heard of one that ended before `old` never will.
pub fn take_over(tx: &mut Tx, mut council: Council, said: &[Post], why: Option<&str>, old: Time) -> Result<()> {
    tx.execute("DELETE FROM posts WHERE council = ?1", [council.id])?;
    for one in said.iter().filter(|one| one.council_id == council.id) {
        post(tx, one.clone())?;
    }
    let is_open = council.status == Status::Running;
    let why = why.or(council.legacy.then_some(REPLACED));
    match (why, council.round_deadline) {
        _ if !is_open => {}
        (Some(why), _) => {
            advance::stop(&mut council, why, tx.now);
            post(tx, blank(tx, &council, SYSTEM, why.into()))?;
        }
        (None, Some(at)) => timers::set(tx, &Timer::Round(council.id), at)?,
        (None, None) => {}
    }
    council.delivered |= why.is_some() || !is_open && council.updated_at < old;
    tx.put(&council)
}

fn find(db: &Db, id: &str) -> Result<Council> {
    let found = id.parse::<CouncilId>().ok().map(|id| db.find::<Council>(id)).transpose()?.flatten();
    found.ok_or_else(|| {
        let why = format!("council {id} not found; boite delegate list shows those of a thread");
        Error::Gone(why, json!({ "councilId": id }))
    })
}

/// A council that the caller may use.
fn own(db: &Db, caller: Caller, id: &str) -> Result<Council> {
    let council = find(db, id)?;
    if matches!(caller, Caller::Agent(thread) if thread != council.parent_thread_id) {
        refuse!({ "councilId": council.id }, "a council answers only the thread that started it");
    }
    Ok(council)
}

fn list(view: &View, AboutParams { thread_id }: AboutParams) -> Result<Councils> {
    let thread = if let Caller::Agent(own) = view.caller { Some(own) } else { thread_id };
    // Those of a deleted conversation come back with it.
    let latest = "WHERE (?1 IS NULL OR thread = ?1) AND thread IN (SELECT id FROM threads)
                  ORDER BY data ->> 'createdAt' DESC, rowid DESC LIMIT ?2";
    Ok(Councils { councils: view.rows(latest, (thread, SHOWN))? })
}

fn again(tx: &mut Tx, asked: AgainParams) -> Result<Council> {
    let mut council = own(tx, tx.caller, &asked.council_id)?;
    let (id, round) = (council.id, council.round);
    let text = |field: &str, text: &Option<String>| -> Result<Option<String>> {
        let given = text.as_deref().filter(|text| !text.is_empty());
        given.map(|text| start::text(field, text, api::council::REQUEST)).transpose()
    };
    let (changes, wanted) = (text("changes", &asked.changes)?, text("request", &asked.request)?);
    if asked.send_changes && changes.is_none() {
        let why = "sendChanges: nothing to send; say what changed".into();
        return Err(Error::Wrong(why, json!({ "field": "changes" })));
    }
    let said = json!([changes, wanted, asked.send_changes]);
    let request = asked.request_id.as_deref().map(|name| Request::new(id, name, &said)).transpose()?;
    if let Some(request) = &request
        && request.before(tx)?.is_some()
    {
        return Ok(council);
    }
    match council.status {
        Status::Running => {
            refuse!(
                { "councilId": id, "status": council.status },
                "round {round} of council {id} is still running; its answers come back as a message"
            )
        }
        Status::Waiting if !council.delivered => refuse!(
            { "councilId": id, "status": council.status },
            "the answers of round {round} have not reached the thread yet: end your turn to receive them, then ask \
             again"
        ),
        Status::Waiting => {}
        over => refuse!(
            { "councilId": id, "status": over },
            "council {id} is over ({}); start a new one with boite delegate council",
            over.word()
        ),
    }
    start::may_ask(tx, &tx.get(council.parent_thread_id)?, "a new round")?;
    if let Some(request) = request {
        request.remember(tx, id)?;
    }
    if let Some(wanted) = wanted {
        council.request = wanted;
    }
    if let Some(changes) = &changes {
        post(tx, Post { round: round + 1, ..blank(tx, &council, AUTHOR, changes.clone()) })?;
    }
    begin(tx, council, changes.as_deref().filter(|_| asked.send_changes))
}

/// Has every member review, with what changed since the last round.
fn begin(tx: &mut Tx, mut council: Council, changes: Option<&str>) -> Result<Council> {
    AtRest(turns::is_free(tx, council.parent_thread_id)?).put(tx, council.salon_thread_id)?;
    let acts = advance::begin(&mut council, tx.now);
    perform(tx, &mut council, acts, changes)
}

/// Whether a letter is the report of a round that was asked for while its conversation had nothing to do.
pub fn answers_anew(db: &Db, letter: &Letter) -> Result<bool> {
    match letter.from.thread_id.thread() {
        Some(salon) if letter.id.starts_with(LETTER) => Ok(AtRest::of(db, salon)?.0),
        _ => Ok(false),
    }
}
