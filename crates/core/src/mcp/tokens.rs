//! The tokens of the servers one is signed in at. Each is renewed before it runs out, once however many ask at that
//! moment, and given up where it came from when nobody takes it any more.

use super::{
    changed, end,
    link::Trouble,
    oauth::{self, Client, Tokens},
    safe::{Grant, Held, Safe},
    signin::say,
};
use crate::{
    App,
    error::{Error, Result, log},
    policy,
};
use api::{
    Time,
    mcp::{Failure, Server},
    policy::Rule,
};
use futures_util::future::join_all;
use std::{collections::BTreeSet, time::Duration};
use tokio::time::sleep;

/// A token that is asked for is renewed first when it has less than this left, in milliseconds.
const EARLY: i64 = 60_000;
/// One that nobody asks for is renewed this long before its end, or what renews it would run out unused.
const AHEAD: i64 = 5 * 60_000;
/// Between two tries of that.
const PACE: i64 = 60_000;

/// Where tokens are given up, as whom, and which.
type Left = (Option<String>, Option<Client>, Tokens);

/// The person signs out: what Boite has is good for nothing from now on. The clients stay.
pub fn take(grant: &mut Grant) -> Option<Left> {
    (grant.lost, grant.insufficient_scope, grant.wanted_scope) = (false, false, None);
    let tokens = grant.tokens.take()?;
    Some((grant.revocation_endpoint.clone(), grant.clients.get(&grant.issuer).cloned(), tokens))
}

/// The same, there as here.
pub fn forget(grant: &mut Grant) {
    if let Some(left) = take(grant) {
        host::task::spawn(revoke(left));
    }
}

pub async fn revoke((address, client, tokens): Left) {
    let (Some(address), Some(client)) = (address, client) else { return };
    if policy::forbids(Rule::Mcp) {
        return;
    }
    let renews = tokens.refresh_token.as_ref().map(|token| (token, "refresh_token"));
    let both = renews.into_iter().chain([(&tokens.access_token, "access_token")]);
    join_all(both.map(|(token, kind)| oauth::revoke(&address, &client, token, kind))).await;
}

pub fn signed_out() -> Trouble {
    let why = "This MCP server needs its owner to sign in again in Boite (Settings, MCP Servers)";
    Trouble::new(Failure::SignIn, why)
}

/// The token for a server where one signs in. One that ends soon, or that the server just `refused`, is renewed first.
pub async fn token(app: &'static App, server: &Server, refused: Option<&str>) -> std::result::Result<String, Trouble> {
    let grant = app.mcp.safe.of(&server.id).grant.filter(|grant| grant.is_good(server));
    let tokens = grant.and_then(|grant| grant.tokens).ok_or_else(signed_out)?;
    let is_refused = refused == Some(&*tokens.access_token);
    if !is_refused && tokens.expires_at.is_none_or(|end| end - EARLY > Time::now().0) {
        return Ok(tokens.access_token);
    }
    let next = renewed(app, server.id.clone(), tokens.access_token, is_refused).await?;
    // The renewal it waited for may have kept the token that was just refused.
    next.filter(|next| refused != Some(next)).ok_or_else(signed_out)
}

/// Renews a token, and gives what there is to send after that. Whoever asks may hang up, and what a server gave in
/// place of the old token would be lost with them: it goes on without them.
async fn renewed(app: &'static App, id: String, stale: String, is_refused: bool) -> Result<Option<String>> {
    let all = async move { app.mcp.renewals.get(id.clone(), renew(app, &id, &stale, is_refused)).await };
    host::task::spawn(all).await?
}

async fn renew(app: &'static App, id: &str, stale: &str, is_refused: bool) -> Result<Option<String>> {
    let live = || {
        let grant = app.mcp.safe.of(id).grant?;
        Some((grant.live()?.clone(), grant))
    };
    let Some((before, grant)) = live() else { return Ok(None) };
    if before.access_token != stale {
        // Somebody else has just done it.
        return Ok(Some(before.access_token));
    }
    let is_over = is_refused || before.expires_at.is_some_and(|end| end <= Time::now().0);
    let still = (!is_over).then(|| stale.to_string());
    let (Some(with), Some(client)) = (&before.refresh_token, grant.clients.get(&grant.issuer)) else {
        if is_over {
            lose(app, id, stale)?;
        }
        return Ok(still);
    };
    if policy::forbids(Rule::Mcp) {
        return Ok(None);
    }
    let asked = [("grant_type", "refresh_token"), ("refresh_token", with), ("resource", &grant.resource)];
    let answer = oauth::tokens(&grant.token_endpoint, client, &asked, Time::now().0).await;
    let why = match answer {
        Ok(Ok(tokens)) => {
            // A server that keeps what renews its token does not say it again.
            let kept =
                Tokens { refresh_token: tokens.refresh_token.clone().or(before.refresh_token), ..tokens.clone() };
            let is_kept = Safe::change(app, |held| {
                let grant = same(held, id, stale)?;
                (grant.tokens, grant.is_shared) = (Some(kept), false);
                Some(())
            })?;
            if is_kept.is_none() {
                // Its person signed out, or in again. This one belongs to nobody.
                host::task::spawn(revoke((grant.revocation_endpoint.clone(), Some(client.clone()), tokens)));
                return Ok(live().map(|(tokens, _)| tokens.access_token));
            }
            app.mcp.attempts.lock().entry(id.into()).or_default().renewed(None);
            app.mcp.moved.notify_one();
            return Ok(Some(tokens.access_token));
        }
        Ok(Err(refusal)) if refusal.is_final() => {
            lose(app, id, stale)?;
            None
        }
        Ok(Err(refusal)) => Some(format!("The authorization server refused the token request ({refusal})")),
        Err(error) => Some(error.problem().message),
    };
    match live() {
        Some((now, _)) if now.access_token != stale => Ok(Some(now.access_token)),
        Some(_) => {
            let why = why.map(|why| format!("Could not renew the sign-in: {why}"));
            app.mcp.attempts.lock().entry(id.into()).or_default().renewed(why);
            Ok(still)
        }
        None => Ok(None),
    }
}

/// What came of a sign-in, if it still has this token.
fn same<'a>(held: &'a mut Held, id: &str, token: &str) -> Option<&'a mut Grant> {
    held.grant(id).filter(|grant| grant.live().is_some_and(|now| now.access_token == token))
}

/// Nobody takes the tokens of a server any more, of which this was the last. Its person has to sign in again.
pub fn lose(app: &'static App, id: &str, token: &str) -> Result<()> {
    let is_lost = Safe::change(app, |held| {
        let grant = same(held, id, token)?;
        (grant.tokens, grant.lost) = (None, true);
        Some(())
    })?;
    if is_lost.is_none() {
        return Ok(());
    }
    app.mcp.moved.notify_one();
    app.write(|tx| {
        end(tx, id);
        changed(tx);
        Ok(())
    })
}

/// A server wants more than it was asked for. The next sign-in asks for it.
pub fn wants(app: &'static App, id: &str, scope: &str) {
    let Some(grant) = app.mcp.safe.of(id).grant else { return };
    let Some(tokens) = grant.live() else { return };
    let before = grant.wanted_scope.as_deref().unwrap_or_default();
    let words = before.split_whitespace().chain(scope.split_whitespace()).collect::<BTreeSet<_>>();
    let wanted = (!words.is_empty()).then(|| words.into_iter().collect::<Vec<_>>().join(" "));
    if grant.insufficient_scope && grant.wanted_scope == wanted {
        return;
    }
    let kept = Safe::change(app, |held| {
        if let Some(grant) = same(held, id, &tokens.access_token) {
            (grant.insufficient_scope, grant.wanted_scope) = (true, wanted);
        }
    });
    if let Err(error) = kept.and_then(|()| say(app)) {
        log!("mcp: {error:?}");
    }
}

/// Renews the tokens of the servers that nobody uses.
pub async fn keep(app: &'static App) {
    loop {
        let now = Time::now().0;
        let (due, later) = plan(app).into_iter().partition::<Vec<_>, _>(|(at, ..)| *at <= now);
        if due.is_empty() {
            let next = later.into_iter().map(|(at, ..)| at).min();
            let wait = async {
                match next {
                    Some(at) => sleep(Duration::from_millis((at - now) as u64)).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = wait => {}
                () = app.mcp.moved.notified() => {}
            }
            continue;
        }
        for (_, id, _) in &due {
            app.mcp.attempts.lock().entry(id.clone()).or_default().tried = now;
        }
        let renewals = due.into_iter().map(|(_, id, token)| renewed(app, id, token, false));
        for error in join_all(renewals).await.into_iter().filter_map(Result::err).chain(say(app).err()) {
            log!("mcp: {:?}", Error::into_anyhow(error));
        }
    }
}

/// When each token is renewed next: the time, the server and the token.
fn plan(app: &App) -> Vec<(i64, String, String)> {
    if policy::forbids(Rule::Mcp) {
        return vec![];
    }
    // First: whoever has both locks took this one first.
    let grants = app.mcp.safe.grants();
    let attempts = app.mcp.attempts.lock();
    let next = |(id, grant): (String, Grant)| {
        let tried = attempts.get(&id).map_or(0, |attempt| attempt.tried);
        Some((due(&grant, tried)?, id, grant.live()?.access_token.clone()))
    };
    grants.into_iter().filter_map(next).collect()
}

/// When a token is renewed that nobody asks for, by its end and the last try.
fn due(grant: &Grant, tried: i64) -> Option<i64> {
    let tokens = grant.live().filter(|tokens| tokens.refresh_token.is_some())?;
    let is_known = grant.clients.contains_key(&grant.issuer) && !grant.is_shared;
    let end = tokens.expires_at?;
    is_known.then_some((end - AHEAD).max(tried + PACE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::oauth::{Method, Source};

    #[test]
    fn a_token_is_renewed_ahead_of_its_end_and_once_a_minute_at_most() {
        const MINUTE: i64 = 60_000;
        let tokens = |renews: Option<&str>, end| Tokens {
            access_token: "a".into(),
            refresh_token: renews.map(str::to_string),
            expires_at: end,
        };
        let client = Client {
            client_id: "boite".into(),
            client_secret: None,
            auth_method: Method::None,
            source: Source::Dcr,
            redirect_uri: None,
        };
        let grant = |end: Option<i64>| Grant {
            issuer: "i".into(),
            clients: [("i".into(), client.clone())].into(),
            tokens: Some(tokens(Some("r"), end)),
            ..Grant::default()
        };
        assert_eq!(due(&grant(Some(60 * MINUTE)), 0), Some(55 * MINUTE));
        assert_eq!(due(&grant(Some(2 * MINUTE)), 0), Some(MINUTE), "it ends soon, and it was just given");
        assert_eq!(due(&grant(Some(60 * MINUTE)), 55 * MINUTE), Some(56 * MINUTE), "the last try failed");
        let never = [
            grant(None),
            Grant { lost: true, ..grant(Some(MINUTE)) },
            Grant { is_shared: true, ..grant(Some(MINUTE)) },
            Grant { clients: [].into(), ..grant(Some(MINUTE)) },
            Grant { tokens: Some(tokens(None, Some(MINUTE))), ..grant(None) },
        ];
        assert!(never.iter().all(|grant| due(grant, 0).is_none()));
    }
}
