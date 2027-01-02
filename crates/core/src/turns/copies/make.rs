//! How a copy is made: its agent compacts it, and its conversation is looked at again.

use super::{
    Known, Made, Point, Source,
    file::{self, remove},
};
use crate::{
    App,
    ask::Apart,
    error::{Result, log, refuse},
    logs::story,
    turns::{compact, session},
};
use agents::{Command, Event, Outcome};
use api::{ThreadId, accounts::Account, logs::Level, messages::Part, threads::Thread, turns::Usage};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::{
    select,
    sync::oneshot,
    time::{sleep, timeout},
};

/// How long a summary may take.
const PATIENCE: Duration = Duration::from_secs(300);
/// What Claude Code says of an entry that the file of its session does not have, and of a session that has no file.
const UNWRITTEN: [&str; 2] = ["No message found with message.uuid", "No conversation found with session ID"];
/// How long a busy machine may take to write one there, once it was said.
const WRITES: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)];

/// Makes a copy, and has its conversation looked at again.
pub async fn make(app: &'static App, id: ThreadId, of: Source, from: Point, unwanted: oneshot::Receiver<()>) {
    // A core that ends waits for whoever holds this.
    let _ending = app.ending.subscribe();
    let (mut agent, mut name, mut spent) = (None, None, None);
    let began = Instant::now();
    let made = select! {
        made = timeout(PATIENCE, compacted(app, id, &of, &from, (&mut agent, &mut name, &mut spent))) => Some(made),
        _ = unwanted => None,
    };
    // It writes in its file until it is gone, and makes it again if it has to.
    if let Some(agent) = agent {
        for event in agent.over().await {
            match event {
                Event::Session { id, .. } if id != of.session => name = Some(id),
                Event::Usage(so_far) => spent = Some(so_far),
                Event::Late(more) => add(&mut spent, more),
                _ => {}
            }
        }
    }
    let file = name.and_then(|name| file::of(app, &of, &name));
    let made = match made {
        None => {
            // Why is said where it was let go.
            if let Some(usage) = spent {
                let data = json!({ "from": from.full, "seconds": began.elapsed().as_secs() });
                let message = "A copy was cut short after it used some".into();
                story::about(
                    id,
                    Level::Info,
                    ("turns", "background-compaction.cut"),
                    message,
                    costing(data, Some(usage)),
                );
            }
            return file.map_or((), remove);
        }
        Some(Ok(Ok(made))) => Ok(Made { file: file.clone(), ..made }),
        Some(Ok(Err(error))) => Err(error.problem().message),
        Some(Err(_)) => Err(format!("it was still running after {} s", PATIENCE.as_secs())),
    };
    // No turn has what it used.
    let seconds = began.elapsed().as_secs();
    let (event, message, data) = match &made {
        Ok(made) => (
            "background-compaction.made",
            "A copy was compacted in the background".into(),
            json!({ "from": from.full, "after": made.tokens, "seconds": seconds }),
        ),
        Err(why) => (
            "background-compaction.dropped",
            format!("Background compaction dropped: {why}"),
            json!({ "reason": why, "from": from.full, "seconds": seconds }),
        ),
    };
    story::about(id, Level::Info, ("turns", event), message, costing(data, spent));
    if made.is_err() {
        file.into_iter().for_each(remove);
    }
    {
        let mut all = app.copies.known.lock();
        let is_this = |known: &&mut Known| known.copy.as_ref().is_some_and(|copy| copy.from.entry == from.entry);
        let Some(known) = all.get_mut(&id).filter(is_this) else {
            return made.ok().and_then(|made| made.file).map_or((), remove);
        };
        match (made, &mut known.copy) {
            (Ok(made), Some(copy)) => copy.made = Some(made),
            (_, copy) => (*copy, known.failures) = (None, known.failures + 1),
        }
    }
    let looked = app.write(|tx| tx.find::<Thread>(id)?.map_or(Ok(()), |thread| compact::consider(tx, thread.id)));
    if let Err(error) = looked {
        log!("{id}: could not be compacted once its copy was: {error:?}");
    }
    // The agent of a turn may wait for it.
    session::ring(app, id);
}

/// The agent of a copy, the name of its session and what it used, as far as they are known.
type Seen<'a> = (&'a mut Option<Apart>, &'a mut Option<String>, &'a mut Option<Usage>);

/// What a copy used, among the facts of a line: the log takes none with something inside.
fn costing(mut facts: Value, spent: Option<Usage>) -> Value {
    if let Some(Usage { input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, .. }) = spent {
        facts["inputTokens"] = input_tokens.into();
        facts["outputTokens"] = output_tokens.into();
        facts["cacheReadTokens"] = cache_read_tokens.into();
        facts["cacheWriteTokens"] = cache_write_tokens.into();
    }
    facts
}

fn add(spent: &mut Option<Usage>, more: Usage) {
    *spent = Some(match spent.take() {
        Some(before) => before + more,
        None => more,
    });
}

/// Has the agent compact a copy of a session, once its file has all of it.
async fn compacted(
    app: &'static App,
    id: ThreadId,
    of: &Source,
    from: &Point,
    (agent, name, spent): Seen<'_>,
) -> Result<Made> {
    let unwritten = |said: &str| UNWRITTEN.iter().any(|words| said.contains(words));
    for wait in WRITES {
        match attempted(app, id, of, from, (&mut *agent, &mut *name, &mut *spent)).await {
            Err(error) if unwritten(&error.problem().message) => sleep(wait).await,
            made => return made,
        }
    }
    attempted(app, id, of, from, (agent, name, spent)).await
}

/// Its name is there as soon as it has one.
async fn attempted(
    app: &'static App,
    id: ThreadId,
    of: &Source,
    from: &Point,
    (agent, name, spent): Seen<'_>,
) -> Result<Made> {
    let account = app.read(|view| view.get::<Account>(of.account))?;
    let (protocol, mut session, env) = app.write(|tx| session::wanted(app, tx, id))?;
    session.model.clone_from(&of.model);
    (session.resume, session.resume_at) = (Some(of.session.clone()), Some(from.entry.clone()));
    session.servers.clear();
    (session.suggests, session.sums_up) = (false, false);
    if let Some(rules) = &mut session.compaction {
        rules.tokens = None;
    }
    let words = session.instructions.clone();
    let agent = agent.insert(Apart::ready(app, &account, (protocol, session, env))?);
    agent.tell(Command::Compact);
    let (mut compacted, mut read, mut window) = (None, None, None);
    loop {
        match agent.next().await? {
            Event::Session { id, .. } if id != of.session => *name = Some(id),
            Event::Usage(so_far) => *spent = Some(so_far),
            Event::Late(more) => add(spent, more),
            Event::Part(part) => {
                if let Part::Compaction { post_tokens, .. } = part.0 {
                    compacted = Some(post_tokens);
                }
            }
            Event::Context { tokens, window: size, .. } => {
                window = size.or(window);
                read = compacted.is_some().then_some(tokens);
            }
            Event::Ask(_) => refuse!("its agent wanted to act"),
            Event::Done(Outcome::Done) => break,
            Event::Done(Outcome::Stopped) => refuse!("its agent stopped"),
            Event::Done(Outcome::Failed { message, .. }) => refuse!("{message}"),
            _ => {}
        }
    }
    let (Some(session), Some(tokens)) = (name.clone(), compacted) else { refuse!("its agent did not compact it") };
    // The request for the summary itself read all there was before.
    let tokens = tokens.or(read.filter(|read| *read < from.full));
    Ok(Made { session, file: None, tokens, window, words })
}
