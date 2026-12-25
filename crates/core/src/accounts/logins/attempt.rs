//! One sign-in, from the start of its program to what came of it.

use super::{
    super::{connect, identity, look, status},
    Order, plain, read_models,
    talk::{Heard, Talk},
};
use crate::{
    App,
    ask::SignedIn,
    errand::{Errand, Said},
    error::{Result, log},
    logs::story,
    providers::Provider,
};
use agents::Out;
use api::{
    accounts::{
        Account, AccountStatus, Login,
        LoginState::{self, Failed},
    },
    logs::Level,
};
use serde_json::json;
use std::{borrow::Cow, mem::take, pin::pin, sync::Arc, time::Duration};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until},
};

/// How long the person has. The codes themselves do not live longer.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

const CANCELLED: &str = "Sign-in cancelled";

pub struct Attempt {
    pub app: &'static App,
    pub account: Account,
    pub provider: Arc<Provider>,
    pub talk: Option<Talk>,
    pub news: Login,
    pub orders: mpsc::UnboundedReceiver<Order>,
    /// It goes on once it is signed in: its models are next.
    pub agent: Option<SignedIn>,
}

/// Why a sign-in failed, and the code its program ended with.
type Ended = Result<(), (String, i32)>;

impl Attempt {
    pub async fn run(mut self, errand: Errand) -> Result<()> {
        let mut cancelled = None;
        // Its program is over once this has ended, unless it is the agent itself.
        let mut ended = self.follow(errand, &mut cancelled).await;
        if ended.is_ok() {
            ended = self.confirm(&mut cancelled).await;
        }
        self.end(ended)
    }

    /// Until it is signed in, or will not be. Whoever cancels it goes to `cancelled`, and waits there.
    async fn follow(&mut self, mut errand: Errand, cancelled: &mut Option<mpsc::Sender<()>>) -> Ended {
        let end = Instant::now() + PATIENCE;
        loop {
            tokio::select! {
                said = errand.next() => match (said, &mut self.talk) {
                    (Said::Line(line), Some(talk)) => {
                        let mut out = Out::default();
                        match talk.hear(&line, &mut out) {
                            Heard::Nothing => {}
                            Heard::Text(text) => self.tell(&text),
                            Heard::Ended(Err(why)) => return Err((why, 1)),
                            Heard::Ended(Ok(())) => {
                                let account = self.account.id;
                                let hello = take(&mut talk.hello);
                                if !talk.is_codex() && errand.works_with(self.app, account).is_ok() {
                                    self.agent = Some((errand, hello));
                                }
                                return Ok(());
                            }
                        }
                        errand.write(out.stdin);
                    }
                    // Its log would take the place of the code that the person has to type.
                    (Said::Complaint(_), Some(talk)) if talk.is_codex() => {}
                    (Said::Line(line) | Said::Complaint(line), _) => self.tell(&line),
                    (Said::Ended { code: Some(0) }, None) => return Ok(()),
                    (Said::Ended { code }, talk) => {
                        let last = take(&mut self.news.output);
                        let why = match talk {
                            Some(talk) => talk.gone(code, last),
                            None => last,
                        };
                        return Err((why, code.unwrap_or(1).max(1)));
                    }
                },
                order = self.orders.recv() => match order {
                    Some(Order::Write(text)) => errand.write(text),
                    Some(Order::Tell(text)) => self.tell(&text),
                    Some(Order::Cancel(over)) => {
                        *cancelled = Some(over);
                        return Err((CANCELLED.into(), 1));
                    }
                    None => return Err((String::new(), 1)),
                },
                () = sleep_until(end) => return Err(("The sign-in took too long. Start it again.".into(), 1)),
            }
        }
    }

    fn tell(&mut self, text: &str) {
        let text = plain(text);
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        // The terms of use may come first: the first address stands until one that looks like a sign-in.
        if let Some(link) = text.split_whitespace().find_map(|word| Some(&word[word.find("https://")?..]))
            && self.news.url.as_ref().is_none_or(|known| !signs_in(known) && signs_in(link))
        {
            self.news.url = Some(link.into());
        }
        self.news.output = text.into();
        if let Some(login) = self.app.logins.lock().get_mut(&self.account.id) {
            login.news = self.news.clone();
        }
        self.app.hub.lock().emit(&self.news);
    }

    /// What the agent itself says of the account, where it can: it may not take what the sign-in left.
    async fn confirm(&mut self, cancelled: &mut Option<mpsc::Sender<()>>) -> Ended {
        if !self.app.read(|view| identity::tells(view, &self.provider)).unwrap_or(false) {
            return Ok(());
        }
        let mut asking = pin!(identity::signed_in(self.app, self.account.id));
        let checked = loop {
            tokio::select! {
                checked = &mut asking => break checked,
                order = self.orders.recv() => if let Some(Order::Cancel(over)) = order {
                    *cancelled = Some(over);
                    return Err((CANCELLED.into(), 1));
                },
            }
        };
        let what = if self.talk.is_some() { "Codex finished signing in" } else { "The sign-in finished" };
        match checked {
            Ok(account) if account.status == AccountStatus::Ok => Ok(()),
            Ok(_) => Err((format!("{what} but the account is not connected. Retry the connection."), 1)),
            Err(error) => Err((error.problem().message, 1)),
        }
    }

    fn end(self, ended: Ended) -> Result<()> {
        let Self { app, account, provider, mut news, agent: signed_in, .. } = self;
        app.logins.lock().remove(&account.id);
        let ended = app.write(|tx| {
            let ended = if ended.is_err() || identity::tells(tx, &provider)? {
                look(tx, account.id, false)?;
                ended
            } else {
                match status(&provider, account.isolation_dir.as_deref()) {
                    AccountStatus::Unauthenticated => {
                        Err(("The sign-in ended, but the agent is not signed in. Try again.".into(), 1))
                    }
                    found => connect(tx, account.id, found).map(Ok)?,
                }
            };
            match &ended {
                Ok(()) => (news.state, news.exit_code) = (LoginState::Done, Some(0)),
                Err((why, code)) => (news.state, news.output, news.exit_code) = (Failed, why.clone(), Some(*code)),
            }
            tx.emit(&news);
            Ok(ended)
        })?;
        let (id, agent) = (account.id, &provider.id);
        match &ended {
            Ok(()) => log!(Info, "Login succeeded for account {id} of {agent}"),
            Err((why, _)) if why == CANCELLED => log!(Info, "Login cancelled for account {id} of {agent}"),
            Err((why, code)) => {
                let why = if why.is_empty() { "no reason printed".into() } else { sites(why) };
                let message = format!("Login failed for account {id} of {agent}, exit code {code}: {why}");
                let data = json!({ "accountId": id, "providerId": agent, "exitCode": code });
                story::told(Level::Warn, "accounts", "account.login.failed", message, data);
            }
        }
        if ended.is_ok() {
            read_models(app, account, provider, signed_in);
        }
        Ok(())
    }
}

/// A text whose links only name their site: one of a sign-in holds what signs in.
fn sites(text: &str) -> String {
    let site = |word: &str| {
        let (kind, rest) = word.split_at(word.find("://")? + 3);
        let end = rest.find(['/', '?', '#'])?;
        (kind.ends_with("http://") || kind.ends_with("https://")).then(|| format!("{kind}{}/<redacted>", &rest[..end]))
    };
    let words = text.split(' ').map(|word| site(word).map_or(Cow::Borrowed(word), Cow::Owned));
    words.collect::<Vec<_>>().join(" ").chars().take(300).collect()
}

fn signs_in(link: &str) -> bool {
    let link = link.to_lowercase();
    ["auth", "redirect_uri", "client_id", "user_code", "/device", "/login"].iter().any(|word| link.contains(word))
}

#[cfg(test)]
mod tests {
    use super::sites;

    #[test]
    fn a_link_only_names_its_site_wherever_it_starts() {
        let said = "Open:https://agent.example/oauth?state=1 (http://127.0.0.1:1?code=2) or ftp://agent.example/x";
        let kept = "Open:https://agent.example/<redacted> (http://127.0.0.1:1/<redacted> or ftp://agent.example/x";
        assert_eq!(sites(said), kept);
    }
}
