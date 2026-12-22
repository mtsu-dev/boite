//! A tab: what its page is doing, as its events say, and what waits for it.

use crate::{
    Told,
    chrome::Identity,
    hears::{prepare, say},
    kit::{Evaluated, Frame},
    net::Calls,
    snapshot::Seen,
    wire::Session,
};
use anyhow::{Context, Result, anyhow, bail};
use api::{
    Time,
    browser::{Complaint, Decision, Dialog, Health, Sizing},
};
use parking_lot::Mutex;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, atomic::AtomicU32},
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc::UnboundedSender, watch},
    time::{timeout, timeout_at},
};

/// How long an answer takes to begin at most. A page that has not loaded by then is acted in as it is.
const LOADS_WITHIN: Duration = Duration::from_secs(20);
/// What a page complained of last, for whoever asks.
const COMPLAINTS: usize = 100;

pub struct Tab {
    /// Its number in the browser, which is also that of the frame it shows.
    pub id: String,
    pub(crate) session: Session,
    pub(crate) root: Session,
    pub(crate) page: watch::Sender<Page>,
    /// The page, then each frame of another site that was read.
    pub(crate) frames: Mutex<Vec<Frame>>,
    /// The frames that have a process of their own.
    pub(crate) apart: Mutex<HashMap<String, Session>>,
    pub(crate) identity: Mutex<Option<Identity>>,
    /// How the questions of the page are answered.
    pub(crate) answers: Mutex<(Decision, Option<String>)>,
    pub(crate) seen: Mutex<Option<Seen>>,
    /// The size somebody last fitted the page to, for when the agent gives it back.
    fitted: Mutex<Option<(u32, u32)>>,
    pub(crate) watchers: AtomicU32,
    /// When a person last acted in the page, and where they hold the button of their mouse.
    pub(crate) driven: watch::Sender<Option<tokio::time::Instant>>,
    pub(crate) held: Mutex<Option<(f64, f64)>>,
    /// When somebody last needed the page, and whether it sleeps since. Nobody woke a new one.
    pub(crate) uses: watch::Sender<tokio::time::Instant>,
    pub(crate) asleep: tokio::sync::Mutex<bool>,
    /// The frames in the page: a download names the one it began in.
    pub(crate) inner: Mutex<HashSet<String>>,
    pub(crate) told: UnboundedSender<Told>,
}

/// What a page is doing.
#[derive(Default)]
pub struct Page {
    pub url: String,
    pub title: String,
    /// Counts the documents it had.
    pub document: u64,
    /// And the times it went elsewhere in the same one.
    pub moves: u64,
    /// On its way to another document.
    pub starting: bool,
    pub ready: bool,
    pub loaded: bool,
    pub calls: Calls,
    pub http_error: Option<u16>,
    pub failed_scripts: u32,
    pub complaints: VecDeque<Complaint>,
    pub dialogs: Vec<Dialog>,
    pub sizing: Sizing,
    /// Why nothing can be done in it any more.
    pub lost: Option<String>,
}

impl Page {
    pub fn health(&self) -> Health {
        Health {
            loading: self.starting || !self.loaded,
            http_error: self.http_error,
            failed_scripts: self.failed_scripts,
        }
    }

    pub(crate) fn complain(&mut self, kind: &str, level: &str, text: String, url: Option<String>) {
        if self.complaints.len() == COMPLAINTS {
            self.complaints.pop_front();
        }
        let text = text.chars().take(1000).collect();
        self.complaints.push_back(Complaint { at: Time::now(), kind: kind.into(), level: level.into(), text, url });
    }
}

impl Tab {
    pub(crate) fn attach(
        root: &Session,
        session: &str,
        target: &str,
        identity: Option<&Identity>,
        told: UnboundedSender<Told>,
    ) -> Arc<Self> {
        let (session, events) = root.sibling(session);
        let main = Frame { session: session.clone(), id: target.into(), prefix: String::new(), shown_in: None };
        let tab = Arc::new(Self {
            id: target.into(),
            session,
            root: root.clone(),
            page: watch::Sender::default(),
            frames: Mutex::new(vec![main]),
            apart: Mutex::default(),
            identity: Mutex::default(),
            answers: Mutex::new((Decision::Accept, None)),
            seen: Mutex::default(),
            fitted: Mutex::default(),
            watchers: AtomicU32::default(),
            driven: watch::Sender::default(),
            held: Mutex::default(),
            uses: watch::Sender::new(tokio::time::Instant::now()),
            asleep: true.into(),
            inner: Mutex::default(),
            told,
        });
        if let Some(identity) = identity {
            tab.present(identity);
        }
        let tell = |method: &str, params: Value| drop(tab.session.send(method, params));
        tell("Page.enable", json!({}));
        tell("Log.enable", json!({}));
        prepare(&tab.session);
        tokio::spawn(tab.clone().follow(events));
        tokio::spawn(tab.clone().titles());
        tab
    }

    /// Has it say what the same browser says with a window.
    pub(crate) fn present(&self, identity: &Identity) {
        say(&self.session, identity);
        *self.identity.lock() = Some(identity.clone());
    }

    pub fn page(&self) -> watch::Ref<'_, Page> {
        self.page.borrow()
    }

    /// Whether `met` came true of the page before `end`. An error says that the page is gone.
    pub async fn until(&self, end: Instant, met: impl Fn(&Page) -> bool) -> Result<bool> {
        let mut page = self.page.subscribe();
        let seen = timeout_at(end.into(), page.wait_for(|page| page.lost.is_some() || met(page))).await;
        match seen {
            Ok(page) => page?.lost.as_ref().map_or(Ok(true), |lost| Err(anyhow!("{lost}"))),
            Err(_) => Ok(false),
        }
    }

    /// Changes when anything does that is known of the page.
    pub fn changes(&self) -> watch::Receiver<Page> {
        self.page.subscribe()
    }

    /// Sends the tab to an address. Returns whether another document comes: not for another place in the same one, nor
    /// for a file, which is downloaded.
    pub(crate) async fn leave_for(&self, url: &str) -> Result<bool> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Gone {
            loader_id: Option<String>,
            error_text: Option<String>,
        }
        let asked = self.session.ask::<Gone>("Page.navigate", json!({ "url": url }));
        let Ok(gone) = timeout(LOADS_WITHIN, asked).await else { return Ok(false) };
        match gone? {
            Gone { error_text: Some(error), .. } if error != "net::ERR_ABORTED" => bail!("{url} did not open: {error}"),
            Gone { loader_id, error_text } => Ok(loader_id.is_some() && error_text.is_none()),
        }
    }

    /// Shows an address, and returns once its document is there.
    pub async fn go(&self, url: &str) -> Result<()> {
        let (before, first) = (self.page().document, self.is_nowhere());
        // Its events come once it answered: of a page that left before, nobody hears that it is there.
        if first {
            self.session.order("Page.enable", json!({})).await?;
        }
        if self.leave_for(url).await? {
            self.until(Instant::now() + LOADS_WITHIN, |page| page.document > before && page.ready).await?;
            // So that nothing goes back to where no page was.
            if first {
                self.session.insist("Page.resetNavigationHistory", json!({})).await?;
            }
        }
        Ok(())
    }

    /// Whether it had no page yet.
    pub fn is_nowhere(&self) -> bool {
        matches!(self.page().url.as_str(), "" | "about:blank")
    }

    /// Runs a script as one of the page's own.
    pub async fn evaluate<T: DeserializeOwned>(&self, expression: &str) -> Result<T> {
        let asked = json!({
            "expression": expression, "awaitPromise": true, "returnByValue": true, "userGesture": true,
        });
        let answer: Evaluated = self.session.ask("Runtime.evaluate", asked).await?;
        serde_json::from_value(answer.read()?.value()).context("the script gave something else")
    }

    /// Has the page measure as much as this, or as its window, by the will of somebody.
    pub(crate) async fn resize(&self, size: Option<(u32, u32)>, sizing: Sizing) -> Result<()> {
        if sizing == Sizing::Fit {
            *self.fitted.lock() = size;
        }
        self.page.send_modify(|page| page.sizing = sizing);
        match size {
            Some((width, height)) => {
                let size = json!({ "width": width, "height": height, "deviceScaleFactor": 0, "mobile": false });
                self.session.order("Emulation.setDeviceMetricsOverride", size).await
            }
            None => self.session.order("Emulation.clearDeviceMetricsOverride", json!({})).await,
        }
    }

    /// The agent has no use for a size any more: the panels that show the page choose again.
    pub(crate) async fn give_back(&self) -> Result<()> {
        let fitted = *self.fitted.lock();
        self.resize(fitted, Sizing::Free).await
    }

    /// The document of another site that an element of `frame` shows.
    pub(crate) async fn shown_by(&self, frame: &Frame, target: &str) -> Result<Frame> {
        let element = frame.element(target).await?;
        let node: Value = frame.session.ask("DOM.describeNode", json!({ "objectId": element })).await?;
        let id = node["node"]["frameId"].as_str().context("it shows no document")?;
        let session = self.apart.lock().get(id).unwrap_or(&frame.session).clone();
        let mut frames = self.frames.lock();
        if let Some(known) = frames.iter().find(|known| known.id == id && known.session.is(&session)) {
            return Ok(known.clone());
        }
        // Numbers are never used again, so that a ref of a frame that is gone is not taken for another.
        let number =
            frames.iter().filter_map(|frame| frame.prefix.get(1..)?.parse::<u32>().ok()).max().unwrap_or(0) + 1;
        let shown_in = Some((frame.prefix.clone(), target.into()));
        let shown = Frame { session, id: id.into(), prefix: format!("f{number}"), shown_in };
        frames.push(shown.clone());
        Ok(shown)
    }

    pub async fn close(&self) {
        let _ = self.root.order("Target.closeTarget", json!({ "targetId": self.id })).await;
    }

    pub(crate) fn lost(&self, why: &str) {
        self.session.forget();
        self.page.send_if_modified(|page| {
            let first = page.lost.is_none();
            page.lost.get_or_insert_with(|| why.into());
            first
        });
    }

    pub(crate) fn is_at(self: &Arc<Self>, url: &str, title: &str) {
        self.change(|page| {
            let moved = page.url != url || page.title != title;
            (page.url, page.title) = (url.into(), title.into());
            moved
        });
    }
}
