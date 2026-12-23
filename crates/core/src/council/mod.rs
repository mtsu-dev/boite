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
mod seats;
mod start;
mod words;

pub use words::{GUIDE, MEMBER};

use crate::{
    Caller,
    error::{Error, Result, refuse},
    letters, messages,
    requests::Request,
    router::Routes,
    store::{Db, Row, Tx, View},
    team,
    timers::{self, Timer},
    token, turns,
};
use advance::Act;
use api::{
    CouncilId, ThreadId, Time,
    council::{
        AUTHOR, Again, AgainParams, Changed, CloseRound, Council, CouncilParams, Councils, Get, List, Member, OWNER,
        OwnParams, Post, SYSTEM, Scores, Start, Status, Stop, Table, Whole, Write, WriteParams,
    },
    letters::{Letter, Origin},
    threads::{AboutParams, Thread},
    turns::{Operation, Turn, TurnStatus},
};
use serde_json::{Value, json};

/// What the name of a letter that ends a round starts with.
pub const LETTER: &str = "council:";
/// How many a client sees.
const SHOWN: u32 = 30;
/// The longest post of the owner, in characters.
const POST: usize = 4000;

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
        Ok(Scores { table: council.table(), council })
    });
    routes.write::<Write>(write);
    routes.write::<CloseRound>(|tx, CouncilParams { council_id }| {
        let council = find(tx, &council_id)?;
        if council.status != Status::Running {
            refuse!("no round is under way");
        }
        close(tx, council, "closed early")
    });
    routes.write::<Stop>(|tx, OwnParams { council_id, .. }| {
        let council = own(tx, tx.caller, &council_id)?;
        let by = if tx.caller.is_agent() { "the agent that started it" } else { "the user" };
        stop(tx, council, &format!("Stopped by {by}."))
    });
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
    }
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
            Act::Tell => tell(tx, council)?,
        }
    }
    tx.get(council.id)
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

/// Sends the answers of a round to the conversation that started the council.
fn tell(tx: &mut Tx, council: &Council) -> Result<()> {
    let (salon, parent) = (tx.get::<Thread>(council.salon_thread_id)?, tx.get::<Thread>(council.parent_thread_id)?);
    let rest = |member: &Member| {
        let last = member.thread_id.map(|thread| turns::last(tx, thread)).transpose()?.flatten();
        let last = last.map(|turn| format!("Whole answer: boite delegate result {} {}", turn.thread_id, turn.id));
        Ok(last.unwrap_or_default())
    };
    let rest = council.members.iter().map(rest).collect::<Result<Vec<_>>>()?;
    let text = words::letter(council, &posts(tx, council.id)?, &rest);
    let id = format!("{LETTER}{}:{}", council.id, council.rounds_done);
    letters::write(tx, &letters::new(tx, id, Origin::Result, &salon, &parent, text))?;
    turns::read_letters(tx, parent.id)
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
    for at in 0..council.members.len() {
        if council.members[at].pending {
            settle(tx, &mut council, at, Some(why.into()))?;
        }
    }
    advance(tx, council)
}

/// The answer of a member is all that it wrote in the round. The salon says why if that is not what was asked.
fn settle(tx: &mut Tx, council: &mut Council, at: usize, why: Option<String>) -> Result<()> {
    let (Member { id, name, thread_id, .. }, round) = (&council.members[at], council.round);
    let said = thread_id.map(|thread| written(tx, council, thread)).transpose()?.flatten();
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

/// What a member wrote since the round began.
fn written(db: &Db, council: &Council, member: ThreadId) -> Result<Option<String>> {
    let turns = "WHERE thread = ?1 AND queued >= ?2 AND status = 'done'
                   AND coalesce(data -> 'execution' ->> 'operation', '') != 'compact' ORDER BY queued, rowid";
    let turns = db.rows::<Turn>(turns, (member, advance::since(council)))?;
    let said = turns.iter().filter_map(|turn| messages::answer(db, turn.id).transpose()).collect::<Result<Vec<_>>>()?;
    Ok(Some(said.join("\n\n")).filter(|said| !said.trim().is_empty()))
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
    found.ok_or_else(|| Error::NotFound(format!("council {id} not found; boite delegate list shows those of a thread")))
}

/// A council that the caller may use.
fn own(db: &Db, caller: Caller, id: &str) -> Result<Council> {
    let council = find(db, id)?;
    if matches!(caller, Caller::Agent(thread) if thread != council.parent_thread_id) {
        refuse!("a council answers only the thread that started it");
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
        return Err(Error::Invalid("sendChanges: nothing to send; say what changed".into()));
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
            refuse!("round {round} of council {id} is still running; its answers come back as a message")
        }
        Status::Waiting if !council.delivered => refuse!(
            "the answers of round {round} have not reached the thread yet: end your turn to receive them, then ask \
             again"
        ),
        Status::Waiting => {}
        over => refuse!("council {id} is over ({}); start a new one with boite delegate council", over.word()),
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
    let acts = advance::begin(&mut council, tx.now);
    perform(tx, &mut council, acts, changes.as_deref().filter(|_| asked.send_changes))
}

/// The owner writes for the next round, to the member they name or to all of them.
fn write(tx: &mut Tx, asked: WriteParams) -> Result<Post> {
    let mut council = find(tx, &asked.council_id)?;
    let text = start::text("text", &asked.text, POST)?;
    if let Some(id) = &asked.id {
        match read(tx, "WHERE id = ?1", [id])?.pop() {
            Some(made) if made.council_id == council.id => return Ok(made),
            Some(_) => return Err(Error::Invalid("id: already used in another council".into())),
            None => {}
        }
    }
    if !matches!(council.status, Status::Running | Status::Waiting) {
        refuse!("the council is over");
    }
    let to = words::mentioned(&text, &council.members).map(|member| member.id.clone());
    let blank = blank(tx, &council, OWNER, text);
    let id = asked.id.unwrap_or_else(|| blank.id.clone());
    let written = post(tx, Post { id, to, round: council.round + 1, ..blank })?;
    perform(tx, &mut council, vec![], None)?;
    Ok(written)
}

fn blank(tx: &Tx, council: &Council, author: &str, text: String) -> Post {
    Post {
        id: token::id::<24>("cpo_"),
        council_id: council.id,
        seq: 0,
        round: council.round,
        author: author.into(),
        text,
        to: None,
        in_reply_to: None,
        created_at: tx.now,
    }
}

/// Says something in a salon. The council is still to be written, or nobody would see it.
fn post(tx: &mut Tx, post: Post) -> Result<Post> {
    let last = tx.one::<u32>("SELECT count(*) FROM posts WHERE council = ?1", [post.council_id])?;
    let post = Post { seq: last.unwrap_or_default() + 1, ..post };
    tx.execute("INSERT INTO posts (data) VALUES (?1)", [serde_json::to_string(&post)?])?;
    Ok(post)
}

fn posts(db: &Db, council: CouncilId) -> Result<Vec<Post>> {
    read(db, "WHERE council = ?1 ORDER BY seq", [council])
}

fn read(db: &Db, filter: &str, params: impl rusqlite::Params) -> Result<Vec<Post>> {
    let found = db.all(&format!("SELECT data FROM posts {filter}"), params, |row| row.get::<_, String>(0))?;
    Ok(found.iter().map(|post| serde_json::from_str(post)).collect::<serde_json::Result<_>>()?)
}
