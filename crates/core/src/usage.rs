//! What the agents spent.
//!
//! Each turn says what it used once it is over, and that is all there is to know: every total here is made from the
//! turns when somebody asks. The index `turns_spent` holds all that these need, so that none of the turns is opened.

use crate::{
    error::{Error, Result},
    prices::{self, Table},
    projects,
    router::{Ctx, Routes},
    store::{Db, Tx},
};
use api::{
    ProjectId, ThreadId, Time,
    threads::Thread,
    turns::{Turn, Usage},
    usage::{
        Detail, Get, GetParams, History, HistoryParams, MOST_EDGES, MOST_TURNS, OfThread, Past, Price, Project, Row,
        Spender, Spent, ThreadParams, Totals,
    },
};
use rusqlite::Params;
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};
use tokio::task::spawn_blocking;

/// How many conversations each ranking has.
const RANKED: usize = 10;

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
        ctx.app.read(|db| find(&Spending { db, prices, is_guest: ctx.caller.is_guest() }))
    };
    spawn_blocking(read).await?
}

/// The turns of a conversation that goes for good lose all that says whose they were. What they used still counts.
pub fn keep(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let bare = "UPDATE turns SET data = json_object('finishedAt', finished, 'usage', data -> 'usage',
                       'execution', json_object('providerId', provider, 'model', model))
                 WHERE thread = ?1 AND finished IS NOT NULL";
    tx.execute(bare, [thread]).map(drop)
}

struct Spending<'a> {
    db: &'a Db,
    prices: Arc<Table>,
    /// A device sees no conversation and no project that was removed. The totals have them.
    is_guest: bool,
}

/// What some turns of one model used.
#[derive(Clone, Default)]
struct Sums {
    usage: Usage,
    turns: u64,
    /// How many of them said what they used, and how many of these what it cost.
    reported: u64,
    priced: u64,
    /// What those cost that counted no token.
    tokenless: f64,
}

impl Sums {
    fn add(&mut self, used: Option<Usage>) {
        self.turns += 1;
        let Some(used) = used else { return };
        self.reported += 1;
        self.usage = self.usage + used;
        if let Some(cost) = used.cost_usd_equivalent {
            self.priced += 1;
            self.tokenless += if used.tokens() == 0 { cost } else { 0.0 };
        }
    }

    /// The public price when there is one, so that all agents are counted alike. Else what the agent said.
    fn priced(&self, prices: &Table, model: Option<&str>) -> (Total, Option<Price>) {
        let Self { mut usage, turns, reported, mut priced, tokenless } = self.clone();
        let quote = model.filter(|_| reported > 0).and_then(|model| prices.cost(model, &usage));
        if let Some((cost, _)) = &quote {
            usage.cost_usd_equivalent = Some(cost + tokenless);
            priced = reported;
        }
        (Total { usage, turns, reported, priced }, quote.map(|(_, price)| price))
    }
}

/// What turns of any model used and cost.
#[derive(Clone, Copy, Default)]
struct Total {
    usage: Usage,
    turns: u64,
    reported: u64,
    priced: u64,
}

impl Total {
    fn join(&mut self, other: Self) {
        self.usage = self.usage + other.usage;
        self.turns += other.turns;
        self.reported += other.reported;
        self.priced += other.priced;
    }

    fn cost(&self) -> f64 {
        self.usage.cost_usd_equivalent.unwrap_or(0.0)
    }
}

/// What ran the turns. There are few of them, so each has a number, and sums are a list with one place for each.
#[derive(Default)]
struct Models(Vec<(String, Option<String>)>);

type Sorted = Vec<Sums>;

impl Models {
    fn number(&mut self, turn: &Over) -> usize {
        let is_it =
            |(provider, model): &(String, Option<String>)| provider == turn.provider && model.as_deref() == turn.model;
        self.0.iter().position(is_it).unwrap_or_else(|| {
            self.0.push((turn.provider.into(), turn.model.map(Into::into)));
            self.0.len() - 1
        })
    }
}

fn add(sums: &mut Sorted, model: usize, used: Option<Usage>) {
    if sums.len() <= model {
        sums.resize(model + 1, Sums::default());
    }
    sums[model].add(used);
}

/// A turn that is over, as the index has it.
struct Over<'a> {
    at: Time,
    /// Empty once its conversation is gone.
    thread: &'a str,
    provider: &'a str,
    model: Option<&'a str>,
    used: Option<Usage>,
}

/// Each turn that is over, of those a condition selects.
fn over(db: &Db, which: &str, params: impl Params, mut tell: impl FnMut(&Over)) -> Result<()> {
    let sql = format!(
        "SELECT finished, thread, provider, model, input, output, cached, wrote, kept, cost FROM turns
          WHERE finished IS NOT NULL AND {which}"
    );
    let read = |row: &rusqlite::Row| {
        let count = |place| row.get(place).map(i64::cast_unsigned);
        let used = row.get::<_, Option<i64>>(4)?.map(|input| -> rusqlite::Result<_> {
            Ok(Usage {
                input_tokens: input.cast_unsigned(),
                output_tokens: count(5)?,
                cache_read_tokens: count(6)?,
                cache_write_tokens: count(7)?,
                cache_write_hour_tokens: row.get::<_, Option<i64>>(8)?.map(i64::cast_unsigned),
                cost_usd_equivalent: row.get(9)?,
                buckets: None,
            })
        });
        tell(&Over {
            at: row.get(0)?,
            thread: row.get_ref(1)?.as_str_or_null()?.unwrap_or_default(),
            provider: row.get_ref(2)?.as_str()?,
            model: row.get_ref(3)?.as_str_or_null()?,
            used: used.transpose()?,
        });
        Ok(())
    };
    db.all(&sql, params, read).map(drop)
}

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
    is_deleted: bool,
    sums: Sorted,
}

impl Spending<'_> {
    fn totals(&self, asked: GetParams) -> Result<Totals> {
        let mut totals = Totals { by_thread: HashMap::new(), total: Usage::default() };
        if let Some(id) = asked.thread_id {
            self.thread(id)?;
            over(self.db, "thread = ?1", [id], |turn| totals.total = totals.total + turn.used.unwrap_or_default())?;
            totals.by_thread.insert(id, totals.total);
            return Ok(totals);
        }
        let mut places = self.places()?;
        over(self.db, "1", [], |turn| {
            totals.total = totals.total + turn.used.unwrap_or_default();
            if let Some(place) = places.get_mut(turn.thread) {
                add(&mut place.sums, 0, turn.used);
            }
        })?;
        let shown = places.into_values().filter(|place| !place.sums.is_empty() && !(self.is_guest && place.is_deleted));
        totals.by_thread = shown.filter_map(|place| Some((place.id?, place.sums[0].usage))).collect();
        Ok(totals)
    }

    fn past(&self, asked: HistoryParams) -> Result<Past> {
        let HistoryParams { edges, provider_id, project_id } = asked;
        let (from, until) = span(&edges)?;
        let names: HashMap<_, _> =
            projects::names(self.db)?.into_iter().map(|(id, name, removed)| (id, (name, removed))).collect();
        let is_removed = |id| names.get(&id).is_none_or(|(_, removed)| *removed);
        let may_ask = !matches!(project_id, Some(Some(id)) if self.is_guest && is_removed(id));
        let is_asked = |place: &Place| may_ask && project_id.is_none_or(|project| project == place.project);

        let mut models = Models::default();
        let mut days = vec![Sorted::new(); edges.len() - 1];
        let mut places = self.places()?;
        // Those that are gone, and those a rewind holds apart, which can still come back.
        let mut nowhere = Place { is_deleted: true, ..Place::default() };
        let mut day = 0;
        over(self.db, "finished >= ?1 AND finished < ?2 ORDER BY finished", (from, until), |turn| {
            while turn.at >= edges[day + 1] {
                day += 1;
            }
            let model = models.number(turn);
            let place = places.get_mut(turn.thread).unwrap_or(&mut nowhere);
            add(&mut place.sums, model, turn.used);
            if is_asked(place) {
                add(&mut days[day], model, turn.used);
            }
        })?;

        let wanted = provider_id.as_deref();
        let mut rows = vec![];
        for (bucket, sums) in days.iter().enumerate() {
            for (sums, (provider, model)) in sums.iter().zip(&models.0) {
                if sums.turns > 0 && wanted.is_none_or(|wanted| wanted == provider) {
                    let (Total { usage, turns, reported, priced }, price) = sums.priced(&self.prices, model.as_deref());
                    let (provider_id, model) = (provider.clone(), model.clone());
                    rows.push(Row { bucket, provider_id, model, turns, reported, priced, usage, price });
                }
            }
        }

        let mut by_project = HashMap::<_, Total>::new();
        let mut incognito = Total::default();
        let mut spenders = vec![];
        for place in places.values().chain([&nowhere]).filter(|place| !place.sums.is_empty()) {
            by_project.entry(place.project).or_default().join(self.total(&models, &place.sums, None));
            if is_asked(place) {
                let total = self.total(&models, &place.sums, wanted);
                incognito.join(if place.is_incognito { total } else { Total::default() });
                spenders.extend(place.id.filter(|_| !(self.is_guest && place.is_deleted)).map(|id| (id, total)));
            }
        }
        let projects = by_project.into_iter().filter_map(|(project_id, Total { turns, usage, .. })| {
            let removed = project_id.is_some_and(is_removed);
            let name = project_id.and_then(|id| Some(names.get(&id)?.0.clone()));
            (!(removed && self.is_guest)).then_some(Project { project_id, name, removed, turns, usage })
        });
        Ok(Past {
            rows,
            threads: self.ranked(spenders, wanted)?,
            projects: projects.collect(),
            pricing: self.prices.pricing(),
            incognito: incognito.usage,
            edges,
        })
    }

    /// All together, or what one provider ran of it.
    fn total(&self, models: &Models, sums: &Sorted, wanted: Option<&str>) -> Total {
        let mut total = Total::default();
        for (sums, (provider, model)) in sums.iter().zip(&models.0) {
            if sums.turns > 0 && wanted.is_none_or(|wanted| wanted == provider) {
                total.join(sums.priced(&self.prices, model.as_deref()).0);
            }
        }
        total
    }

    /// Those that are first by any of the measures a person can choose.
    fn ranked(&self, all: Vec<(ThreadId, Total)>, wanted: Option<&str>) -> Result<Vec<Spender>> {
        let measures: [fn(&Total) -> f64; 3] =
            [|total| total.usage.tokens() as f64, Total::cost, |total| total.turns as f64];
        let mut first = BTreeSet::new();
        for measure in measures {
            let mut order: Vec<_> = (0..all.len()).filter(|place| measure(&all[*place].1) > 0.0).collect();
            order.sort_by(|one, other| measure(&all[*other].1).total_cmp(&measure(&all[*one].1)));
            first.extend(order.into_iter().take(RANKED));
        }
        first.into_iter().map(|place| Ok(spender(self.thread(all[place].0)?, all[place].1, wanted))).collect()
    }

    fn detail(&self, asked: &ThreadParams) -> Result<Detail> {
        let (from, until) = span(&asked.edges)?;
        let wanted = asked.provider_id.as_deref();
        let total = |id: ThreadId| -> Result<_> {
            let (mut models, mut sums) = (Models::default(), Sorted::new());
            over(self.db, "thread = ?1 AND finished >= ?2 AND finished < ?3", (id, from, until), |turn| {
                add(&mut sums, models.number(turn), turn.used);
            })?;
            Ok(self.total(&models, &sums, wanted))
        };
        let id = asked.thread_id;
        let (thread, own) = (self.thread(id)?, total(id)?);

        let last = "WHERE thread = ?1 AND finished >= ?2 AND finished < ?3 AND (?4 IS NULL OR provider = ?4)
                    ORDER BY finished DESC, rowid DESC LIMIT ?5";
        let mut turns = self.db.rows::<Turn>(last, (id, from, until, wanted, MOST_TURNS as i64 + 1))?;
        let truncated = turns.len() > MOST_TURNS;
        turns.truncate(MOST_TURNS);

        let started = "SELECT id FROM threads WHERE parent = ?1
                       UNION ALL SELECT id FROM trash WHERE data ->> 'parentThreadId' = ?1 AND NOT ?2";
        let mut children = vec![];
        for child in self.db.all(started, (id, self.is_guest), |row| row.get(0))? {
            let total = total(child)?;
            if total.turns > 0 {
                children.push(spender(self.thread(child)?, total, wanted));
            }
        }
        children.sort_by(|one, other| {
            let cost = |spender: &Spender| spender.usage.cost_usd_equivalent.unwrap_or(0.0);
            cost(other).total_cmp(&cost(one)).then_with(|| other.usage.tokens().cmp(&one.usage.tokens()))
        });
        Ok(Detail {
            thread: spender(thread, own, wanted),
            reported: own.reported,
            priced: own.priced,
            turns: turns.into_iter().rev().map(|turn| self.spent(turn)).collect(),
            truncated,
            children,
        })
    }

    fn spent(&self, Turn { id, finished_at, usage, execution, .. }: Turn) -> Spent {
        let mut sums = Sums::default();
        sums.add(usage);
        let model = execution.effective_model.or(execution.model);
        let (total, price) = sums.priced(&self.prices, model.as_deref());
        Spent {
            turn_id: id,
            finished_at: finished_at.unwrap_or_default(),
            provider_id: execution.provider_id,
            model,
            usage: usage.map(|_| total.usage),
            price,
        }
    }

    /// Every conversation there is, by its id, deleted ones included.
    fn places(&self) -> Result<HashMap<String, Place>> {
        let all = "WITH RECURSIVE hidden (id) AS (
                     SELECT id FROM threads WHERE data ->> 'incognito'
                     UNION SELECT threads.id FROM threads JOIN hidden ON parent = hidden.id)
                   SELECT id, project, id IN hidden, 0 FROM threads
                   UNION ALL SELECT id, data ->> 'projectId', 0, 1 FROM trash";
        let read = |row: &rusqlite::Row| {
            let (id, project) = (Some(row.get(0)?), row.get(1)?);
            let (is_incognito, is_deleted) = (row.get(2)?, row.get(3)?);
            Ok((row.get(0)?, Place { id, project, is_incognito, is_deleted, sums: vec![] }))
        };
        Ok(self.db.all(all, [], read)?.into_iter().collect())
    }

    fn thread(&self, id: ThreadId) -> Result<Thread> {
        let deleted = "SELECT data FROM trash WHERE id = ?1 AND NOT ?2";
        match (self.db.find::<Thread>(id)?, self.db.one::<String>(deleted, (id, self.is_guest))?) {
            (Some(thread), _) => Ok(thread),
            (None, Some(deleted)) => Ok(serde_json::from_str(&deleted)?),
            (None, None) => Err(Error::missing("conversation", id)),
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
    use api::{AccountId, TurnId};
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

    fn past(db: &Db, is_guest: bool, days: i64, more: Value) -> Past {
        let edges: Vec<_> = (0..=days).map(|day| day * DAY).collect();
        let mut asked = json!({ "edges": edges });
        asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let spending = Spending { db, prices: Arc::new(Table::shipped()), is_guest };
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
        assert_eq!(past(&db, true, 2, json!({ "projectId": null, "providerId": "codex" })).rows.len(), 1);

        let spending = Spending { db: &db, prices: Arc::new(Table::shipped()), is_guest: false };
        let asked = json!({ "threadId": open, "edges": [0, 3 * DAY] });
        let turns = spending.detail(&serde_json::from_value(asked).unwrap()).unwrap().turns;
        let ran = turns.iter().filter(|turn| turn.model.as_deref() == Some("claude-opus-5-5")).count();
        assert_eq!((turns.len(), ran), (4, 4), "it says what ran, not what was asked for");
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
