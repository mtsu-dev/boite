//! A tab: what its page is doing, as its events say, and what waits for it.

use crate::{
    Told,
    console::{Shows, holds_documents},
    dialogs::Answers,
    hears::{prepare, say},
    kit::{Frame, given},
    masks::is_address,
    net::Calls,
    passkeys::{Asks, hold},
    program::Identity,
    snapshot::Seen,
    wire::Session,
};
use anyhow::{Context, Result, anyhow};
use api::{
    Time,
    browser::{ColorScheme, Complaint, Dialog, Health, Sizing},
};
use parking_lot::Mutex;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Instant,
};
use tokio::{
    sync::{
        mpsc::{UnboundedSender, unbounded_channel},
        watch,
    },
    time::timeout_at,
};

/// What a page complained of last, for whoever asks.
const COMPLAINTS: usize = 200;
const PAST: usize = 100;

pub struct Tab {
    /// Its number in the browser.
    pub id: String,
    /// Whether the desktop app shows it, in a view of its own.
    pub is_hosted: bool,
    pub(crate) session: Session,
    pub(crate) root: Session,
    pub(crate) page: watch::Sender<Page>,
    /// The page, then each frame of another site that was read.
    pub(crate) frames: Mutex<Vec<Frame>>,
    /// How many there ever were. A number is never given twice, so that a ref of one that left is taken for no other.
    framed: AtomicU32,
    /// The frames that have a process of their own.
    pub(crate) apart: Mutex<HashMap<String, Session>>,
    pub(crate) identity: Mutex<Option<Identity>>,
    /// Where the window that its page opens now leads.
    pub(crate) opens: Mutex<Option<String>>,
    /// How the questions of the page are answered.
    pub(crate) answers: Mutex<Answers>,
    pub(crate) seen: Mutex<Seen>,
    /// The size somebody last fitted the page to, for when the agent gives it back.
    pub(crate) fitted: Mutex<Option<(u32, u32)>>,
    pub(crate) watchers: AtomicU32,
    /// When a person last acted in the page.
    pub(crate) driven: watch::Sender<Option<tokio::time::Instant>>,
    /// When a person last scrolled the page.
    pub(crate) scrolled: Mutex<Option<tokio::time::Instant>>,
    /// Where an action left the pointer.
    pub(crate) pointer: Mutex<Option<(f64, f64)>>,
    /// When somebody last needed the page, and whether it sleeps since. Nobody woke a new one.
    pub(crate) uses: watch::Sender<tokio::time::Instant>,
    pub(crate) asleep: tokio::sync::Mutex<bool>,
    /// The frames in the page: a download names the one it began in.
    pub(crate) inner: Mutex<HashSet<String>>,
    /// The page it shows, for whether its console is listened to.
    pub(crate) console: UnboundedSender<Shows>,
    /// What gives the channel of the script that holds its passkeys, and whose turn it is to set who answers them.
    pub(crate) key: String,
    pub(crate) passkeys: tokio::sync::Mutex<()>,
    pub(crate) told: UnboundedSender<Told>,
}

/// What a page is doing.
#[derive(Default)]
pub struct Page {
    pub url: String,
    pub title: String,
    /// Counts the documents it had.
    pub document: u64,
    /// The one that said its title by itself.
    pub(crate) titled: Option<u64>,
    /// What Chrome calls the next one, should it be on its way to one.
    pub(crate) next: Option<String>,
    /// And the times it went elsewhere in the same one.
    pub moves: u64,
    /// And the times that whoever watches was to be shown it again.
    pub shown: u64,
    /// On its way to another document.
    pub starting: bool,
    pub ready: bool,
    pub loaded: bool,
    pub calls: Calls,
    pub http_error: Option<u16>,
    pub failed_scripts: u32,
    pub complaints: VecDeque<Complaint>,
    /// How many complaints were let go for later ones.
    pub dropped: u32,
    /// What was done in it last.
    pub past: VecDeque<Past>,
    /// Whether somebody asked what it asks its servers for.
    pub listed: bool,
    /// The last questions that an action raised, and how many there ever were.
    pub dialogs: VecDeque<Dialog>,
    pub dialogs_raised: usize,
    pub sizing: Sizing,
    /// The size it was told to have, else that of its window.
    pub size: Option<(u32, u32)>,
    pub colors: ColorScheme,
    /// The passkey it waits for.
    pub asks: Option<Asks>,
    /// Its process died. It loads again once somebody needs it.
    pub crashed: bool,
    /// Why nothing can be done in it any more.
    pub lost: Option<String>,
}

/// Something that was done in a tab: not what was typed or run, which can be a password.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Past {
    pub at: Time,
    pub action: String,
    pub ok: bool,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Page {
    /// Where it is: the document, and how often that went elsewhere by itself.
    pub const fn place(&self) -> (u64, u64) {
        (self.document, self.moves)
    }

    /// Says whether that is news.
    fn is_at(&mut self, url: &str, title: String, is_hosted: bool) -> bool {
        // Nobody else says that a view of the app is at another place of the same document.
        self.moves += u64::from(is_hosted && self.url != url);
        let moved = self.url != url || self.title != title;
        (self.url, self.title) = (url.into(), title);
        moved
    }

    pub fn health(&self) -> Health {
        Health {
            loading: self.starting || !self.loaded,
            http_error: self.http_error,
            failed_scripts: self.failed_scripts,
        }
    }

    pub(crate) fn complain(&mut self, complaint: Complaint) {
        if self.complaints.len() == COMPLAINTS {
            self.complaints.pop_front();
            self.dropped += 1;
        }
        self.complaints.push_back(complaint);
    }
}

impl Tab {
    /// The tab of a session. `frame` is that of its page in a view of the desktop app: in a browser of ours it has the
    /// number of the tab.
    pub(crate) fn attach(
        root: &Session,
        session: &str,
        target: &str,
        frame: Option<String>,
        identity: Option<&Identity>,
        told: UnboundedSender<Told>,
    ) -> Arc<Self> {
        let (session, events) = root.sibling(session);
        let is_hosted = frame.is_some();
        let id = frame.unwrap_or_else(|| target.into());
        let page = watch::Sender::default();
        let main = Frame { session: session.clone(), id, number: 0, shown_in: None, page: page.subscribe() };
        let (console, shown) = unbounded_channel();
        let tab = Arc::new(Self {
            id: target.into(),
            is_hosted,
            session,
            root: root.clone(),
            page,
            frames: Mutex::new(vec![main]),
            framed: AtomicU32::default(),
            apart: Mutex::default(),
            identity: Mutex::default(),
            opens: Mutex::default(),
            answers: Mutex::default(),
            seen: Mutex::default(),
            fitted: Mutex::default(),
            watchers: AtomicU32::default(),
            driven: watch::Sender::default(),
            scrolled: Mutex::default(),
            pointer: Mutex::default(),
            uses: watch::Sender::new(tokio::time::Instant::now()),
            asleep: (!is_hosted).into(),
            inner: Mutex::default(),
            console,
            key: String::from_utf8_lossy(&api::random::<40>("")).into(),
            passkeys: tokio::sync::Mutex::default(),
            told,
        });
        if let Some(identity) = identity {
            tab.present(identity);
        }
        let tell = |method: &str, params: Value| drop(tab.session.send(method, params));
        tell("Page.enable", json!({}));
        if is_hosted {
            tell("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }));
        } else {
            holds_documents(&tab.session);
            hold(&tab.session, &tab.key);
            // The app says each title of its views.
            host::task::spawn(tab.clone().titles());
        }
        prepare(&tab.session, false);
        host::task::spawn(tab.clone().follow(events));
        host::task::spawn(tab.clone().follow_console(shown));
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

    /// Whether it had no page yet.
    pub fn is_nowhere(&self) -> bool {
        self.stands().1
    }

    /// The document that is there, and whether it is one of nowhere. Read at once: whoever holds the page and asks for
    /// it again waits for ever when somebody is to change it in between.
    pub(crate) fn stands(&self) -> (u64, bool) {
        let page = self.page();
        (page.document, matches!(page.url.as_str(), "" | "about:blank"))
    }

    /// Runs a script as one of the page's own.
    pub async fn evaluate<T: DeserializeOwned>(&self, expression: &str) -> Result<T> {
        let answer = self.given(expression).await?.unwrap_or_default();
        api::from_value(&answer).context("the script gave something else")
    }

    /// What a script gives, none for `undefined`.
    pub async fn given(&self, expression: &str) -> Result<Option<Value>> {
        let asked = json!({
            "expression": expression, "awaitPromise": true, "returnByValue": true, "userGesture": true,
        });
        Ok(given(&self.session, asked).await?.read()?.given())
    }

    /// Has the page measure as much as this, or as its window, by the will of somebody.
    pub(crate) async fn resize(&self, size: Option<(u32, u32)>, sizing: Sizing) -> Result<()> {
        if sizing == Sizing::Fit {
            *self.fitted.lock() = size;
        }
        self.page.send_modify(|page| (page.sizing, page.size) = (sizing, size));
        let (method, size) = measures(size);
        self.session.order(method, size).await
    }

    /// Has the page measure once more what somebody chose, as Chrome lost it.
    pub(crate) fn hold_size(&self) {
        let (method, size) = measures(self.page().size);
        drop(self.session.send(method, size));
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
        let number = self.framed.fetch_add(1, Ordering::Relaxed) + 1;
        let (shown_in, page) = (Some((frame.number, target.into())), self.page.subscribe());
        let shown = Frame { session, id: id.into(), number, shown_in, page };
        // The same frame, whose site is another now and so its process.
        frames.retain(|known| known.id != id);
        frames.push(shown.clone());
        Ok(shown)
    }

    /// A frame left the page, or all of them did.
    pub(crate) fn drop_frame(&self, id: Option<&str>) {
        self.frames.lock().retain(|frame| frame.number == 0 || id.is_some_and(|id| frame.id != id));
        self.apart.lock().retain(|frame, _| id.is_some_and(|id| frame != id));
        self.inner.lock().retain(|frame| id.is_some_and(|id| frame != id));
    }

    pub fn remember(&self, past: Past) {
        self.page.send_modify(|page| {
            if page.past.len() == PAST {
                page.past.pop_front();
            }
            page.past.push_back(past);
        });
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
        self.change(|page| page.is_at(url, title.into(), self.is_hosted));
    }

    /// The same, as Chrome says it. It names a document by its address until it hears its title, and can say so, or the
    /// title from before, once the page said its own.
    pub(crate) fn is_named(self: &Arc<Self>, url: &str, title: &str) {
        self.change(|page| {
            let (is_there, is_own) = (page.url == url, page.titled == Some(page.document));
            // Of a view of the app, nobody else says each title either.
            if is_own && (!self.is_hosted || is_there && is_address(title, url)) {
                page.next = (!is_there).then(|| title.into());
                return page.is_at(url, page.title.clone(), self.is_hosted);
            }
            page.is_at(url, title.into(), self.is_hosted)
        });
    }
}

/// The order that gives a page that size, or that of its window.
fn measures(size: Option<(u32, u32)>) -> (&'static str, Value) {
    match size {
        Some((width, height)) => {
            let size = json!({ "width": width, "height": height, "deviceScaleFactor": 0, "mobile": false });
            ("Emulation.setDeviceMetricsOverride", size)
        }
        None => ("Emulation.clearDeviceMetricsOverride", json!({})),
    }
}
