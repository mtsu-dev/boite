//! What the events of a tab say of its page.

use crate::{
    Told,
    kit::Remote,
    masks::bare,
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
const COMPLAINT: usize = 2000;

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
            // The first one is none that is known: a page without a title says so, and is not named by its address.
            let (main, mut asked) = (self.main(), [Value::Null]);
            loop {
                let title = tokio::select! {
                    title = main.once::<String>("titled", &asked) => title,
                    _ = page.wait_for(|page| page.lost.is_some() || page.document != document) => break,
                };
                // It has no script, as a file has none, or it is gone.
                let Ok(title) = title else { break };
                self.is_titled(document, &title);
                asked = [title.into()];
            }
        }
    }

    fn is_titled(self: &Arc<Self>, document: u64, title: &str) {
        self.change(|page| {
            if page.document != document {
                return false;
            }
            page.titled = Some(document);
            std::mem::replace(&mut page.title, title.into()) != title
        });
    }

    /// Asks a view of the app for its title: the app only says those that change later.
    pub(crate) fn read_title(self: &Arc<Self>) {
        let tab = self.clone();
        host::task::spawn(async move {
            let (document, is_ready) = {
                let page = tab.page();
                (page.document, page.ready)
            };
            let title: Result<String> = tab.main().call("get", &[json!("title")]).await;
            // One that is still read may have a title further down.
            let title = title.into_iter().filter(|title| is_ready || !title.is_empty());
            title.for_each(|title| tab.is_titled(document, &title));
        });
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
            "Page.domContentEventFired" => {
                self.change(|page| {
                    (page.ready, page.starting) = (true, false);
                    false
                });
                if self.is_hosted {
                    self.read_title();
                }
            }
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
                    (page.moves, page.next) = (page.moves + 1, None);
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
            "Page.windowOpen" => {
                #[derive(Deserialize)]
                struct Opens {
                    url: String,
                }
                *self.opens.lock() = Some(event.read::<Opens>()?.url);
            }
            "Target.attachedToTarget" => self.joined(event)?,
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
            "Runtime.consoleAPICalled" | "Runtime.exceptionThrown" => {
                let complaint = complained(event)?;
                self.page.send_modify(|page| page.complain(complaint));
            }
            "Fetch.requestPaused" => self.paused(event)?,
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

    /// A frame of another site or a worker of the page, each with a session of its own.
    fn joined(self: &Arc<Self>, event: &Event) -> Result<()> {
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
        // Chrome holds the workers of a page as it does its frames. Theirs only need to go on.
        if target_info["type"] == "worker" {
            drop(session.send("Runtime.runIfWaitingForDebugger", json!({})));
            return Ok(());
        }
        prepare(&session, self.page().listed);
        self.apart.lock().insert(target_info["targetId"].as_str().unwrap_or_default().into(), session);
        host::task::spawn(self.clone().follow(events));
        Ok(())
    }

    /// A document that is held until it is known who would hear the console of it.
    fn paused(self: &Arc<Self>, event: &Event) -> Result<()> {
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
        Ok(())
    }

    /// Begins or ends the list of what the page asks its servers for.
    pub(crate) fn list_calls(&self, is_listed: bool) {
        self.page.send_modify(|page| {
            page.listed = is_listed;
            if is_listed {
                page.calls.forget();
            }
        });
        keep_answers(&self.session, is_listed);
        self.apart.lock().values().for_each(|session| keep_answers(session, is_listed));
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
            if let Some(title) = page.next.take() {
                page.title = title;
            }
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
        host::task::spawn(self.clone().hear_passkeys(document, frame.security_origin));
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

/// What a page complains of: a line of its console, or what one of its scripts threw.
fn complained(event: &Event) -> Result<Complaint> {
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
            ("exception", "error".into(), text.into(), said["url"].as_str().map(bare))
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
pub fn prepare(session: &Session, is_listed: bool) {
    keep_answers(session, is_listed);
    let frames = json!([{ "type": "iframe" }, { "type": "worker" }]);
    let attach = json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true, "filter": frames });
    drop(session.send("Target.setAutoAttach", attach));
    drop(session.send("Runtime.runIfWaitingForDebugger", json!({})));
}

/// Has a document keep what its servers answer while somebody lists its calls, and nothing before.
fn keep_answers(session: &Session, is_listed: bool) {
    let (all, one) = if is_listed { (20 << 20, 4 << 20) } else { (0, 0) };
    let kept = json!({ "maxTotalBufferSize": all, "maxResourceBufferSize": one, "maxPostDataSize": 64 << 10 });
    drop(session.send("Network.enable", kept));
}

pub fn say(session: &Session, Identity { user_agent, metadata }: &Identity) {
    let mut identity = json!({ "userAgent": user_agent });
    if !metadata.is_null() {
        identity["userAgentMetadata"] = metadata.clone();
    }
    drop(session.send("Emulation.setUserAgentOverride", identity));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Wire;
    use std::time::Duration;
    use tokio::{sync::mpsc::unbounded_channel, time::timeout};

    /// Chrome names it each time it goes to another address, and may have yet to hear of its title.
    #[tokio::test]
    async fn a_page_is_called_what_it_said_last_until_it_is_another() {
        let (orders, _ordered) = unbounded_channel();
        let (root, _events) = Wire::new(orders).session("");
        let tab = Tab::attach(&root, "view", "tab", None, None, unbounded_channel().0);
        let (one, two) = ("https://a.example/1", "https://a.example/2");
        tab.is_named(one, "One");
        assert_eq!(tab.page().title, "One");
        tab.is_titled(0, "Two");
        for url in [one, two] {
            tab.is_named(url, "One");
            assert_eq!((tab.page().url.as_str(), tab.page().title.as_str()), (url, "Two"));
        }
        let mut page = tab.page.subscribe();
        let mut goes = async |method: &str, params: Value, met: fn(&Page) -> bool| {
            root.hear(&json!({ "method": method, "sessionId": "view", "params": params }).to_string());
            timeout(Duration::from_secs(5), page.wait_for(met)).await.unwrap().unwrap().title.clone()
        };
        let within = json!({ "frameId": "tab", "url": two });
        assert_eq!(goes("Page.navigatedWithinDocument", within, |page| page.moves == 1).await, "Two");
        tab.is_named("https://a.example/3", "a.example/3");
        let other = json!({ "frame": { "id": "tab", "url": "https://a.example/3" } });
        assert_eq!(goes("Page.frameNavigated", other, |page| page.document == 1).await, "a.example/3");
        tab.is_named("https://a.example/3", "Three");
        assert_eq!(tab.page().title, "Three");
    }
}
