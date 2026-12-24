//! What happens here in the conversations that the mochis of other machines follow, for their machines.
//!
//! How such a conversation stands is said again when it changes, as often as the visits of its machine allow. A turn that
//! ends, a question and a request of permission are news: each is kept until that machine heard it.

use super::{here, version, wire};
use crate::{
    App,
    error::{Error, Result, log},
    group::{
        self, Member,
        ask::{self, BotEvent},
    },
    settings::settings,
    store::{Db, Tx},
    words::{cut, short},
};
use api::{
    MochiId, ProjectId, ThreadId,
    letters::{Letter, Origin},
    permissions::Permission,
    questions::Question,
    threads::Thread,
    turns::Turn,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

const SOON: Duration = Duration::from_millis(300);
/// The news that wait for one machine. Turns that ended go first when there are more.
const MOST: usize = 100;
/// How much of a text is told, and how much all that is told at once may weigh.
const TOLD: usize = 1_500;
const ROOM: usize = 90 << 10;

#[derive(Serialize, Deserialize)]
pub struct News {
    kind: wire::Kind,
    #[serde(flatten)]
    what: wire::What,
}

struct Follower {
    machine: String,
    mochi: MochiId,
}

fn followers(db: &Db, thread: ThreadId) -> Result<Vec<Follower>> {
    if !settings(db)?.group_bots {
        return Ok(vec![]);
    }
    let sql = "SELECT machine, mochi FROM stewards_desk WHERE thread = ?1";
    db.all(sql, [thread], |row| Ok(Follower { machine: row.get(0)?, mochi: row.get(1)? }))
}

pub fn is_followed(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(!followers(db, thread)?.is_empty())
}

/// A conversation is not as it was: whoever follows it elsewhere is told how it stands.
pub fn stir(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    stale(tx, "thread = ?1", &thread.to_string())
}

/// The same of all those of a project.
pub fn stir_project(tx: &mut Tx, project: ProjectId) -> Result<()> {
    stale(tx, "thread IN (SELECT id FROM threads WHERE project = ?1)", &project.to_string())
}

fn stale(tx: &mut Tx, which: &str, id: &str) -> Result<()> {
    let known = format!("SELECT DISTINCT machine FROM stewards_desk WHERE NOT stale AND {which}");
    let machines: Vec<String> = tx.all(&known, [id], |row| row.get(0))?;
    if machines.is_empty() {
        return Ok(());
    }
    tx.execute(&format!("UPDATE stewards_desk SET stale = 1 WHERE {which}"), [id])?;
    if !settings(tx)?.group_bots {
        return Ok(());
    }
    machines.iter().try_for_each(|machine| group::soon(tx, machine, SOON))
}

/// Until that machine heard it.
pub fn keep(tx: &mut Tx, machine: &str, mochi: MochiId, key: &str, thread: ThreadId, news: &News) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO stewards_news (machine, mochi, key, thread, data) VALUES (?1, ?2, ?3, ?4, ?5)";
    tx.execute(sql, (machine, mochi, key, thread, serde_json::to_string(news)?)).map(drop)
}

fn tell(tx: &mut Tx, thread: &Thread, key: &str, news: impl Fn(&Follower) -> News) -> Result<()> {
    if thread.archived {
        return Ok(());
    }
    for follower in followers(tx, thread.id)? {
        let Follower { machine, mochi } = &follower;
        keep(tx, machine, *mochi, key, thread.id, &news(&follower))?;
        let oldest = "DELETE FROM stewards_news WHERE seq IN (SELECT seq FROM stewards_news WHERE machine = ?1
            ORDER BY data ->> 'kind' = 'turn', seq DESC LIMIT -1 OFFSET ?2)";
        tx.execute(oldest, (machine, MOST as i64))?;
        group::soon(tx, machine, SOON)?;
    }
    Ok(())
}

/// A turn is over, with this answer. The letters it read say which mochi it answered.
pub fn ended(tx: &mut Tx, thread: &Thread, turn: &Turn, read: &[Letter], answer: Option<&str>) -> Result<()> {
    let is_of = |follower: &Follower| {
        let lease = |letter: &&Letter| letter.origin == Origin::Resident && letter.from.core_id == follower.machine;
        read.iter().filter(lease).any(|letter| here::writes_as(tx, follower.mochi, letter).unwrap_or_default())
    };
    let answered: Vec<_> = followers(tx, thread.id)?.into_iter().filter(is_of).map(|follower| follower.mochi).collect();
    tell(tx, thread, &format!("turn:{}", turn.id), |follower| News {
        kind: wire::Kind::Turn,
        what: wire::What {
            status: Some(turn.status),
            answer: answer.map(|answer| cut(answer, TOLD)),
            mochi: answered.contains(&follower.mochi),
            ..wire::What::default()
        },
    })
}

pub fn asked(tx: &mut Tx, thread: &Thread, asked: &Question) -> Result<()> {
    const OPTIONS: usize = 20;
    let options = asked.options.iter().take(OPTIONS);
    let options = options.map(|option| wire::Choice { id: option.id.clone(), label: short(&option.label, 200) });
    let question =
        wire::Question { id: asked.id.to_string(), text: cut(&asked.text, TOLD), options: options.collect() };
    tell(tx, thread, &format!("ask:{}", asked.id), |_| News {
        kind: wire::Kind::Ask,
        what: wire::What { question: Some(question.clone()), ..wire::What::default() },
    })
}

pub fn wants_permission(tx: &mut Tx, thread: &Thread, asked: &Permission) -> Result<()> {
    let description = asked.description.as_deref().map(|why| short(why, 600));
    let permission = wire::Permission { tool: short(&asked.tool_name, 200), description };
    tell(tx, thread, &format!("permission:{}", asked.id), |_| News {
        kind: wire::Kind::Permission,
        what: wire::What { permission: Some(permission.clone()), ..wire::What::default() },
    })
}

/// Somebody answered before a machine heard that this waits.
pub fn answered(tx: &mut Tx, id: &str) -> Result<()> {
    let sql = "DELETE FROM stewards_news WHERE key IN ('ask:' || ?1, 'permission:' || ?1)";
    tx.execute(sql, [id]).map(drop)
}

pub fn waits(db: &Db, machine: &str) -> Result<bool> {
    let sql = "SELECT 1 FROM stewards_desk WHERE machine = ?1 AND stale
        UNION ALL SELECT 1 FROM stewards_news WHERE machine = ?1 LIMIT 1";
    Ok(settings(db)?.group_bots && db.one::<i64>(sql, [machine])?.is_some())
}

/// What goes to a machine at once, and which news that is.
#[derive(Default)]
struct Batch {
    events: Vec<serde_json::Value>,
    news: Vec<i64>,
    size: usize,
}

pub async fn hand_over(app: &'static App, to: &Member) -> Result<()> {
    let id = &to.card.core_id;
    while app.read(|view| waits(view, id))? {
        let (Batch { events, news, .. }, revision) = app.write(|tx| Ok((take(tx, id)?, version(tx)?)))?;
        match ask::ask::<BotEvent>(app, to, &wire::Events { events, revision }).await {
            Err(Error::Unavailable(why)) => {
                // The next visit says how all of them stand then.
                app.write(|tx| tx.execute("UPDATE stewards_desk SET stale = 1 WHERE machine = ?1", [id]))?;
                return Err(Error::Unavailable(why));
            }
            Ok(_) => app.write(|tx| {
                let sql = "DELETE FROM stewards_news WHERE seq IN (SELECT value FROM json_each(?1))";
                tx.execute(sql, [json!(news).to_string()])
            })?,
            Err(error) => {
                log!("group: {} hears no news of its mochis: {error:?}", to.card.name);
                app.write(|tx| tx.execute("DELETE FROM stewards_news WHERE machine = ?1", [id]))?
            }
        };
    }
    Ok(())
}

/// The next of what waits: the news first, then how the others stand.
fn take(tx: &mut Tx, machine: &str) -> Result<Batch> {
    let news = "SELECT mochi, thread, seq, key, data FROM stewards_news WHERE machine = ?1 ORDER BY seq LIMIT ?2";
    let mut waiting = tx.all(news, (machine, MOST as i64), |row| {
        let news = (row.get::<_, i64>(2)?, row.get::<_, String>(3)?, row.get::<_, String>(4)?);
        Ok((row.get::<_, MochiId>(0)?, row.get::<_, ThreadId>(1)?, Some(news)))
    })?;
    let rows = "SELECT mochi, thread FROM stewards_desk WHERE machine = ?1 AND stale LIMIT ?2";
    waiting.extend(tx.all(rows, (machine, MOST as i64), |row| Ok((row.get(0)?, row.get(1)?, None)))?);
    let (leases, mut batch) = (here::leases(tx, machine)?, Batch::default());
    for (mochi, thread, news) in waiting {
        let lease = leases.iter().find(|lease| lease.agent_id == mochi);
        let event = lease.map(|lease| event(tx, machine, lease, thread, news.as_ref())).transpose()?;
        if let Some(event) = event {
            let size = event.to_string().len();
            if batch.events.len() == MOST || !batch.events.is_empty() && batch.size + size > ROOM {
                break;
            }
            batch.size += size;
            batch.events.push(event);
        }
        batch.news.extend(news.map(|(seq, ..)| seq));
        let said = "UPDATE stewards_desk SET stale = 0 WHERE machine = ?1 AND mochi = ?2 AND thread = ?3";
        tx.execute(said, (machine, mochi, thread))?;
    }
    Ok(batch)
}

/// Something as it is told: with how its conversation stands now, and that alone when the mochi may no longer see it.
fn event(
    tx: &Tx,
    machine: &str,
    lease: &wire::Lease,
    thread: ThreadId,
    news: Option<&(i64, String, String)>,
) -> Result<serde_json::Value> {
    let (row, purged) = here::shown(tx, lease, thread)?;
    let is_shown = row.project_id.is_some();
    let started = is_shown && here::started(tx, machine, lease.agent_id, thread)?;
    let news = news.filter(|_| is_shown && !row.archived);
    let (key, News { kind, what }) = match news {
        Some((_, key, data)) => (key.clone(), serde_json::from_str(data)?),
        None => (format!("row:{thread}"), News { kind: wire::Kind::Row, what: wire::What::default() }),
    };
    Ok(json!(wire::Event { agent_id: lease.agent_id, kind, key, row, started, purged, what }))
}
