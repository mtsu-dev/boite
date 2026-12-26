//! A look at a mailbox. Gmail tells nobody that a mail came, so somebody looks: every few seconds while a trigger reads
//! the mailbox, and not at all otherwise.

use super::{
    edit,
    gmail::{self, Letter},
    reading::{MARGIN, Queued, Reading, Seen, Sort, is_read, mark, readers, receipt},
    sort,
};
use crate::{
    App,
    error::{Error, Result, log},
    mcp::gmail::{Miss, find},
    mochis::{Mochi, triggers, wakes},
    policy,
    store::{Db, Document, Tx},
    timers::{self, Timer},
    turns,
};
use api::{
    MailboxId, Time, TriggerId,
    mails::{Access, Filter, Mail, Mailbox, Sorter, Withheld},
    mcp::Server,
    policy::Rule,
    triggers::{Source, Trigger},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    env,
    sync::LazyLock,
    time::Duration,
};

const DAY: Duration = Duration::from_secs(24 * 3_600);
/// The longest after a check that failed.
const LONGEST: Duration = Duration::from_secs(5 * 60);
/// While the rules of the machine close Gmail.
const FORBIDDEN: Duration = Duration::from_secs(60);
/// How often a check looks further back, and how far.
const FULL_EVERY: Duration = Duration::from_secs(30 * 60);
const FULL: Duration = Duration::from_secs(48 * 3_600);
/// What came while nobody looked for longer than this is not told.
const CATCH_UP: Duration = Duration::from_secs(7 * 24 * 3_600);
const PAGES: usize = 2;
const FULL_PAGES: usize = 10;
/// The mails that one check reads.
const READS: usize = 50;
const SEEN_FOR: Duration = Duration::from_secs(8 * 24 * 3_600);
const SEEN: usize = 5_000;
const QUEUE: usize = 200;
/// The mails that one turn tells.
const TOLD: usize = 10;
const SORTS: usize = 3;
const LETTERS: usize = 500;

/// How long between two checks. The tests do not wait as long.
static PACE: LazyLock<Duration> = LazyLock::new(|| {
    let set = env::var("BOITE_MAIL_PACE").ok().and_then(|pace| pace.parse().ok());
    set.map_or(Duration::from_secs(15), Duration::from_millis)
});

/// The mails that were read, by their mailbox. One that is gone is known to be.
pub type Letters = HashMap<(MailboxId, String), Option<Letter>>;

/// The timer of a mailbox is due. Google may take its time, which nobody waits for.
pub fn due(tx: &mut Tx, id: MailboxId) -> Result<()> {
    tx.then(move |app| drop(host::task::spawn(look(app, id))));
    Ok(())
}

async fn look(app: &'static App, id: MailboxId) {
    let mut letters = app.mail.letters.lock().await;
    let (epoch, ended) = match app.write(|tx| begin(tx, id)) {
        Ok(Some((round, reading))) => (reading.epoch, Check { app, letters: &mut letters, round }.run(&reading).await),
        Ok(None) => return,
        Err(error) => return log!("mailbox {id}: {error:?}"),
    };
    if let Err(error) = app.write(|tx| again(tx, id, epoch, ended)) {
        log!("mailbox {id}: {error:?}");
    }
}

/// What a check is about.
struct Round {
    mailbox: MailboxId,
    epoch: u64,
    server: Server,
    readers: Vec<Trigger>,
    is_forbidden: bool,
}

fn is_forbidden() -> bool {
    policy::forbids(Rule::MailTriggers) || policy::forbids(Rule::Mcp)
}

fn begin(tx: &mut Tx, id: MailboxId) -> Result<Option<(Round, Reading)>> {
    let Some(mailbox) = tx.find::<Mailbox>(id)? else { return Ok(None) };
    let Some(server) = find(tx, mailbox.server_id.as_ref())? else { return Ok(None) };
    if !is_read(tx, &mailbox)? {
        return Ok(None);
    }
    let reading = Reading::of(tx, id)?;
    let readers = readers(tx, &mailbox)?;
    Ok(Some((Round { mailbox: id, epoch: reading.epoch, server, readers, is_forbidden: is_forbidden() }, reading)))
}

/// When the next check comes. One that failed is tried again later each time.
fn again(tx: &mut Tx, id: MailboxId, epoch: u64, ended: Result<()>) -> Result<()> {
    let Some(mailbox) = tx.find::<Mailbox>(id)? else { return Ok(()) };
    let reading = Reading::of(tx, id)?;
    if reading.epoch != epoch || !is_read(tx, &mailbox)? {
        return Ok(());
    }
    let tries = if ended.is_ok() { 0 } else { reading.tries + 1 };
    let later = match ended {
        Ok(()) if is_forbidden() => FORBIDDEN,
        Ok(()) => *PACE,
        Err(error) => {
            if tries == 1 {
                log!("mailbox {id}: it could not be read and is tried again: {error:?}");
            }
            LONGEST.min(*PACE * 2_u32.pow(tries.min(8)))
        }
    };
    if tries != reading.tries {
        Reading { tries, ..reading }.put(tx, id)?;
    }
    timers::set_first(tx, &Timer::Mail(id), tx.now + later)
}

/// One look at a mailbox.
struct Check<'a> {
    app: &'static App,
    letters: &'a mut Letters,
    round: Round,
}

/// How far a check looks.
struct Span {
    /// Nothing from before is told.
    floor: Time,
    after: Time,
    pages: usize,
    is_full: bool,
}

impl Span {
    fn of(reading: &Reading, now: Time) -> Self {
        let since = reading.since.unwrap_or(now);
        let last = reading.checked_at.unwrap_or(since);
        let floor = since.max(now - CATCH_UP);
        let is_full = reading.full_at.is_none_or(|at| now - at >= FULL_EVERY);
        let near = last - MARGIN;
        let after = floor.max(if is_full { near.min(now - FULL) } else { near });
        let is_long = is_full || now - last > MARGIN;
        Self { floor, after, pages: if is_long { FULL_PAGES } else { PAGES }, is_full }
    }
}

/// What a check found.
struct News {
    /// Those that are taken in, read or not.
    taken: BTreeSet<String>,
    /// Those that count for somebody, the oldest first.
    fresh: Vec<(Time, String)>,
    /// Some are left for the next check.
    has_more: bool,
}

impl Check<'_> {
    async fn run(mut self, reading: &Reading) -> Result<()> {
        if self.round.is_forbidden {
            return Ok(());
        }
        let now = Time::now();
        let span = Span::of(reading, now);
        // Gmail counts in seconds. A promotion is listed too: a trigger that is saved later is not told of an old one.
        let query = format!("after:{} -in:sent -in:chats", span.after.0 / 1_000 - 1);
        let found = gmail::search(self.app, &self.round.server, &query, span.pages).await.map_err(missed)?;
        let seen = self.app.read(|view| Seen::of(view, self.round.mailbox))?.0;
        let news = self.read(found.mails, &seen, span.floor).await?;
        self.app.write(|tx| self.take_in(tx, news, span.is_full.then_some(found.withheld), now))?;
        for trigger in self.round.readers.iter().map(|trigger| trigger.id).collect::<Vec<_>>() {
            self.offer(trigger).await?;
        }
        Ok(())
    }

    /// Whether the reading that this check began with goes on. Nothing more is asked of Google once it does not.
    fn is_current(&self, db: &Db) -> Result<()> {
        let id = self.round.mailbox;
        let is_connected = db.find::<Mailbox>(id)?.is_some_and(|mailbox| mailbox.status == Access::Connected);
        if is_connected && Reading::of(db, id)?.epoch == self.round.epoch {
            Ok(())
        } else {
            Err(Error::Unavailable("The reading of this mailbox is over.".into()))
        }
    }

    async fn letter(&mut self, id: &str) -> Result<Option<Letter>> {
        let key = (self.round.mailbox, id.to_string());
        if let Some(known) = self.letters.get(&key) {
            return Ok(known.clone());
        }
        self.app.read(|view| self.is_current(view))?;
        let letter = gmail::get(self.app, &self.round.server, id).await.map_err(missed)?;
        if self.letters.len() >= LETTERS {
            self.letters.clear();
        }
        self.letters.insert(key, letter.clone());
        Ok(letter)
    }

    async fn read(&mut self, listed: Vec<gmail::Listed>, seen: &BTreeMap<String, Time>, floor: Time) -> Result<News> {
        let filters: Vec<_> = self.round.readers.iter().filter_map(|trigger| wants(trigger).map(|it| it.0)).collect();
        let mut news = News { taken: BTreeSet::new(), fresh: vec![], has_more: false };
        let mut reads = 0;
        for listed in listed {
            if news.taken.contains(&listed.id) || seen.contains_key(&listed.id) {
                continue;
            }
            // A thread is listed whole for one new mail in it.
            let is_old = listed.date.is_some_and(|date| date < floor - DAY);
            if !is_old && filters.iter().any(|filter| listed.may_count(*filter)) {
                if reads == READS {
                    news.has_more = true;
                    continue;
                }
                reads += 1;
                let letter = self.letter(&listed.id).await?;
                if let Some(letter) = letter.filter(|it| it.received >= floor && it.counts(Filter::All)) {
                    news.fresh.push((letter.received, listed.id.clone()));
                }
            }
            news.taken.insert(listed.id);
        }
        news.fresh.sort();
        Ok(news)
    }

    fn take_in(&self, tx: &mut Tx, news: News, withheld: Option<BTreeMap<String, usize>>, now: Time) -> Result<()> {
        self.is_current(tx)?;
        let id = self.round.mailbox;
        if !news.taken.is_empty() {
            let mut seen = Seen::of(tx, id)?.0;
            seen.extend(news.taken.into_iter().map(|mail| (mail, now)));
            seen.retain(|_, at| *at + SEEN_FOR > now);
            if seen.len() > SEEN {
                let mut times: Vec<_> = seen.values().copied().collect();
                times.sort();
                let oldest = times[times.len() - SEEN];
                seen.retain(|_, at| *at >= oldest);
            }
            Seen(seen).put(tx, id)?;
        }
        let mut reading = Reading::of(tx, id)?;
        for trigger in readers(tx, &tx.get::<Mailbox>(id)?)? {
            let queue = reading.queues.entry(trigger.id).or_default();
            for (_, mail) in &news.fresh {
                let is_told = turns::made::<String>(tx, Some(&receipt(trigger.id, mail)))?.is_some();
                if !is_told && !queue.iter().any(|queued| queued.id == *mail) {
                    queue.push(Queued { id: mail.clone(), sort: Sort::New });
                }
            }
            let over = queue.len().saturating_sub(QUEUE);
            queue.drain(..over);
        }
        reading.queues.retain(|_, queue| !queue.is_empty());
        reading.since.get_or_insert(now);
        // One that left some looks from the same place next time.
        if !news.has_more {
            reading.checked_at = Some(now);
            reading.full_at = if withheld.is_some() { Some(now) } else { reading.full_at };
        }
        reading.put(tx, id)?;
        withheld.map_or(Ok(()), |reasons| note_withheld(tx, id, reasons, now))
    }

    /// Hands a trigger what waits for it, once its sort let it through.
    async fn offer(&mut self, trigger: TriggerId) -> Result<()> {
        let (id, app) = (self.round.mailbox, self.app);
        let Some(trigger) = app.read(|view| view.find::<Trigger>(trigger))? else { return Ok(()) };
        let Some((filter, sorter)) = wants(&trigger) else { return Ok(()) };
        let queue = app.read(|view| Reading::of(view, id))?.queues.remove(&trigger.id).unwrap_or_default();
        let (mut mails, mut dropped, mut looked) = (vec![], vec![], 0);
        for queued in &queue {
            if mails.len() == TOLD {
                break;
            }
            looked += 1;
            match self.letter(&queued.id).await?.filter(|letter| letter.counts(filter)) {
                None => dropped.push(queued.id.clone()),
                Some(letter) if sorter.is_none() || self.is_through(trigger.id, queued, &letter.mail)? => {
                    mails.push(letter.mail);
                }
                Some(_) => {}
            }
        }
        app.write(|tx| {
            self.is_current(tx)?;
            if !dropped.is_empty() {
                let mut reading = Reading::of(tx, id)?;
                if let Some(queue) = reading.queues.get_mut(&trigger.id) {
                    queue.retain(|queued| !dropped.contains(&queued.id));
                }
                reading.put(tx, id)?;
            }
            triggers::mail_came(tx, trigger.id, mails, queue.len() - looked)
        })
    }

    /// Whether a mail wakes its mochi. One that nobody sorted yet is sorted now, if there is room.
    fn is_through(&self, trigger: TriggerId, queued: &Queued, mail: &Mail) -> Result<bool> {
        match queued.sort {
            Sort::Wakes => return Ok(true),
            Sort::Running => return Ok(false),
            Sort::New => {}
        }
        let (app, id) = (self.app, self.round.mailbox);
        let begun = app.write(|tx| {
            self.is_current(tx)?;
            // Its owner may have changed it while Google answered.
            let trigger = tx.get::<Trigger>(trigger)?;
            let Some((_, Some(sorter))) = wants(&trigger) else { return Ok(true) };
            let mochi = tx.get::<Mochi>(trigger.own.agent_id)?;
            if wakes::may_work(tx, &mochi)? && sort::running(tx, &trigger)? < SORTS {
                sort::begin(tx, &mochi, &trigger, sorter, id, mail)?;
            }
            Ok(false)
        });
        if let Err(error) = &begun {
            app.read(|view| self.is_current(view))?;
            log!("the sort of a mail for {trigger} could not begin, so it wakes its mochi: {error:?}");
            app.write(|tx| mark(tx, id, trigger, &queued.id, Sort::Wakes))?;
        }
        Ok(begun.unwrap_or(true))
    }
}

fn wants(trigger: &Trigger) -> Option<(Filter, Option<&Sorter>)> {
    match &trigger.own.source {
        Source::Mail { filter, triage, .. } => Some((*filter, triage.as_ref())),
        Source::Webhook | Source::File { .. } | Source::Pr { .. } | Source::Incidents { .. } => None,
    }
}

fn missed(miss: Miss) -> Error {
    let (Miss::Refused(why) | Miss::Later(why)) = miss;
    Error::Unavailable(why)
}

/// What Google keeps for itself is counted for its person, all but what it takes for spam.
fn note_withheld(tx: &mut Tx, id: MailboxId, mut reasons: BTreeMap<String, usize>, at: Time) -> Result<()> {
    reasons.remove("SPAM");
    let count = reasons.values().sum();
    let withheld = (count > 0).then_some(Withheld { count, reasons, at });
    let same =
        |mailbox: &Mailbox| mailbox.withheld.as_ref().map(|it| &it.reasons) == withheld.as_ref().map(|it| &it.reasons);
    if same(&tx.get(id)?) { Ok(()) } else { edit(tx, id, |mailbox| mailbox.withheld = withheld).map(drop) }
}
