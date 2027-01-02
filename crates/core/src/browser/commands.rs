//! What an agent does with its tabs: opening one, going somewhere in it, acting in its page.

use super::{
    downloads, failed, guard, profiles,
    queue::Running,
    recipes,
    tabs::{HOLD, Held},
    takes,
};
use crate::{
    App,
    error::{Result, refuse},
};
use ::browser::Past;
use api::{
    ThreadId, Time,
    browser::{Action, Reply, Step},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How long the file that an address turns out to be takes to be listed.
const BEGINS: Duration = Duration::from_secs(2);

fn value(value: Value) -> Result<Reply> {
    Ok(Reply { value: Some(value), ..Reply::default() })
}

/// Runs a command that has its turn, and tells of the downloads that began meanwhile.
pub async fn run(
    app: &'static App,
    thread: ThreadId,
    tab: Option<&str>,
    action: Action,
    running: &Running,
) -> Result<Reply> {
    match action {
        Action::DownloadWait { .. } | Action::DownloadRead { .. } | Action::DownloadDiscard { .. } => {
            return value(downloads::run(app, thread, action).await?);
        }
        Action::ProfileAdd { name } => return value(profiles::add(app, &name)?),
        Action::RecipeSave { .. } | Action::RecipeDelete { .. } | Action::RecipeResult { .. } => {
            return value(recipes::run(app, action)?);
        }
        _ => {}
    }
    let before = app.downloads_begun();
    let reply = in_a_tab(app, thread, tab, &action, running).await?;
    let mut downloads = app.downloads_of(thread);
    downloads.retain(|download| !before.contains(&download.id));
    Ok(Reply { downloads, ..reply })
}

async fn in_a_tab(
    app: &'static App,
    thread: ThreadId,
    tab: Option<&str>,
    action: &Action,
    running: &Running,
) -> Result<Reply> {
    let script = running.script.as_deref();
    if tab.is_none()
        && let Ok(held) = app.browsers.tab_of(thread, script)
    {
        // A window that its page just opened is the tab that is meant.
        let chrome = app.browsers.chromes.0.lock().get(&held.profile).cloned();
        if let Some(chrome) = chrome {
            chrome.joined().await;
        }
    }
    if let Action::Open { profile, reuse, .. } = action {
        let wanted = profile.as_deref().map(|profile| profiles::find(app, profile)).transpose()?;
        let own = app.browsers.tab_of(thread, script).ok().filter(|_| *reuse && wanted.is_none());
        let taken =
            own.as_ref().filter(|own| app.browsers.is_taken(thread, own, script)).map(|own| own.profile.clone());
        let free = match (tab, &taken) {
            (Some(tab), _) => Some(named(app, thread, tab, wanted.as_deref(), *reuse)?),
            (None, Some(profile)) => app.browsers.spare(thread, script, profile),
            (None, None) => own,
        };
        if let Some(held) = free {
            yields(&held, action)?;
            is_meant(app, thread, &held);
            let reply = act(app, thread, &held, action, running).await?;
            return Ok(Reply { profile: Some(held.profile), ..reply });
        }
        let profile = wanted.or(taken).map_or_else(|| profiles::default(app), Ok)?;
        app.browsers.check_room(thread)?;
        let held = open(app, thread, &profile, running).await?;
        let reply = act(app, thread, &held, action, running).await;
        // Nobody has a use for a tab that shows nothing.
        if reply.is_err() && held.tab.is_nowhere() {
            held.tab.close().await;
        }
        return Ok(Reply { profile: Some(profile), ..reply? });
    }
    let held = match tab {
        Some(tab) => app.browsers.held(thread, Some(tab))?,
        None => app.browsers.tab_of(thread, script)?,
    };
    if let Action::ProfileSwitch { profile } = action {
        return switch(app, thread, held, profile, running).await;
    }
    yields(&held, action)?;
    is_meant(app, thread, &held);
    if *action == Action::Show {
        app.browsers.stays_in(thread, script, &held);
        app.tabs_changed(thread, true);
        return Ok(Reply { tab_id: Some(held.name), ..value(json!({ "ok": true }))? });
    }
    act(app, thread, &held, action, running).await
}

/// The tab that an address is opened in by its name, unless what else was asked goes against it.
fn named(app: &'static App, thread: ThreadId, tab: &str, profile: Option<&str>, reuse: bool) -> Result<Held> {
    let held = app.browsers.held(thread, Some(tab))?;
    if !reuse {
        refuse!(
            "a new browser tab has no name yet: leave out --tab, or go to {tab} with browser open <url> --tab {tab}"
        );
    }
    if let Some(wanted) = profile.filter(|wanted| *wanted != held.profile) {
        let names = profiles::names(app);
        let [is, wanted] = [&*held.profile, wanted].map(|id| names.get(id).map_or(id, |name| name));
        refuse!(
            "browser tab {tab} is in profile {is}, not {wanted}: leave out --profile to open the page there, or --tab \
             to open it in a new tab of {wanted}"
        );
    }
    Ok(held)
}

/// The tab named last is the one meant when none is.
fn is_meant(app: &'static App, thread: ThreadId, held: &Held) {
    let was = app.browsers.of.lock().get_mut(&thread).and_then(|of| of.active.replace(held.name.clone()));
    if was.as_ref() != Some(&held.name) {
        app.tabs_changed(thread, false);
    }
}

/// Acts in a page that is awake, and remembers that it did: never what was typed or run, which can be a password.
async fn act(app: &'static App, thread: ThreadId, held: &Held, action: &Action, running: &Running) -> Result<Reply> {
    if let Some(stuck) = &held.stuck
        && !matches!(action, Action::Close { .. })
    {
        refuse!(
            "browser tab {} is still running the {} given up {} s ago, which may still change its page; close it with \
             browser close, or open another tab",
            held.name,
            stuck.action,
            (Time::now().0 - stuck.since + 500) / 1000
        );
    }
    running.is_for(held);
    app.browsers.stays_in(thread, running.script.as_deref(), held);
    if matches!(action, Action::Open { .. }) {
        app.browsers.edit(thread, &held.name, |held| held.spare = running.script.is_some());
    }
    running.enter(Step::Wake)?;
    if !matches!(action, Action::Close { .. }) {
        held.tab.wake().await.map_err(failed)?;
    }
    running.acts()?;
    let (at, clock) = (Time::now(), Instant::now());
    let done = perform(app, thread, held, action).await;
    let reads = matches!(
        action,
        Action::Snapshot(_)
            | Action::Get { .. }
            | Action::Diagnostics { .. }
            | Action::RecordingRead { .. }
            | Action::Network { .. }
            | Action::NetworkDetail { .. }
    );
    if !reads {
        let error = done.as_ref().err().map(|error| error.problem().message.chars().take(300).collect());
        let duration_ms = clock.elapsed().as_millis() as u64;
        held.tab.remember(Past { at, action: action.kind(), ok: error.is_none(), duration_ms, error });
    }
    done.map(|reply| Reply { tab_id: Some(held.name.clone()), ..reply })
}

async fn perform(app: &'static App, thread: ThreadId, held: &Held, action: &Action) -> Result<Reply> {
    let tab = &held.tab;
    match action {
        Action::Close { .. } => {
            app.close(thread, held).await;
            value(json!({ "closed": true }))
        }
        Action::Activate => {
            let page = tab.page();
            let (url, title) = (Some(page.url.clone()), Some(page.title.clone()));
            Ok(Reply { url, title, ..value(json!({ "ok": true }))? })
        }
        Action::RecordingStart { .. }
        | Action::RecordingStop
        | Action::RecordingRead { .. }
        | Action::RecordingDiscard { .. } => takes::run(app, thread, held, action).await,
        Action::Screenshot => {
            guard::refuse_picture(&tab.page().url)?;
            let reply = ::browser::act(tab, action).await.map_err(failed)?;
            // It may have gone there meanwhile.
            guard::refuse_picture(&tab.page().url)?;
            Ok(reply)
        }
        _ => {
            let before = app.downloads_begun();
            let reply = ::browser::act(tab, action).await.map_err(failed)?;
            if reply.value.as_ref().is_some_and(|value| value["download"] == true) {
                return Ok(no_page(app, thread, held, &before, action).await);
            }
            Ok(reply)
        }
    }
}

/// An address that was a file: the page stays, and the file is listed in a moment.
async fn no_page(app: &'static App, thread: ThreadId, held: &Held, before: &[String], action: &Action) -> Reply {
    let mut all = app.browsers.downloads.has_changed();
    let begun = |_: &_| app.downloads_of(thread).iter().any(|download| !before.contains(&download.id));
    let _ = tokio::time::timeout(BEGINS, async { while !begun(&()) && all.changed().await.is_ok() {} }).await;
    let page = held.tab.page();
    let (url, title) = (if page.url.is_empty() { "about:blank".into() } else { page.url.clone() }, page.title.clone());
    let (Action::Open { url: asked, .. } | Action::Navigate { url: asked }) = action else { return Reply::default() };
    let note = format!("{asked} is a download; the page did not change");
    let value = json!({ "ok": true, "url": url, "title": title, "note": note });
    Reply { url: Some(url), title: Some(title), value: Some(value), ..Reply::default() }
}

/// A new tab of a conversation, on no page yet.
async fn open(app: &'static App, thread: ThreadId, profile: &str, running: &Running) -> Result<Held> {
    let tab = app.new_tab(profile, running).await?;
    app.lull(thread, tab.clone());
    let held = app.browsers.of.lock().entry(thread).or_default().add(profile, tab);
    running.is_for(&held);
    app.tabs_changed(thread, false);
    Ok(held)
}

/// Shows the page of a tab with the sign-ins of another profile. It is another tab of another browser under the same
/// name, so that whoever watches it goes on.
async fn switch(app: &'static App, thread: ThreadId, held: Held, wanted: &str, running: &Running) -> Result<Reply> {
    let profile = profiles::find(app, wanted)?;
    let same = Reply { tab_id: Some(held.name.clone()), profile: Some(profile.clone()), ..Reply::default() };
    if profile == held.profile {
        return Ok(same);
    }
    if held.take.is_some() {
        refuse!("stop recording before changing browser profiles");
    }
    let tab = app.new_tab(&profile, running).await?;
    let is_there = tab.follow_on(&held.tab).await.map_err(failed);
    let mut replaced = false;
    if is_there.is_ok() {
        app.browsers.edit(thread, &held.name, |held| {
            tab.replaces(&held.tab);
            (held.tab, held.profile, held.stuck) = (tab.clone(), profile, None);
            replaced = true;
        });
    }
    if !replaced {
        tab.close().await;
        is_there?;
        refuse!("the browser tab closed while changing profiles");
    }
    app.lull(thread, tab.clone());
    app.tabs_changed(thread, false);
    // It is the same page. The new tab is named by its address until it has loaded.
    let (url, title) = (tab.page().url.clone(), held.tab.page().title.clone());
    host::task::spawn(async move {
        app.keep_sign_ins(&held.profile).await;
        held.tab.close().await;
    });
    Ok(Reply { url: Some(url), title: Some(title), ..same })
}

/// Refuses what an agent would do in a page that a person uses now: it would take their keyboard away.
fn yields(held: &Held, action: &Action) -> Result<()> {
    let moves = matches!(
        action,
        Action::Open { reuse: true, manual: false, .. }
            | Action::Navigate { .. }
            | Action::Close { manual: false }
            | Action::History { .. }
            | Action::Click(_)
            | Action::Hover { .. }
            | Action::Focus { .. }
            | Action::Scrollintoview { .. }
            | Action::Check { .. }
            | Action::Uncheck { .. }
            | Action::Fill { .. }
            | Action::Type { .. }
            | Action::Select { .. }
            | Action::Press { .. }
            | Action::Scroll { .. }
            | Action::Resize { .. }
            | Action::ResetViewport
            | Action::Preset { .. }
            | Action::Appearance { .. }
    );
    let since = held.used.map(|used| used.elapsed()).filter(|since| moves && *since < HOLD);
    if let Some(since) = since {
        refuse!(
            "the user is using browser tab {} in the panel (last input {} s ago), so {} was not run there: wait for \
             their answer, or for {} s without input, before acting on it again; snapshot and other reads still work, \
             and another tab is free",
            held.name,
            since.as_secs_f64().round(),
            action.kind(),
            (HOLD - since).as_secs_f64().ceil()
        );
    }
    Ok(())
}
