//! What a question has a person look at. A page, such as a sign-in, opens in the browser of its conversation, and a file
//! or the changes on its panel.

use super::{boiteos, command};
use crate::{
    asks,
    error::{Result, refuse},
    panel,
    router::Ctx,
};
use api::{
    Audience, DONE, OWNER,
    browser::{Action, CommandParams, Tab},
    panel::Surface,
    questions::{Opened, SkipParams},
};
use hyper::Uri;
use percent_encoding::percent_decode_str;

pub async fn open(ctx: Ctx, SkipParams { thread_id, question_id }: SkipParams) -> Result<Opened> {
    let app = ctx.app;
    // A device names a question and no address, in the conversation it has open.
    if !ctx.caller.may(OWNER) && !app.hub.lock().watches(ctx.client, Audience::Watchers(thread_id)) {
        refuse!("subscribe to the active conversation before opening its page");
    }
    let url = match app.read(|view| asks::shown_by(view, thread_id, question_id))? {
        Surface::Browser { url, .. } => boiteos::meant(app, thread_id, url),
        other => {
            panel::show(app, thread_id, other);
            return Ok(Opened { done: DONE, tab_id: None });
        }
    };
    let (_, tabs) = app.tabs(thread_id);
    let before = app.browsers.of.lock().get(&thread_id).and_then(|of| {
        let opened = of.tabs.iter().find(|held| held.question == Some(question_id));
        opened.map(|held| held.name.clone())
    });
    // The tab it opened before, wherever the sign-in led it. Else the agent was there first, most often.
    let tab_id = before.or_else(|| on_page(&tabs, &url).map(|tab| tab.tab_id.clone()));
    let action = if tab_id.is_some() {
        Action::Activate
    } else {
        Action::Open { url, profile: None, reuse: false, manual: false }
    };
    let asked = CommandParams { thread_id, tab_id, script: None, action, boiteos: None };
    let tab_id = command(ctx, asked).await?.tab_id;
    if let Some(of) = app.browsers.of.lock().get_mut(&thread_id) {
        let shown = of.tabs.iter_mut().find(|held| Some(&held.name) == tab_id.as_ref());
        shown.into_iter().for_each(|held| held.question = Some(question_id));
    }
    Ok(Opened { done: DONE, tab_id })
}

/// The tab that shows an address: that very one, else the same page with more to it, else a sign-in that leads there.
/// Of two that are as good, the one before the person's eyes.
fn on_page<'a>(tabs: &'a [Tab], url: &str) -> Option<&'a Tab> {
    let wanted = Address::of(url)?;
    let near = |tab: &Tab| {
        let here = Address::of(&tab.url)?;
        match () {
            () if here.has(&wanted) && (&here.query, here.hash) == (&wanted.query, wanted.hash) => Some(3),
            () if here.has(&wanted) => Some(2),
            () if here.leads_to(&wanted) => Some(1),
            () => None,
        }
    };
    let near = tabs.iter().filter_map(|tab| Some((near(tab)?, tab.active, tab)));
    near.max_by_key(|(near, is_active, _)| (*near, *is_active)).map(|(.., tab)| tab)
}

/// What tells one page from another.
struct Address<'a> {
    host: String,
    path: String,
    query: Vec<(String, String)>,
    hash: &'a str,
}

impl<'a> Address<'a> {
    fn of(url: &'a str) -> Option<Self> {
        let (url, hash) = url.split_once('#').unwrap_or((url, ""));
        let uri = url.parse::<Uri>().ok().filter(|uri| matches!(uri.scheme_str(), Some("http" | "https")))?;
        let host = uri.authority()?.as_str().to_lowercase();
        let plain = |text: &str| percent_decode_str(&text.replace('+', " ")).decode_utf8_lossy().into_owned();
        let fields = uri.query().unwrap_or_default().split('&').filter(|field| !field.is_empty());
        let query = fields.map(|field| field.split_once('=').unwrap_or((field, "")));
        Some(Self {
            host: host.strip_prefix("www.").unwrap_or(&host).into(),
            path: uri.path().trim_end_matches('/').into(),
            query: query.map(|(name, value)| (plain(name), plain(value))).collect(),
            hash,
        })
    }

    fn has(&self, wanted: &Address) -> bool {
        (&self.host, &self.path) == (&wanted.host, &wanted.path)
            && (wanted.hash.is_empty() || self.hash == wanted.hash)
            && wanted.query.iter().all(|field| self.query.contains(field))
    }

    /// Whether it is where a site has somebody sign in who asked for another page of it.
    fn leads_to(&self, wanted: &Address) -> bool {
        self.query.iter().any(|(_, value)| match value.strip_prefix('/') {
            Some(_) => Address::of(&format!("http://{}{value}", self.host)).is_some_and(|back| back.has(wanted)),
            None => Address::of(value).is_some_and(|back| back.has(wanted)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_found_again() {
        let tab = |url: &&str| Tab {
            tab_id: (*url).into(),
            url: (*url).into(),
            title: String::new(),
            profile: String::new(),
            profile_name: None,
            active: false,
            view: None,
            stuck: None,
            health: None,
            passkey: None,
        };
        let found =
            |tabs: &[&str], url| on_page(&tabs.iter().map(tab).collect::<Vec<_>>(), url).map(|tab| tab.tab_id.clone());
        let wall = "https://a.dev/login?next=%2Finbox%3Fbox%3D1";
        let tabs = ["about:blank", "https://a.dev/inbox/?box=1&new=2", "https://www.a.dev/inbox?box=1", wall];
        assert_eq!(found(&tabs, "https://a.dev/inbox?box=1").as_deref(), Some(tabs[2]));
        assert_eq!(found(&tabs[..2], "https://a.dev/inbox?box=1").as_deref(), Some(tabs[1]));
        assert_eq!(found(&[wall], "https://a.dev/inbox?box=1").as_deref(), Some(wall));
        assert_eq!(found(&tabs, "https://a.dev/inbox?box=3"), None);
        assert_eq!(found(&tabs, "https://b.dev/inbox?box=1"), None);
    }
}
