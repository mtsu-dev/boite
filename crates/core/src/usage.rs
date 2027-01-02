//! What the agents spent.
//!
//! Each turn says what it used once it is over, and that is all there is to know: every total here is made from the
//! turns when somebody asks. The index `turns_spent` holds all that these need, so that none of the turns is opened.

mod past;
mod sums;

use crate::{
    App, Caller,
    error::{Error, Result},
    order,
    prices::{self, Table},
    router::{Ctx, Routes},
    store::{Db, Tx, View},
};
use api::{
    ProjectId, ThreadId, Time, TurnId,
    devices::Role,
    threads::{AboutParams, Thread},
    turns::Usage,
    usage::{Detail, Get, History, MOST_EDGES, MOST_TURNS, OfThread, Spender, Spent, ThreadParams, Totals},
};
use host::task::spawn_blocking;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};
use sums::{Models, Sorted, Sums, Total, add, over, total, used};

pub fn routes(routes: &mut Routes) {
    routes.call::<Get, _>(|ctx, asked| read(ctx, move |spending| spending.totals(asked)));
    routes.call::<History, _>(|ctx, asked| {
        read(ctx, move |spending| {
            let past = spending.past(asked)?;
            for row in past.rows.iter().filter(|row| row.price.is_none() && row.reported > 0) {
                row.model.iter().for_each(|model| prices::missed(ctx.app, &spending.prices, model));
            }
            Ok(past)
        })
    });
    routes.call::<OfThread, _>(|ctx, asked| read(ctx, move |spending| spending.detail(&asked)));
}

/// Away from the requests of the client: a year takes longer than these may wait.
async fn read<T: Send + 'static>(ctx: Ctx, find: impl FnOnce(&Spending) -> Result<T> + Send + 'static) -> Result<T> {
    let read = move || {
        let prices = prices::now(ctx.app);
        ctx.app.read(|db| find(&Spending { db, prices, is_guest: ctx.caller.is_guest(), own: own(db, ctx.caller) }))
    };
    spawn_blocking(read).await?
}

/// The incognito conversations that count for a device: those it started itself. Everybody else has them all.
fn own(view: &View, caller: Caller) -> Option<HashSet<ThreadId>> {
    matches!(caller, Caller::Paired(_, Role::Device)).then(|| view.live.own(caller))
}

/// Stands for the conversation of a turn when the Boite before this one could not tell whether it was incognito. It counts
/// as if it was.
pub const UNSURE: &str = "unsure";

/// The turns that count in a conversation: its own, and behind `out:` those that a rewind took out of it for good, which
/// nothing but the sums here is to find.
const OF: &str = "thread IN (?1, 'out:' || ?1)";

/// Some turns of a conversation that goes for good lose all but what they used. That still counts: in the one that a
/// rewind took them `out_of`, or in none. Says how many did.
pub fn keep(tx: &mut Tx, thread: ThreadId, out_of: Option<ThreadId>, most: i64) -> Result<usize> {
    let bare = format!(
        "UPDATE turns SET data = json_object('threadId', 'out:' || ?2, 'finishedAt', finished,
                 'usage', data -> 'usage', 'execution', json_object('providerId', provider, 'model', model))
          WHERE rowid IN (SELECT rowid FROM turns WHERE {OF} AND finished IS NOT NULL LIMIT ?3)"
    );
    tx.execute(&bare, (thread, out_of, most))
}

/// Whether a row of the turns is one of those.
pub fn is_sum(data: &str) -> bool {
    serde_json::from_str::<Value>(data).is_ok_and(|turn| turn.get("id").is_none() && turn.get("usage").is_some())
}

/// Not even that is left of a private one.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.execute(&format!("DELETE FROM turns WHERE {OF}"), [thread]).map(drop)
}

/// What the conversations cost since a moment, each with all that work for it. Those that are not here did nothing.
///
/// It goes from the turns up to those they worked for: a mochi has thousands of conversations, and a few had a turn.
pub fn costs_since(app: &App, db: &Db, since: Time) -> Result<HashMap<ThreadId, f64>> {
    // Always added in one order: the last digit may say that a budget is spent.
    let (mut models, mut ran) = (Models::default(), BTreeMap::<String, Sorted>::new());
    over(db, "finished >= ?1", [since], |turn| {
        let number = models.number(turn);
        match ran.get_mut(turn.thread) {
            Some(sums) => add(sums, number, turn.used),
            None => add(ran.entry(turn.thread.into()).or_default(), number, turn.used),
        }
    })?;
    let above = "WITH RECURSIVE above (id) AS (
        SELECT ?1 UNION SELECT parent FROM threads JOIN above ON threads.id = above.id WHERE parent IS NOT NULL)
        SELECT id FROM above";
    let (prices, mut costs) = (prices::known(app), HashMap::new());
    let models = models.ran(&prices);
    for (thread, sums) in &ran {
        let cost = total(&models, sums, None).cost();
        for id in db.all(above, [thread], |row| row.get::<_, String>(0))? {
            // Those of a conversation that is gone count in none.
            if let Ok(id) = id.parse() {
                *costs.entry(id).or_default() += cost;
            }
        }
    }
    Ok(costs)
}

/// Which turn it was, when it was over, what ran it, and what it said it used.
type Ran = (TurnId, Time, String, Option<String>, Option<String>);

struct Spending<'a> {
    db: &'a Db,
    prices: Arc<Table>,
    /// A device sees no conversation and no project that was removed. The totals have them.
    is_guest: bool,
    /// The only incognito ones to count, if not all.
    own: Option<HashSet<ThreadId>>,
}

/// Every conversation there is, deleted ones and those of a removed project included: where it is, whether nobody else sees
/// it, and whether it is gone. The indexes know all of that.
const PLACES: &str = "WITH RECURSIVE hidden (id) AS (
      SELECT id FROM threads INDEXED BY threads_placed WHERE private
      UNION SELECT threads.id FROM threads JOIN hidden ON parent = hidden.id)
    SELECT id, project, id IN hidden, 0 FROM threads INDEXED BY threads_placed
    UNION ALL SELECT id, project, 0, 1 FROM shelved INDEXED BY shelved_project
    UNION ALL SELECT id, data ->> 'projectId', coalesce(data ->> 'incognitoParent', 0), 1 FROM trash";

/// The first and the last edge.
pub fn span(edges: &[Time]) -> Result<(Time, Time)> {
    match edges {
        [first, .., last] if edges.len() <= MOST_EDGES && edges.is_sorted_by(|one, next| one < next) => {
            Ok((*first, *last))
        }
        _ => Err(Error::Invalid(format!(
            "edges: expected 2 to {MOST_EDGES} strictly ascending timestamps in milliseconds"
        ))),
    }
}

/// Where a conversation is, and what the turns of a span used in it.
#[derive(Default)]
struct Place {
    id: Option<ThreadId>,
    project: Option<ProjectId>,
    /// It is not to be seen in what the person shows to others.
    is_incognito: bool,
    /// Deleted, or of a project that was removed: only the owner still sees it.
    is_gone: bool,
    sums: Sorted,
}

impl Spending<'_> {
    fn totals(&self, asked: AboutParams) -> Result<Totals> {
        let mut totals = Totals { by_thread: HashMap::new(), total: Usage::default() };
        if let Some(id) = asked.thread_id {
            self.thread(id)?;
            used(self.db, OF, [id], |_, used| totals.total = totals.total + used)?;
            totals.by_thread.insert(id, totals.total);
            return Ok(totals);
        }
        let mut places = self.places()?;
        used(self.db, "1", [], |thread, used| {
            let place = places.get_mut(thread);
            if place.as_ref().is_some_and(|place| self.hides(place)) {
                return;
            }
            totals.total = totals.total + used;
            if let Some(place) = place {
                add(&mut place.sums, 0, Some(used));
            }
        })?;
        totals.by_thread.reserve(places.len());
        let shown = places.into_values().filter(|place| !place.sums.is_empty() && !(self.is_guest && place.is_gone));
        totals.by_thread.extend(shown.filter_map(|place| Some((place.id?, place.sums[0].usage))));
        Ok(totals)
    }

    fn hides(&self, place: &Place) -> bool {
        let is_own = |own: &HashSet<ThreadId>| place.id.is_some_and(|id| own.contains(&id));
        place.is_incognito && !self.own.as_ref().is_none_or(is_own)
    }

    fn detail(&self, asked: &ThreadParams) -> Result<Detail> {
        let (from, until) = span(&asked.edges)?;
        let wanted = asked.provider_id.as_deref();
        if wanted.is_some_and(|id| id.trim().is_empty()) {
            return Err(Error::Invalid("providerId: expected the id of an agent".into()));
        }
        let total_of = |id: ThreadId| -> Result<_> {
            let (mut models, mut sums) = (Models::default(), Sorted::new());
            over(self.db, &format!("{OF} AND finished >= ?2 AND finished < ?3"), (id, from, until), |turn| {
                add(&mut sums, models.number(turn), turn.used);
            })?;
            Ok(total(&models.ran(&self.prices), &sums, wanted))
        };
        let id = asked.thread_id;
        let (thread, own) = (self.thread(id)?, total_of(id)?);

        let last = format!(
            "SELECT id, finished, provider, model, data ->> 'usage' FROM turns
              WHERE {OF} AND finished >= ?2 AND finished < ?3 AND (?4 IS NULL OR provider = ?4)
              ORDER BY finished DESC, rowid DESC LIMIT ?5"
        );
        let read = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?));
        let mut turns = self.db.all(&last, (id, from, until, wanted, MOST_TURNS as i64 + 1), read)?;
        let truncated = turns.len() > MOST_TURNS;
        turns.truncate(MOST_TURNS);

        let started = "SELECT id FROM threads WHERE parent = ?1
                       UNION ALL SELECT id FROM shelved WHERE root IS NULL AND data ->> 'parentThreadId' = ?1 AND NOT ?2
                       UNION ALL SELECT id FROM trash WHERE data ->> 'parentThreadId' = ?1 AND NOT ?2";
        let mut children = vec![];
        for child in self.db.all(started, (id, self.is_guest), |row| row.get(0))? {
            let total = total_of(child)?;
            if total.turns > 0 {
                children.push(spender(self.thread(child)?, total, wanted));
            }
        }
        order::by(&mut children, |one, other| {
            let cost = |spender: &Spender| spender.usage.cost_usd_equivalent.unwrap_or(0.0);
            cost(other).total_cmp(&cost(one)).then_with(|| other.usage.tokens().cmp(&one.usage.tokens()))
        });
        Ok(Detail {
            thread: spender(thread, own, wanted),
            reported: own.reported,
            priced: own.priced,
            turns: turns.into_iter().rev().map(|turn| self.spent(turn)).collect::<Result<_>>()?,
            truncated,
            children,
        })
    }

    fn spent(&self, (turn_id, finished_at, provider_id, model, usage): Ran) -> Result<Spent> {
        let usage = usage.map(|usage| serde_json::from_str(&usage)).transpose()?;
        let mut sums = Sums::default();
        sums.add(usage);
        let quote = model.as_deref().and_then(|model| self.prices.quote(model));
        let (total, price) = (sums.priced(quote), sums.price(quote));
        Ok(Spent { turn_id, finished_at, provider_id, model, usage: usage.map(|_| total.usage), price })
    }

    /// Every conversation there is, by its id.
    fn places(&self) -> Result<HashMap<String, Place>> {
        let read = |row: &rusqlite::Row| {
            let (id, project) = (Some(row.get(0)?), row.get(1)?);
            let (is_incognito, is_gone) = (row.get(2)?, row.get(3)?);
            Ok((row.get(0)?, Place { id, project, is_incognito, is_gone, sums: vec![] }))
        };
        let unsure = Place { is_incognito: true, is_gone: true, ..Place::default() };
        Ok(self.db.all(PLACES, [], read)?.into_iter().chain([(UNSURE.into(), unsure)]).collect())
    }

    fn thread(&self, id: ThreadId) -> Result<Thread> {
        let deleted = "SELECT data FROM trash WHERE id = ?1 AND NOT ?2
                       UNION ALL SELECT data FROM shelved WHERE id = ?1 AND NOT ?2";
        match (self.db.find::<Thread>(id)?, self.db.one::<String>(deleted, (id, self.is_guest))?) {
            (Some(thread), _) => Ok(thread),
            (None, Some(deleted)) => Ok(serde_json::from_str(&deleted)?),
            (None, None) => {
                Err(Error::Gone(format!("unknown thread {id}"), json!({ "field": "threadId", "threadId": id })))
            }
        }
    }
}

fn spender(thread: Thread, Total { turns, usage, .. }: Total, wanted: Option<&str>) -> Spender {
    Spender {
        thread_id: thread.id,
        title: thread.title,
        project_id: thread.project_id,
        provider_id: wanted.map_or(thread.provider_id, Into::into),
        archived: thread.archived,
        turns,
        usage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{AccountId, usage::Past};
    use serde_json::{Value, json};
    use std::time::Instant;

    const DAY: i64 = 24 * 60 * 60 * 1000;

    fn put(db: &Db, table: &str, id: &str, row: &Value) {
        db.all(&format!("INSERT INTO {table} (id, data) VALUES (?1, ?2)"), (id, row.to_string()), |_| Ok(())).unwrap();
    }

    fn thread(db: &Db, more: &Value) -> ThreadId {
        let id = ThreadId::new();
        let mut row = json!({ "id": id, "projectId": null, "title": "Words of a person", "titleSource": "prompt",
            "providerId": "claude", "accountId": AccountId::new(), "model": null, "effort": null, "sessionId": null,
            "permissionMode": "default", "cwd": "/home/somebody/projects/something", "branch": null, "status": "idle",
            "unread": false, "archived": false, "pinned": false, "createdAt": 1, "updatedAt": 1 });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        put(db, "threads", id.as_str(), &row);
        id
    }

    fn turn(db: &Db, thread: ThreadId, at: i64, model: &str, usage: &Value) {
        let id = TurnId::new();
        let provider = if model.starts_with("claude") { "claude" } else { "codex" };
        let row = json!({ "id": id, "threadId": thread, "status": "done", "queuedAt": at, "startedAt": at,
            "finishedAt": at, "usage": usage, "error": null, "execution": { "providerId": provider,
            "accountId": AccountId::new(), "model": "chosen", "effectiveModel": model, "effort": "high", "speed": null, "permissionMode": "default",
            "sessionId": "5b0c2f5e-3f8e-4f0e-9a8e-6f8d8c2b7a10", "sessionGeneration": 0, "selectionVersion": 1 } });
        put(db, "turns", id.as_str(), &row);
    }

    fn used(output: u64, cost: Option<f64>) -> Value {
        json!({ "inputTokens": 0, "outputTokens": output, "cacheReadTokens": 0, "cacheWriteTokens": 0,
            "costUsdEquivalent": cost })
    }

    #[test]
    fn where_a_conversation_is_opens_none() {
        let db = Db::empty();
        assert!(!db.opens(PLACES, "trash"));
        assert!(db.plan(PLACES).contains("SCAN threads USING INDEX threads_placed"));
    }

    fn past(db: &Db, is_guest: bool, days: i64, more: Value) -> Past {
        let edges: Vec<_> = (0..=days).map(|day| day * DAY).collect();
        let mut asked = json!({ "edges": edges });
        asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let spending = Spending { db, prices: Arc::new(Table::shipped()), is_guest, own: is_guest.then(HashSet::new) };
        spending.past(serde_json::from_value(asked).unwrap()).unwrap()
    }

    #[test]
    fn each_turn_counts_once_where_it_belongs() {
        let db = Db::empty();
        let project = ProjectId::new();
        put(&db, "projects", project.as_str(), &json!({ "id": project, "name": "Here" }));
        let (open, secret) =
            (thread(&db, &json!({ "projectId": project })), thread(&db, &json!({ "incognito": true })));
        let under = thread(&db, &json!({ "parentThreadId": secret }));
        turn(&db, open, 0, "claude-opus-5-5", &used(1_000_000, Some(7.0)));
        turn(&db, open, DAY - 1, "claude-opus-5-5", &used(1_000_000, None));
        turn(&db, open, DAY, "claude-opus-5-5", &Value::Null);
        turn(&db, secret, DAY, "nobody-knows-it", &used(5, Some(0.5)));
        turn(&db, under, DAY, "nobody-knows-it", &used(6, None));
        turn(&db, ThreadId::new(), 2 * DAY - 1, "claude-opus-5-5", &used(1_000_000, None));
        turn(&db, open, 2 * DAY, "claude-opus-5-5", &used(1, None));

        let all = past(&db, false, 2, json!({}));
        let mut rows: Vec<_> = all
            .rows
            .iter()
            .map(|row| {
                (row.bucket, &*row.provider_id, row.turns, row.reported, row.priced, row.usage.cost_usd_equivalent)
            })
            .collect();
        rows.sort_by_key(|row| (row.0, row.1));
        assert_eq!(
            rows,
            [(0, "claude", 2, 2, 2, Some(40.0)), (1, "claude", 2, 1, 1, Some(20.0)), (1, "codex", 2, 2, 1, Some(0.5)),]
        );
        assert_eq!(all.incognito.output_tokens, 11);
        assert_eq!(all.threads.iter().map(|row| row.turns).sum::<u64>(), 5, "one that is gone has no name to show");
        let of = |id: Option<ProjectId>| all.projects.iter().find(|project| project.project_id == id).unwrap();
        assert_eq!((of(Some(project)).name.as_deref(), of(Some(project)).turns, of(None).turns), (Some("Here"), 3, 3));

        let here = past(&db, true, 2, json!({ "projectId": project, "providerId": "claude" }));
        assert_eq!((here.rows.len(), here.threads.len(), here.projects.len(), here.incognito.tokens()), (2, 1, 2, 0));
        assert_eq!(past(&db, true, 2, json!({ "projectId": null, "providerId": "codex" })).rows.len(), 0);

        let spending = Spending { db: &db, prices: Arc::new(Table::shipped()), is_guest: false, own: None };
        let asked = json!({ "threadId": open, "edges": [0, 3 * DAY] });
        let turns = spending.detail(&serde_json::from_value(asked).unwrap()).unwrap().turns;
        let ran = turns.iter().filter(|turn| turn.model.as_deref() == Some("claude-opus-5-5")).count();
        assert_eq!((turns.len(), ran), (4, 4), "it says what ran, not what was asked for");
    }

    #[test]
    fn the_first_of_every_ranking_are_there() {
        let db = Db::empty();
        let one = |tokens, turns, cost| {
            let id = thread(&db, &json!({}));
            (0..turns).for_each(|_| turn(&db, id, 0, "nobody-knows-it", &used(tokens, cost)));
            id
        };
        let large: Vec<_> = (1..=10).map(|number| one(number * 1000, 2, None)).collect();
        let (small, dear, busy) = (one(10, 1, None), one(1, 1, Some(9.0)), one(1, 3, None));
        let shown: Vec<_> = past(&db, false, 1, json!({})).threads.iter().map(|row| row.thread_id).collect();
        assert!(large.iter().chain([&dear, &busy]).all(|id| shown.contains(id)));
        assert_eq!((shown.len(), shown.contains(&small)), (12, false));
    }

    /// `cargo test --release -p boite-core -- --ignored --nocapture a_year`
    #[test]
    #[ignore = "a measure, worth something in a release build only"]
    fn a_year_is_read_at_once() {
        let (db, step) = (Db::empty(), 366 * DAY / 60_000);
        let models = ["claude-opus-5-5", "claude-sonnet-5", "gpt-6", "claude-haiku-5-5", "claude-fable-5-2"];
        db.all("BEGIN", [], |_| Ok(())).unwrap();
        let threads: Vec<_> = (0..1500).map(|_| thread(&db, &json!({ "projectId": ProjectId::new() }))).collect();
        for number in 0..60_000 {
            let usage = json!({ "inputTokens": number, "outputTokens": 700, "cacheReadTokens": 90_000,
                "cacheWriteTokens": 4000, "cacheWriteHourTokens": 4000, "costUsdEquivalent": 0.25 });
            let at = (number / 40 + number % 7) % threads.len();
            turn(&db, threads[at], number as i64 * step, models[number % models.len()], &usage);
        }
        db.all("COMMIT", [], |_| Ok(())).unwrap();
        let mut times = [0; 20].map(|_| {
            let started = Instant::now();
            let all = past(&db, false, 366, json!({}));
            let time = started.elapsed();
            assert_eq!(all.rows.iter().map(|row| row.turns).sum::<u64>(), 60_000);
            time
        });
        times.sort();
        println!("60,000 turns of a year: {:?} at best, {:?} as a rule", times[0], times[10]);
    }
}
