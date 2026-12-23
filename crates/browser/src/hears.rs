//! What the events of a tab say of its page.

use crate::{
    Told,
    kit::Remote,
    program::Identity,
    tab::{Page, Tab},
    wire::{Event, Session},
};
use anyhow::Result;
use api::{Time, browser::Complaint};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedReceiver;

/// What is asked of a server.
#[derive(Default, Deserialize)]
struct Wanted {
    url: String,
}

/// The most letters kept of a complaint.
const COMPLAINT: usize = 1000;

impl Tab {
    /// Changes what is known of the page, and says so when its title, its address or its health is another.
    pub(crate) fn change(self: &Arc<Self>, change: impl FnOnce(&mut Page) -> bool) {
        let mut shown = false;
        self.page.send_modify(|page| {
            let before = page.health();
            shown = change(page) || before != page.health();
        });
        if shown {
            self.told.send(Told::Changed(self.clone())).ok();
        }
    }

    pub(crate) async fn follow(self: Arc<Self>, mut events: UnboundedReceiver<Event>) {
        while let Some(event) = events.recv().await {
            if let Err(error) = self.hear(&event) {
                eprintln!("a page said something else: {error:#}");
            }
        }
    }

    /// Learns each title of the page from the page: the browser says one only when the tab goes elsewhere.
    pub(crate) async fn titles(self: Arc<Self>) {
        let (mut page, mut document) = (self.page.subscribe(), 0);
        loop {
            let next = |page: &Page| page.lost.is_some() || (page.document != document && page.ready);
            document = match page.wait_for(next).await {
                Ok(page) if page.lost.is_none() => page.document,
                _ => return,
            };
            let (main, mut known) = (self.main(), String::new());
            loop {
                let asked = [known.into()];
                tokio::select! {
                    title = main.once::<String>("titled", &asked) => match title {
                        Ok(title) => known = title,
                        // It has no script, as a file has none, or it is gone.
                        Err(_) => break,
                    },
                    _ = page.wait_for(|page| page.lost.is_some() || page.document != document) => break,
                }
                self.change(|page| std::mem::replace(&mut page.title, known.clone()) != known);
            }
        }
    }

    fn hear(self: &Arc<Self>, event: &Event) -> Result<()> {
        match event.name.as_str() {
            "Page.frameStartedLoading" if self.is_page(event)? => self.change(|page| {
                page.starting = true;
                false
            }),
            "Page.frameStoppedLoading" if self.is_page(event)? => self.change(|page| {
                (page.starting, page.ready, page.loaded) = (false, true, true);
                false
            }),
            "Page.frameNavigated" => self.navigated(event)?,
            "Page.domContentEventFired" => self.change(|page| {
                (page.ready, page.starting) = (true, false);
                false
            }),
            "Page.loadEventFired" => self.change(|page| {
                (page.ready, page.loaded) = (true, true);
                false
            }),
            "Page.navigatedWithinDocument" if self.is_page(event)? => {
                #[derive(Deserialize)]
                struct Moved {
                    url: String,
                }
                let Moved { url } = event.read()?;
                self.change(|page| {
                    page.moves += 1;
                    std::mem::replace(&mut page.url, url.clone()) != url
                });
            }
            "Page.frameAttached" => drop(self.inner.lock().insert(frame(event)?)),
            "Page.frameDetached" => {
                #[derive(Deserialize)]
                struct Left {
                    #[serde(default)]
                    reason: String,
                }
                // One whose page is of another process now goes on there.
                if event.read::<Left>()?.reason != "swap" {
                    self.drop_frame(Some(&frame(event)?));
                }
            }
            "Page.javascriptDialogOpening" => self.answer(event)?,
            "Target.attachedToTarget" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Attached {
                    session_id: String,
                    target_info: Value,
                }
                let Attached { session_id, target_info } = event.read()?;
                let (session, events) = self.root.sibling(&session_id);
                if let Some(identity) = &*self.identity.lock() {
                    say(&session, identity);
                }
                prepare(&session);
                self.apart.lock().insert(target_info["targetId"].as_str().unwrap_or_default().into(), session);
                tokio::spawn(self.clone().follow(events));
            }
            "Target.detachedFromTarget" => {
                // It is gone, or its page is of this site now and is read with it.
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Detached {
                    session_id: String,
                }
                let Detached { session_id } = event.read()?;
                self.apart.lock().retain(|_, session| session.id != session_id);
            }
            "Log.entryAdded" | "Runtime.consoleAPICalled" | "Runtime.exceptionThrown" => {
                let complaint = complained(event)?;
                self.page.send_modify(|page| page.complain(complaint));
            }
            "Fetch.requestPaused" => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Paused {
                    request_id: String,
                    request: Wanted,
                }
                let Paused { request_id, request } = event.read()?;
                if self.is_page(event)? {
                    self.leaves_for(request.url, Some(request_id));
                } else {
                    self.goes_on(&request_id);
                }
            }
            name if name.starts_with("Network.") => {
                let mut read = Ok(());
                self.change(|page| {
                    read = page.hear_call(event);
                    false
                });
                read?;
                if self.is_hosted && name == "Network.requestWillBeSent" {
                    #[derive(Default, Deserialize)]
                    #[serde(rename_all = "camelCase", default)]
                    struct Sent {
                        r#type: String,
                        frame_id: String,
                        request: Wanted,
                    }
                    let Sent { r#type: kind, frame_id, request } = event.read()?;
                    if kind == "Document" && frame_id == self.main().id {
                        self.leaves_for(request.url, None);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether a frame is this page or one in it.
    pub(crate) fn has(&self, frame: &str) -> bool {
        self.main().id == frame || self.inner.lock().contains(frame)
    }

    /// Whether an event is of the page, not of a frame in it.
    fn is_page(&self, event: &Event) -> Result<bool> {
        Ok(frame(event)? == self.main().id)
    }

    fn navigated(self: &Arc<Self>, event: &Event) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Navigated {
            frame: Shown,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Shown {
            id: String,
            parent_id: Option<String>,
            url: String,
            #[serde(default)]
            url_fragment: String,
            unreachable_url: Option<String>,
            #[serde(default)]
            security_origin: String,
        }
        let Navigated { frame } = event.read()?;
        if frame.parent_id.is_some() {
            return Ok(());
        }
        self.drop_frame(None);
        let url = frame.unreachable_url.unwrap_or(frame.url) + &frame.url_fragment;
        self.turns_to(url.clone(), None);
        self.change(|page| {
            page.document += 1;
            (page.starting, page.ready, page.loaded) = (false, false, false);
            page.failed_scripts = 0;
            page.http_error = page.calls.refusal(&url);
            page.url = url;
            page.asks = None;
            true
        });
        if self.is_hosted {
            // One that comes back from history has the number it had there.
            self.frames.lock()[0].id = frame.id;
            return Ok(());
        }
        let document = self.page().document;
        tokio::spawn(self.clone().hear_passkeys(document, frame.security_origin));
        Ok(())
    }
}

/// The frame that an event is of.
fn frame(event: &Event) -> Result<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Of {
        frame_id: String,
    }
    Ok(event.read::<Of>()?.frame_id)
}

/// What a page complains of: an entry of its log, a line of its console, or what one of its scripts threw.
fn complained(event: &Event) -> Result<Complaint> {
    #[derive(Deserialize)]
    struct Added {
        entry: Entry,
    }
    #[derive(Deserialize)]
    struct Entry {
        source: String,
        level: String,
        text: String,
        url: Option<String>,
    }
    #[derive(Deserialize)]
    struct Called {
        r#type: String,
        args: Vec<Remote>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Thrown {
        exception_details: Value,
    }
    let (kind, level, text, url) = match event.name.as_str() {
        "Log.entryAdded" => {
            let Added { entry } = event.read()?;
            let kind = if entry.source == "network" { "network" } else { "console" };
            (kind, entry.level, entry.text, entry.url)
        }
        "Runtime.consoleAPICalled" => {
            let Called { r#type: level, args } = event.read()?;
            let said = |arg: Remote| match arg.value() {
                Value::String(text) => text,
                other => other.to_string(),
            };
            ("console", level, args.into_iter().map(said).collect::<Vec<_>>().join(" "), None)
        }
        _ => {
            let Thrown { exception_details: said } = event.read()?;
            let text = said["exception"]["description"].as_str().or(said["text"].as_str()).unwrap_or_default();
            ("exception", "error".into(), text.into(), said["url"].as_str().map(Into::into))
        }
    };
    Ok(complaint(kind, &level, &text, url))
}

pub fn complaint(kind: &str, level: &str, text: &str, url: Option<String>) -> Complaint {
    let text = text.chars().take(COMPLAINT).collect();
    Complaint { at: Time::now(), kind: kind.into(), level: level.into(), text, url }
}

/// Has a document say what it asks its servers for and which frames have a process of their own, then lets it go on:
/// its first script finds everything in place.
pub fn prepare(session: &Session) {
    // What it keeps of the answers, for whoever reads one again.
    let kept = json!({ "maxTotalBufferSize": 8 << 20, "maxResourceBufferSize": 2 << 20, "maxPostDataSize": 64 << 10 });
    drop(session.send("Network.enable", kept));
    let frames = json!([{ "type": "iframe" }]);
    let attach = json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true, "filter": frames });
    drop(session.send("Target.setAutoAttach", attach));
    drop(session.send("Runtime.runIfWaitingForDebugger", json!({})));
}

pub fn say(session: &Session, Identity { user_agent, metadata }: &Identity) {
    let mut identity = json!({ "userAgent": user_agent });
    if !metadata.is_null() {
        identity["userAgentMetadata"] = metadata.clone();
    }
    drop(session.send("Emulation.setUserAgentOverride", identity));
}
