//! The one thread that talks to the core. The window asks through it, and it hands over what the core says as [`News`]
//! already decoded, in the order it was said.

use crate::{
    store::{Change, News},
    terminal::Shells,
};
use anyhow::{Context, Result};
use api::{Method, Problem, code};
use client::{Client, Events, Told};
use serde::Deserialize;
use std::{
    collections::HashMap,
    env, fs,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::{Instant, sleep_until},
};

/// How long to wait before looking for the core again: at first, and at most.
const SOON: Duration = Duration::from_millis(250);
const LATE: Duration = Duration::from_secs(5);

pub struct Link {
    asks: UnboundedSender<Ask>,
    pub news: Receiver<News>,
    /// What the shells print is read here, and the window looks at it when it draws.
    pub shells: Shells,
    told: Teller,
}

struct Ask {
    post: Post,
    then: Then,
}

type Post = Box<dyn FnOnce(&Client) -> Result<u64, Problem> + Send>;
type Then = Box<dyn FnOnce(Result<Told, Problem>) -> News + Send>;

/// Where a core says how to reach it.
#[derive(Deserialize)]
struct Record {
    host: String,
    port: u16,
    token: String,
}

impl Link {
    /// `wake` is called after each piece of news.
    pub fn new(folder: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let (asks, asked) = unbounded_channel();
        let (tell, news) = channel();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let told = Teller { tell, wake: Arc::new(wake) };
        let (tells, shells) = (told.clone(), Shells::default());
        let prints = shells.clone();
        let job = move || runtime.block_on(run(folder, asked, tells, prints));
        thread::Builder::new().name("link".into()).spawn(job)?;
        Ok(Self { asks, news, shells, told })
    }

    /// Asks the core for something. What `news` makes of the answer comes with the rest of the news, and a refusal is said.
    pub fn ask<M: Method<Params: Send + 'static>>(
        &self,
        params: M::Params,
        news: impl FnOnce(M::Answer) -> News + Send + 'static,
    ) {
        self.try_ask::<M>(params, |answer| News::or_refused(answer, news));
    }

    /// The same for what only the store has to know.
    pub fn keep<M: Method<Params: Send + 'static>>(
        &self,
        params: M::Params,
        change: impl FnOnce(M::Answer) -> Change + Send + 'static,
    ) {
        self.ask::<M>(params, |answer| change(answer).into());
    }

    /// The same when there is something else to do about a refusal.
    pub fn try_ask<M: Method<Params: Send + 'static>>(
        &self,
        params: M::Params,
        then: impl FnOnce(Result<M::Answer, Problem>) -> News + Send + 'static,
    ) {
        let _ = self.asks.send(Ask {
            post: Box::new(move |client| client.post::<M>(&params)),
            then: Box::new(move |told| then(told.and_then(Told::answer::<M>))),
        });
    }

    /// Does what takes a while away from the window. What it gives comes with the rest of the news.
    pub fn aside(&self, job: impl FnOnce() -> News + Send + 'static) {
        let told = self.told.clone();
        thread::spawn(move || told.tell(job()));
    }
}

#[derive(Clone)]
struct Teller {
    tell: Sender<News>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Teller {
    fn tell(&self, news: News) {
        let _ = self.tell.send(news);
        (self.wake)();
    }
}

/// Stays connected until the window goes.
async fn run(folder: PathBuf, mut asks: UnboundedReceiver<Ask>, news: Teller, shells: Shells) {
    let mut wait = SOON;
    loop {
        if let Ok((client, machine, events)) = connect(&folder).await {
            news.tell(News::Connected(machine));
            if talk(&client, events, &mut asks, &news, &shells).await.is_none() {
                return;
            }
            news.tell(Change::Lost.into());
            wait = SOON;
        }
        let again = Instant::now() + wait;
        loop {
            tokio::select! {
                ask = asks.recv() => match ask {
                    Some(ask) => news.tell((ask.then)(Err(away()))),
                    None => return,
                },
                () = sleep_until(again) => break,
            }
        }
        wait = (wait * 2).min(LATE);
    }
}

/// The connection, with the name of the machine it goes to.
async fn connect(folder: &std::path::Path) -> Result<(Client, String, Events)> {
    let record: Record = serde_json::from_slice(&fs::read(folder.join("core.json"))?)?;
    let url = format!("http://{}:{}", record.host, record.port);
    let (client, welcome, events) = Client::connect(&url, &record.token, "app").await?;
    Ok((client, welcome.core.hostname, events))
}

/// Until the connection ends, or `None` when the window does.
async fn talk(
    client: &Client,
    mut events: Events,
    asks: &mut UnboundedReceiver<Ask>,
    news: &Teller,
    shells: &Shells,
) -> Option<()> {
    let mut waiting: HashMap<u64, Then> = HashMap::new();
    loop {
        tokio::select! {
            ask = asks.recv() => {
                let ask = ask?;
                match (ask.post)(client) {
                    Ok(id) => drop(waiting.insert(id, ask.then)),
                    Err(problem) => news.tell((ask.then)(Err(problem))),
                }
            }
            told = events.next() => {
                let Some(told) = told else { break };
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

fn away() -> Problem {
    Problem { code: code::UNAVAILABLE, message: "The connection to Boite is closed.".into(), data: None }
}

/// The data folder of the core, as the command line finds it.
pub fn folder() -> Result<PathBuf> {
    if let Some(folder) = env::var_os("BOITE_DATA_DIR") {
        return Ok(folder.into());
    }
    let home = env::home_dir().context("this user has no home folder: set BOITE_DATA_DIR")?;
    Ok(match env::consts::OS {
        "windows" => {
            env::var_os("LOCALAPPDATA").map_or_else(|| home.join("AppData/Local"), PathBuf::from).join("Boite3")
        }
        "macos" => home.join("Library/Application Support/Boite3"),
        _ => env::var_os("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from).join("boite3"),
    })
}
