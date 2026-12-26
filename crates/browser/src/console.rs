//! Whether somebody listens to the console of a page. While DevTools does, Chrome describes each thing a page logs, and
//! the page can see that it happens: some sites then take the browser for a robot and turn it away. So only a page of
//! this machine or of a private network is listened to, whose author wants to read what it says.

use crate::{tab::Tab, wire::Session};
use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    net::{Ipv4Addr, Ipv6Addr},
    sync::Arc,
};
use tokio::sync::mpsc::UnboundedReceiver;

/// The page that a tab shows or is about to, and the request for it that waits until nobody listens any more.
pub(crate) struct Shows {
    pub url: String,
    pub held: Option<String>,
}

/// Has each document wait before it is asked for: one that comes from a cache is there a moment later.
pub(crate) fn holds_documents(session: &Session) {
    let documents = json!([{ "resourceType": "Document", "requestStage": "Request" }]);
    drop(session.send("Fetch.enable", json!({ "patterns": documents })));
}

impl Tab {
    pub(crate) fn turns_to(&self, url: String, held: Option<String>) {
        self.console.send(Shows { url, held }).ok();
    }

    /// Listens, or stops, each time the tab shows another page. One after the other: a page that leaves at once does so
    /// while somebody begins to listen.
    pub(crate) async fn follow_console(self: Arc<Self>, mut shown: UnboundedReceiver<Shows>) {
        let mut page = self.page.subscribe();
        let mut listening = None;
        loop {
            let Shows { url, held } = tokio::select! {
                Some(shows) = shown.recv() => shows,
                _ = page.wait_for(|page| page.lost.is_some()) => return,
            };
            if is_near(&url) {
                if listening.is_none() {
                    listening = self.listen_in().await.ok();
                }
            } else if let Some(session) = listening.take() {
                self.leave_alone(&session).await;
            }
            if let Some(held) = held {
                self.goes_on(&held);
            }
        }
    }

    /// The tab asks for another page. One of this machine is listened to once it is there: it may be a download, and
    /// then the page stays.
    pub(crate) fn leaves_for(&self, url: String, held: Option<String>) {
        match held {
            held if !is_near(&url) => self.turns_to(url, held),
            Some(held) => self.goes_on(&held),
            None => {}
        }
    }

    pub(crate) fn goes_on(&self, held: &str) {
        drop(self.session.send("Fetch.continueRequest", json!({ "requestId": held })));
    }

    /// On a session of its own, which can be left while a document waits. `Runtime.disable` has no answer until then.
    async fn listen_in(self: &Arc<Self>) -> Result<Session> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Attached {
            session_id: String,
        }
        let session = if self.is_hosted {
            self.session.clone()
        } else {
            let asked = json!({ "targetId": self.id, "flatten": true });
            let Attached { session_id } = self.root.ask("Target.attachToTarget", asked).await?;
            let (session, events) = self.root.sibling(&session_id);
            host::task::spawn(self.clone().follow(events));
            session
        };
        drop(session.send("Runtime.enable", json!({})));
        Ok(session)
    }

    async fn leave_alone(&self, session: &Session) {
        // A view of the desktop app has one session, and holds no document.
        let left: Result<Value> = if self.is_hosted {
            session.ask("Runtime.disable", json!({})).await
        } else {
            session.forget();
            self.root.ask("Target.detachFromTarget", json!({ "sessionId": session.id })).await
        };
        // What cannot be left is gone.
        drop(left);
    }
}

/// Whether an address is of a file, of this machine or of a private network.
pub(crate) fn is_near(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else { return false };
    if scheme == "file" {
        return true;
    }
    // A browser reads the one slash as the other.
    let place = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    let place = place.rsplit_once('@').map_or(place, |(_, place)| place);
    if let Some((address, _)) = place.strip_prefix('[').and_then(|place| place.split_once(']')) {
        return address.parse().is_ok_and(|address: Ipv6Addr| {
            address.is_loopback() || address.is_unique_local() || address.is_unicast_link_local()
        });
    }
    let name = place.split(':').next().unwrap_or_default().trim_end_matches('.').to_lowercase();
    if let Ok(address) = name.parse::<Ipv4Addr>() {
        let shared = |[first, second, ..]: [u8; 4]| first == 100 && (64..128).contains(&second);
        return address.is_loopback() || address.is_private() || address.is_link_local() || shared(address.octets());
    }
    let private = [".localhost", ".local", ".internal", ".lan", ".home.arpa"];
    matches!(scheme, "http" | "https") && (name == "localhost" || private.iter().any(|end| name.ends_with(end)))
}

#[cfg(test)]
mod tests {
    use super::is_near;

    #[test]
    fn the_console_is_read_on_this_machine_and_in_private_networks() {
        for url in [
            "http://localhost:5173/",
            "http://app.localhost/",
            "http://127.0.0.1:8080/",
            "http://[::1]:3000/",
            "http://10.1.2.3/",
            "http://172.20.0.5/",
            "http://192.168.1.3/",
            "http://100.64.0.15:3773/",
            "http://nas.local/",
            "file:///tmp/page.html",
            "http://[fd7a:115c:a1e0::1]/",
        ] {
            assert!(is_near(url), "{url}");
        }
        for url in [
            "https://accounts.hcaptcha.com/demo",
            "https://example.com/",
            "http://172.32.0.1/",
            "http://100.128.0.1/",
            "http://8.8.8.8/",
            "http://ws./",
            "http://devbox:8080/",
            "http://localhost@example.com/",
            r"http://example.com\@localhost/",
            "about:blank",
            "data:text/html,hi",
            "not a url",
        ] {
            assert!(!is_near(url), "{url}");
        }
    }
}
