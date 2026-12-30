//! The one thread that talks to the core. The window asks through it, and it hands over what the core says as [`News`]
//! already decoded, in the order it was said.

mod again;
mod latest;

pub use again::Again;

use latest::Latest;

#[cfg(not(afar))]
use crate::desk::record::Record;
use crate::{
    desk::{
        Desk,
        away::Away,
        far::{self, Way, is_back},
    },
    facts::{Fact, Mark},
    kept_words,
    store::{Change, News},
    tasks::{self, Goes, Instant, Tasks, sleep, sleep_until},
    terminal::Shells,
    vault,
    words::Words,
};
use anyhow::Result;
use api::{Method, Problem, code};
use client::{Client, Events, Told};
use std::{
    cell::RefCell,
    collections::HashMap,
    mem::{replace, take},
    path::{Path, PathBuf},
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// How long to wait before looking for the core again: at first, and at most.
const SOON: Duration = Duration::from_millis(250);
const LATE: Duration = Duration::from_secs(5);
/// The same after a core that did not start, or that lets this window in no more.
const FAILS: Duration = Duration::from_secs(4);
const FAILS_LATE: Duration = Duration::from_secs(60);
/// The same of another machine, at most: that one is off for hours, and the group says when it comes back.
const OFF_LATE: Duration = Duration::from_secs(20);
/// How long an answer may be waited for before looking whether the core is well.
const SILENT: Duration = Duration::from_secs(10);

/// Whether a person looks at what is asked for again and again, and whether it is.
#[derive(Debug, Default)]
pub struct Look {
    pub seen: AtomicBool,
    pub runs: AtomicBool,
}

pub struct Link {
    asks: UnboundedSender<Asked>,
    pub news: Receiver<News>,
    /// What the shells print is read here, and the window looks at it when it draws.
    pub shells: Shells,
    told: Teller,
    tasks: Tasks,
    /// The language that the core's refusals are said in.
    french: Arc<AtomicBool>,
    /// Where the core of this computer passes on what is for another machine.
    leads: String,
    latest: Latest,
}

enum Asked {
    Core(Ask),
    /// Ends the core of this window, which says nothing, and starts another. Tries another machine again at once.
    Restart,
}

struct Ask {
    post: Post,
    /// None when nobody waits for the answer.
    then: Option<Then>,
}

impl Ask {
    /// Sends it, and keeps what to do with the answer. The connection may have ended a moment ago, and nobody said so
    /// yet: it did not leave, and is given back for the next one.
    fn post(self, client: &Client, waiting: &mut HashMap<u64, Then>, news: &Teller) -> Option<Self> {
        let sent = (self.post)(client);
        self.sent(sent, waiting, news)
    }

    fn sent(self, sent: Result<u64, Problem>, waiting: &mut HashMap<u64, Then>, news: &Teller) -> Option<Self> {
        match (sent, self.then) {
            (Err(problem), then) if problem.code == code::UNAVAILABLE => return Some(Self { then, ..self }),
            (Ok(id), Some(then)) => drop(waiting.insert(id, then)),
            (Err(problem), Some(then)) => news.tell(then(Err(problem))),
            (_, None) => {}
        }
        None
    }

    fn refuse(self, news: &Teller) {
        if let Some(then) = self.then {
            news.tell(then(Err(unasked())));
        }
    }
}

type Post = Box<dyn Fn(&Client) -> Result<u64, Problem> + Send>;
type Then = Box<dyn FnOnce(Result<Told, Problem>) -> News + Send>;

impl Link {
    /// `wake` is called after each piece of news.
    pub fn new(desk: &Desk, wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        Self::by(Way::here(desk), wake)
    }

    /// The same by another way than to the core of this computer.
    pub fn by(way: Way, wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let (asks, asked) = unbounded_channel();
        let (tell, news) = channel();
        let told = Teller { tell, wake: Arc::new(wake) };
        let (tells, shells) = (told.clone(), Shells::default());
        let prints = shells.clone();
        let leads = way.leads();
        let tasks = Tasks::begin("link", move || run(way, asked, tells, prints))?;
        Ok(Self { asks, news, shells, told, tasks, french: Arc::default(), leads, latest: Latest::default() })
    }

    pub fn speak(&self, words: &Words) {
        self.french.store(words.french, Ordering::Relaxed);
    }

    /// Asks the core for something. What `news` makes of the answer comes with the rest of the news, and a refusal is said.
    pub fn ask<M: Method<Params: Send + 'static>>(
        &self,
        params: M::Params,
        news: impl FnOnce(M::Answer) -> News + Send + 'static,
    ) {
        self.try_ask::<M>(params, |answer| News::or_refused(answer, news));
    }

    /// The same for what the window shows by itself: what is lost with the connection is asked again with the next one, and
    /// the window says meanwhile that there is none.
    pub fn show<M: Method<Params: Send + 'static>>(
        &self,
        params: M::Params,
        news: impl FnOnce(M::Answer) -> News + Send + 'static,
    ) {
        self.try_ask::<M>(params, |answer| News::unless_cut(answer, |answer| News::or_refused(answer, news)));
    }

    /// The same for what only the store has to know, all of it.
    pub fn keep<M: Method<Params: Send + 'static>>(
        &self,
        params: M::Params,
        change: impl FnOnce(M::Answer) -> Change + Send + 'static,
    ) {
        let what = serde_json::to_string(&params).unwrap_or_default();
        self.latest::<M>(what, params, |answer| {
            News::unless_cut(answer, |answer| News::or_refused(answer, |answer| change(answer).into()))
        });
    }

    /// The same for what is asked again whenever it changes: an answer to an earlier question about `what` is not heard
    /// after that of a later one.
    pub fn latest<M: Method<Params: Send + 'static>>(
        &self,
        what: String,
        params: M::Params,
        then: impl FnOnce(Result<M::Answer, Problem>) -> News + Send + 'static,
    ) {
        self.try_ask::<M>(params, self.latest.only::<M>(what, then));
    }

    /// The same when there is something else to do about a refusal.
    pub fn try_ask<M: Method<Params: Send + 'static>>(
        &self,
        params: M::Params,
        then: impl FnOnce(Result<M::Answer, Problem>) -> News + Send + 'static,
    ) {
        let _ = self.asks.send(asked::<M>(self.french.clone(), params, then));
    }

    /// Asks again and again what a page shows, as long as `look` says that a person looks at it, then `last`.
    pub fn live<M: Method<Params: Clone + Send + 'static>>(
        &self,
        every: Duration,
        (params, last): (M::Params, Option<M::Params>),
        (look, mark): (Arc<Look>, Option<Mark>),
    ) {
        if look.runs.swap(true, Ordering::Relaxed) {
            return;
        }
        let (asks, french) = (self.asks.clone(), self.french.clone());
        self.tasks.spawn(async move {
            loop {
                sleep(every).await;
                let is_seen = look.seen.swap(false, Ordering::Relaxed);
                let Some(params) = is_seen.then(|| params.clone()).or_else(|| last.clone()) else { break };
                let _ = asks.send(asked::<M>(french.clone(), params, move |answer| {
                    let fact = Fact::of::<M>(answer);
                    if is_seen { News::Learned(mark.into_iter().fold(fact, Fact::to)) } else { News::Done }
                }));
                if !is_seen {
                    break;
                }
            }
            look.runs.store(false, Ordering::Relaxed);
        });
    }

    /// The path of something that the core serves, from the core of this computer.
    pub fn path(&self, path: &str) -> String {
        format!("{}{path}", self.leads)
    }

    /// Ends the core that this window started, when it says nothing any more, and starts another. Tries another machine
    /// again at once.
    pub fn restart(&self) {
        let _ = self.asks.send(Asked::Restart);
    }

    /// A way for another thread to say something that nobody waits for the answer of.
    pub fn teller<M: Method<Params: Send + 'static>>(&self) -> impl Fn(M::Params) + Send + 'static {
        let asks = self.asks.clone();
        move |params| {
            let ask = Ask { post: Box::new(move |client| client.post::<M>(&params)), then: None };
            let _ = asks.send(Asked::Core(ask));
        }
    }

    /// A way for another thread to have the window hear of something.
    pub fn newsman(&self) -> impl Fn(News) + Send + Sync + 'static {
        let told = self.told.clone();
        move |news| told.tell(news)
    }

    /// Does what takes a while away from the window. What it gives comes with the rest of the news.
    pub fn aside(&self, job: impl FnOnce() -> News + Send + 'static) {
        let told = self.told.clone();
        tasks::aside(move || told.tell(job()));
    }

    /// Says something to the window, from wherever it is known.
    pub fn tells(&self) -> impl Fn(News) + Send + use<> {
        let told = self.told.clone();
        move |news| told.tell(news)
    }

    /// The same for what has something to say on its way.
    pub fn along(&self, job: impl FnOnce(&dyn Fn(News)) + Send + 'static) {
        let told = self.told.clone();
        tasks::aside(move || job(&|news| told.tell(news)));
    }

    /// The same for what waits for somebody or something else.
    pub fn later<F: Future<Output = News>>(&self, job: impl FnOnce() -> F + Goes) {
        let told = self.told.clone();
        tasks::later(move || async move { told.tell(job().await) });
    }
}

#[derive(Clone)]
struct Teller {
    tell: Sender<News>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Teller {
    fn tell(&self, news: News) {
        if matches!(news, News::Inside) {
            return;
        }
        let _ = self.tell.send(news);
        (self.wake)();
    }
}

/// A question whose refusal is said in the language of the window.
fn asked<M: Method<Params: Send + 'static>>(
    french: Arc<AtomicBool>,
    params: M::Params,
    then: impl FnOnce(Result<M::Answer, Problem>) -> News + Send + 'static,
) -> Asked {
    let read = move |told: Result<Told, Problem>| {
        told.and_then(Told::answer::<M>).map_err(|mut problem| {
            problem.message = kept_words::refusal(french.load(Ordering::Relaxed), &problem);
            problem
        })
    };
    let since = Mark::next();
    Asked::Core(Ask {
        post: Box::new(move |client| client.post::<M>(&params)),
        then: Some(Box::new(move |told| then(read(told)).asked(since))),
    })
}

/// Stays connected until the window goes.
async fn run(mut finder: Way, mut asks: UnboundedReceiver<Asked>, news: Teller, shells: Shells) {
    let mut wait = SOON;
    // Only what is news wakes the window.
    let said = RefCell::new(None);
    let say = |away: Away| {
        if said.replace(Some(away.clone())).as_ref() != Some(&away) {
            news.tell(Change::Away(away).into());
        }
    };
    // What a page asks meanwhile waits for the core that is being found.
    let mut early = Vec::new();
    // Which machine this window is of. A phone may have had the link of another one before it was closed.
    let mut place = String::new();
    #[cfg(target_os = "android")]
    if finder.leads().is_empty() {
        place = crate::browser::kept(far::CORE).unwrap_or_default();
    }
    loop {
        let found = tokio::select! {
            found = finder.find(&say) => found,
            () = gather(&mut asks, &mut early) => return,
        };
        match found {
            Ok((client, welcome, events)) => {
                said.take();
                goes(&mut place, welcome.core.core_id.clone(), &mut early, &news);
                news.tell(News::Connected(Box::new(welcome.core), welcome.principal));
                let asked = (&mut early, &mut asks);
                if talk(&client, events, asked, &news, &shells, &mut finder).await.is_none() {
                    return;
                }
                news.tell(Change::Lost.into());
                tokio::select! {
                    () = gather(&mut asks, &mut early) => return,
                    () = sleep(SOON) => wait = SOON,
                }
            }
            Err(away) => {
                early.drain(..).for_each(|ask| ask.refuse(&news));
                if matches!(away, Away::Failed(_) | Away::Refused) {
                    wait = wait.max(FAILS);
                }
                let late = match away {
                    Away::Failed(_) | Away::Refused => FAILS_LATE,
                    Away::Off if !finder.leads().is_empty() => OFF_LATE,
                    _ => LATE,
                };
                say(away);
                let restarts = tokio::select! {
                    restarts = until_restart(&mut asks, &news) => Some(restarts),
                    () = sleep(wait) => None,
                    () = is_back() => {
                        // Something changed: what failed before says nothing of now.
                        wait = SOON;
                        None
                    }
                };
                match restarts {
                    Some(true) => {
                        say(if finder.leads().is_empty() && vault::OWN.is_none() {
                            Away::Starting
                        } else {
                            Away::Looking
                        });
                        finder.kill().await;
                        wait = SOON;
                    }
                    Some(false) => return,
                    None => wait = (wait * 2).min(late),
                }
            }
        }
    }
}

/// Refuses what was asked of the machine before, once a link brought this device to another one: that one is told
/// nothing of it.
fn goes(place: &mut String, now: String, early: &mut Vec<Ask>, news: &Teller) {
    let before = replace(place, now);
    if !before.is_empty() && before != *place {
        early.drain(..).for_each(|ask| ask.refuse(news));
    }
}

/// Keeps what is asked, until the window goes. There is no core to end yet.
async fn gather(asks: &mut UnboundedReceiver<Asked>, early: &mut Vec<Ask>) {
    while let Some(asked) = asks.recv().await {
        if let Asked::Core(ask) = asked {
            early.push(ask);
        }
    }
}

/// Refuses what is asked while there is no core until a person asks for another one, or `false` when the window goes.
async fn until_restart(asks: &mut UnboundedReceiver<Asked>, news: &Teller) -> bool {
    loop {
        match asks.recv().await {
            Some(Asked::Core(ask)) => ask.refuse(news),
            Some(Asked::Restart) => return true,
            None => return false,
        }
    }
}

/// Until the connection ends, or `None` when the window does. What did not leave stays in `early`.
async fn talk(
    client: &Client,
    mut events: Events,
    (early, asks): (&mut Vec<Ask>, &mut UnboundedReceiver<Asked>),
    news: &Teller,
    shells: &Shells,
    finder: &mut Way,
) -> Option<()> {
    let mut waiting: HashMap<u64, Then> = HashMap::new();
    *early = take(early).into_iter().filter_map(|ask| ask.post(client, &mut waiting, news)).collect();
    let (mut looks, mut silent) = (Instant::now() + SILENT, false);
    let mut cut = pin!(far::is_cut(client.clone()));
    loop {
        tokio::select! {
            () = sleep_until(looks), if !waiting.is_empty() => {
                let well = finder.is_well().await;
                if well == silent {
                    silent = !well;
                    news.tell(Change::Away(if well { Away::Looking } else { finder.is_silent() }).into());
                }
                looks = Instant::now() + SILENT;
            }
            () = &mut cut => break,
            ask = asks.recv() => {
                let ask = match ask? {
                    Asked::Core(ask) => ask,
                    Asked::Restart => {
                        finder.kill().await;
                        continue;
                    }
                };
                if waiting.is_empty() {
                    looks = Instant::now() + SILENT;
                }
                early.extend(ask.post(client, &mut waiting, news));
            }
            told = events.next() => {
                let Some(told) = told else { break };
                looks = Instant::now() + SILENT;
                if take(&mut silent) {
                    news.tell(Change::Away(Away::Looking).into());
                }
                match told.answers {
                    Some(id) => if let Some(then) = waiting.remove(&id) {
                        news.tell(then(Ok(told)));
                    }
                    None => if let Some(draws) = shells.hear(&told, client) {
                        if draws {
                            (news.wake)();
                        }
                    } else if let Some(heard) = News::hear(told) {
                        news.tell(heard);
                    }
                }
            }
        }
    }
    for then in waiting.into_values() {
        news.tell(then(Err(away())));
    }
    Some(())
}

/// What stands beside a refusal that is the end of the connection. Its words are in the language of the window.
const CUT: &str = "cut";
/// The same for what never left, as there was no connection.
const UNASKED: &str = "unasked";

pub fn away() -> Problem {
    let message = "The connection to Boite is closed.".into();
    Problem { code: code::UNAVAILABLE, message, data: Some(CUT.into()) }
}

fn unasked() -> Problem {
    Problem { data: Some(UNASKED.into()), ..away() }
}

/// Whether there is no answer for want of a connection: the core may have done what it was asked.
pub fn is_cut(problem: &Problem) -> bool {
    problem.data.as_ref().is_some_and(|data| data == CUT || data == UNASKED)
}

/// Whether the core was never asked.
pub fn is_unasked(problem: &Problem) -> bool {
    problem.data.as_ref().is_some_and(|data| data == UNASKED)
}

/// Where the core of this folder listens.
#[cfg(not(afar))]
pub fn address(folder: &Path) -> Result<String, Problem> {
    Record::read(folder).map(|record| record.address()).ok_or_else(away)
}

/// The one that served this page.
#[cfg(afar)]
pub fn address(_: &Path) -> Result<String, Problem> {
    Some(crate::browser::host()).filter(|host| !host.is_empty()).ok_or_else(away)
}

/// The same as the beginning of an address: a page is served by its core over HTTPS too.
pub fn origin(folder: &Path) -> Result<String, Problem> {
    #[cfg(not(afar))]
    return address(folder).map(|address| format!("http://{address}"));
    #[cfg(afar)]
    return address(folder).map(|_| crate::browser::origin());
}

/// The data folder of the core, as the command line finds it.
pub fn folder() -> Result<PathBuf> {
    client::folder::data(None, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a person clicked as the connection ended was refused, though it had never left.
    #[test]
    fn what_never_left_waits_for_the_next_connection() {
        let (tell, heard) = channel();
        let news = Teller { tell, wake: Arc::new(|| {}) };
        let mut waiting = HashMap::new();
        let ask = Ask { post: Box::new(|_| Err(away())), then: Some(Box::new(|_| News::Done)) };
        let ended = Problem { data: None, ..away() };
        let ask = ask.sent(Err(ended), &mut waiting, &news).expect("it is given back");
        assert!(waiting.is_empty() && heard.try_recv().is_err(), "nobody is told");
        assert!(ask.sent(Ok(7), &mut waiting, &news).is_none() && waiting.contains_key(&7));
        let strange = Ask { post: Box::new(|_| Err(away())), then: waiting.remove(&7) };
        let problem = Problem { code: code::INTERNAL, ..away() };
        assert!(strange.sent(Err(problem), &mut waiting, &news).is_none());
        assert!(matches!(heard.try_recv(), Ok(News::Done)), "that one would fail again");
    }

    /// A message written for a machine that was away went to the one of the link that was opened next.
    #[test]
    fn what_was_asked_of_a_machine_is_not_asked_of_the_next_one() {
        let (tell, heard) = channel();
        let news = Teller { tell, wake: Arc::new(|| {}) };
        let asks = || vec![Ask { post: Box::new(|_| Err(away())), then: Some(Box::new(|_| News::Done)) }];
        let (mut place, mut early) = (String::new(), asks());
        for (now, stays) in [("first", true), ("first", true), ("second", false)] {
            goes(&mut place, now.into(), &mut early, &news);
            assert_eq!((early.len(), heard.try_recv().is_err()), (usize::from(stays), stays), "{now}");
        }
        assert_eq!(place, "second");
    }
}
