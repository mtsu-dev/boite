//! A mailbox and the Gmail server it is read through: who gives the server its client, who signs in, and what becomes of
//! the mailbox when either goes.

use super::{SETS_UP, asks_for_itself, cards, cards::Step, client, edit, of, reading, refuse_other};
use crate::{
    App, asks,
    error::{Error, Result, log},
    mcp::{
        gmail::{self, Entry},
        signin,
    },
    mochis::{
        Mochi,
        facts::{self, Fact},
        triggers::{self, of_field, speaker},
    },
    policy,
    router::Ctx,
    secrets::check_link,
    store::{Db, Tx},
};
use api::{
    ById, MailboxId, Time,
    mails::{
        Access, Client, ClientGiven, ClientParams, ConnectParams, Connecting, DisconnectParams, Disconnected, Mailbox,
        Provider,
    },
    mcp::{Server, SignInState, StartParams},
    policy::Rule,
    questions::QuestionAnswer,
    triggers::Source,
};
use serde_json::json;
use std::time::Duration;

const MOST: usize = 3;
/// The largest file of a client.
const FILE: u64 = 64 << 10;

pub fn mailbox_of(source: &Source) -> Option<MailboxId> {
    match source {
        Source::Mail { mailbox_id, .. } => Some(*mailbox_id),
        Source::Webhook | Source::File { .. } | Source::Pr { .. } | Source::Incidents { .. } => None,
    }
}

pub fn has_trigger(db: &Db, mailbox: &Mailbox) -> Result<bool> {
    let all = triggers::of(db, mailbox.agent_id)?;
    Ok(all.iter().any(|trigger| mailbox_of(&trigger.own.source) == Some(mailbox.id)))
}

/// Whether anybody has to make a client first.
pub fn client_of(app: &App, server: Option<&Server>) -> Client {
    let has = |server: &Server| gmail::entry(app, server) == Entry::Open || gmail::has_client(app, server);
    if server.is_some_and(has) { Client::Existing } else { Client::Create }
}

fn new(tx: &mut Tx, mochi: &Mochi) -> Result<Mailbox> {
    if of(tx, mochi.profile.id)?.len() >= MOST {
        let why = format!("a mochi holds at most {MOST} mailboxes; disconnect one it no longer reads");
        return Err(Error::Because(format!("mailbox: {why}"), json!({ "field": "mailboxId" })));
    }
    let mailbox = Mailbox {
        id: MailboxId::new(),
        revision: 1,
        created_at: tx.now,
        updated_at: tx.now,
        agent_id: mochi.profile.id,
        provider: Provider::Google,
        server_id: None,
        connector: None,
        status: Access::Waiting,
        has_client: false,
        connected_at: None,
        withheld: None,
        set_aside: vec![],
    };
    tx.put(&mailbox)?;
    Ok(mailbox)
}

/// The mailbox that a plan is about: the one that is read already, else the first.
pub fn for_plan(tx: &mut Tx, mochi: &Mochi) -> Result<Mailbox> {
    let mut all = of(tx, mochi.profile.id)?;
    let at = all.iter().position(|mailbox| mailbox.status == Access::Connected).unwrap_or(0);
    if at < all.len() { Ok(all.swap_remove(at)) } else { new(tx, mochi) }
}

pub fn link(tx: &mut Tx, id: MailboxId, server: &Server) -> Result<Mailbox> {
    let has_client = gmail::has_client(tx.app, server);
    edit(tx, id, |mailbox| {
        (mailbox.server_id, mailbox.connector) = (Some(server.id.clone()), Some(server.name.clone()));
        mailbox.has_client = has_client;
    })
}

/// Links a mailbox to the Gmail server, which is put in if there is none.
fn linked(tx: &mut Tx, mailbox: &Mailbox) -> Result<(Mailbox, Server)> {
    let server = match gmail::choose(tx.app, tx, mailbox.server_id.as_ref())? {
        Some(server) => server,
        None => gmail::install(tx)?,
    };
    Ok((link(tx, mailbox.id, &server)?, server))
}

/// Its person copied the client, or its mochi downloaded it. A mochi that has none yet is told what to register.
pub async fn give_client(ctx: Ctx, asked: ClientParams) -> Result<ClientGiven> {
    let app = ctx.app;
    policy::check(Rule::Mcp)?;
    let (mailbox, server, mochi) = app.write(|tx| {
        let mailbox = tx.get::<Mailbox>(asked.mailbox_id)?;
        let mochi = speaker(tx, asked.thread_id, SETS_UP)?;
        match (&mochi, &asked.client) {
            (None, None) => return Err(of_field("client", "expected { clientId, clientSecret }")),
            (None, Some(client)) => drop(client::checked(client)?),
            (Some(_), Some(_)) => {
                let why = "a mochi never handles a client secret; name the file its browser downloaded with downloadId";
                return Err(of_field("client", why));
            }
            (Some(mochi), None) => {
                asks_for_itself(tx, mochi.thread(), "agents.mail.client")?;
                refuse_other(&mailbox, mochi)?;
                refuse_uncovered(tx, mailbox.id)?;
            }
        }
        let (mailbox, server) = linked(tx, &mailbox)?;
        Ok((mailbox, server, mochi))
    })?;
    let id = mailbox.id;
    let held = |more: &str| {
        let why = format!(
            "the Gmail connector \"{}\" already holds a client; ask for access with boite mochi mail connect {id}{more}",
            server.name
        );
        Error::Because(why, json!({ "field": "mailboxId" }))
    };
    let given = match (mochi, &asked.download_id) {
        (None, _) => {
            check_link(
                app,
                Some(ctx.client),
                "agents.mail.client: a client secret does not travel in plain outside a private network",
            )?;
            let given = asked.client.as_ref().map(client::checked).transpose()?.ok_or_else(|| held(""))?;
            signin::keep_client(app, &server.id, to_server(given), true).await?;
            return Ok(ClientGiven { mailbox: app.write(|tx| link(tx, id, &server))?, redirect_uri: None });
        }
        (Some(_), None) if gmail::has_client(app, &server) => return Err(held("")),
        (Some(_), None) => return Ok(ClientGiven { mailbox, redirect_uri: Some(where_to(ctx, &server).await?) }),
        (Some(mochi), Some(download)) => {
            // It holds a secret, so it is gone whatever comes next.
            let file = app.take_download(mochi.thread(), download, FILE)?;
            if gmail::has_client(app, &server) {
                return Err(held("; the download was deleted"));
            }
            client::read(&file).map_err(|error| {
                let why = format!("downloadId: {}; the download was deleted", error.problem().message);
                Error::Because(why, json!({ "field": "downloadId" }))
            })?
        }
    };
    // Its person may have given one meanwhile, which stays.
    if !signin::keep_client(app, &server.id, to_server(given), false).await? {
        return Err(held("; the download was deleted"));
    }
    app.write(|tx| {
        cards::spend(tx, id, Step::Client)?;
        Ok(ClientGiven { mailbox: link(tx, id, &server)?, redirect_uri: None })
    })
}

fn to_server(given: api::mails::Pasted) -> api::mcp::Client {
    api::mcp::Client { id: given.client_id, secret: Some(given.client_secret) }
}

fn refuse_uncovered(tx: &Tx, mailbox: MailboxId) -> Result<()> {
    let go = cards::covers(tx, mailbox, Step::Client, tx.now)?;
    if go.is_some_and(|go| go.plan.client == Client::Create) {
        return Ok(());
    }
    let why = "agents.mail.client: a mochi hands over a client file once, after the user answered Go on a plan card that creates the client (boite mochi mail plan)";
    Err(Error::Because(why.into(), json!({ "field": "mailboxId" })))
}

/// The address that a client for the server has to name.
async fn where_to(ctx: Ctx, server: &Server) -> Result<String> {
    let standing = signin::start(ctx, StartParams { id: server.id.clone(), client: None }).await?;
    if let (Some(true), Some(redirect)) = (standing.needs_client, standing.redirect_uri) {
        return Ok(redirect);
    }
    // A page opened after all: that is for its person, never for a mochi.
    if standing.state == SignInState::Pending {
        signin::disconnect(ctx, ById { id: server.id.clone() }).await?;
    }
    Err(Error::Unavailable(format!("The Gmail connector \"{}\" did not ask for a client of its own.", server.name)))
}

/// Its person opens the page of Google. Where somebody is signed in already, that is all it takes.
pub async fn connect(ctx: Ctx, asked: ConnectParams) -> Result<Connecting> {
    let app = ctx.app;
    policy::check(Rule::Mcp)?;
    let given = asked.client.as_ref().map(client::checked).transpose()?;
    if given.is_some() {
        check_link(
            app,
            Some(ctx.client),
            "agents.mail.connect: a client secret does not travel in plain outside a private network",
        )?;
    }
    let (mailbox, server) = app.write(|tx| {
        let mailbox = match (asked.mailbox_id, asked.agent_id) {
            (Some(id), _) => tx.get::<Mailbox>(id)?,
            (None, None) => return Err(of_field("mailboxId", "expected a mailbox, or the mochi to read one")),
            (None, Some(mochi)) => {
                let mochi = tx.get::<Mochi>(mochi)?;
                let waiting = of(tx, mochi.profile.id)?.into_iter().find(|it| it.status != Access::Connected);
                waiting.map_or_else(|| new(tx, &mochi), Ok)?
            }
        };
        linked(tx, &mailbox)
    })?;
    let id = mailbox.id;
    if let Some(given) = given {
        signin::keep_client(app, &server.id, to_server(given), true).await?;
    }
    if gmail::entry(app, &server) == Entry::Open {
        return Ok(Connecting { mailbox: app.write(|tx| connected(tx, id, &server))?, url: None });
    }
    let standing = match signin::start(ctx, StartParams { id: server.id.clone(), client: None }).await {
        Ok(standing) => standing,
        Err(error) => {
            app.write(|tx| tell_failure(tx, id, &error.problem().message))?;
            return Err(error);
        }
    };
    let mailbox = app.write(|tx| link(tx, id, &server))?;
    if standing.needs_client == Some(true) {
        let redirect = standing.redirect_uri.as_deref().unwrap_or("the address that MCP Servers shows");
        let why = format!(
            "client: the Gmail connector holds no Google OAuth client yet; paste the client ID and secret of your Web application client, with {redirect} among its authorized redirect URIs"
        );
        let data = json!({ "field": "client", "mailboxId": id, "redirectUri": redirect });
        return Err(Error::Because(why, data));
    }
    let Some(url) = standing.url else {
        return Err(Error::Away(
            format!("The sign-in of {} could not begin.", server.name),
            json!({ "says": "mail-sign-in", "name": server.name }),
        ));
    };
    app.mail.awaited.lock().insert(id);
    Ok(Connecting { mailbox, url: Some(url) })
}

/// Its person reads why on the card. Its mochi hears it once, so that it neither waits nor asks again for nothing.
fn tell_failure(tx: &mut Tx, id: MailboxId, why: &str) -> Result<()> {
    let mailbox = tx.get::<Mailbox>(id)?;
    let text = format!(
        "The sign-in for your mailbox {id} failed: {why}. The user saw this on the card. Only they can fix it: do not offer the card again before they say it is done."
    );
    facts::tell(
        tx,
        mailbox.agent_id,
        Fact { key: format!("mail-sign-in:{id}:{why}"), text, waits: true, ..Fact::default() },
    )
}

/// It is read from now on. One that was lost goes on where it stopped.
pub fn connected(tx: &mut Tx, id: MailboxId, server: &Server) -> Result<Mailbox> {
    tx.app.mail.awaited.lock().remove(&id);
    let was_lost = tx.get::<Mailbox>(id)?.status == Access::Lost;
    link(tx, id, server)?;
    let now = tx.now;
    let mailbox = edit(tx, id, |mailbox| (mailbox.status, mailbox.connected_at) = (Access::Connected, Some(now)))?;
    if was_lost {
        reading::resume(tx, id)?
    } else {
        reading::restart(tx, id)?
    }
    if let Some(card) = cards::card_of(tx, id)? {
        let answer = QuestionAnswer {
            option_ids: vec!["connected".into()],
            value: Some(server.name.clone().into()),
            ..QuestionAnswer::default()
        };
        asks::answer_alone(tx, card, answer)?;
    }
    reading::soon(tx, &mailbox)?;
    Ok(mailbox)
}

/// The servers changed: each mailbox is what its own makes it.
pub fn follow(app: &'static App) {
    let followed = app.write(|tx| {
        let all = tx.rows::<Mailbox>("WHERE data ->> 'serverId' IS NOT NULL ORDER BY rowid", [])?;
        all.into_iter().try_for_each(|mailbox| follow_one(tx, &mailbox))
    });
    if let Err(error) = followed {
        log!("the mailboxes: {error:?}");
    }
}

fn follow_one(tx: &mut Tx, mailbox: &Mailbox) -> Result<()> {
    let id = mailbox.id;
    let Some(server) = gmail::find(tx, mailbox.server_id.as_ref())? else {
        edit(tx, id, |mailbox| {
            (mailbox.server_id, mailbox.connector, mailbox.has_client) = (None, None, false);
            mailbox.status = Access::Waiting;
        })?;
        return reading::stop(tx, id);
    };
    match (gmail::entry(tx.app, &server), mailbox.status) {
        // No sign-in connects a mailbox but the one its person began for it.
        (Entry::Open, Access::Waiting) if tx.app.mail.awaited.lock().contains(&id) => {
            connected(tx, id, &server).map(drop)
        }
        (Entry::Open, Access::Lost) => connected(tx, id, &server).map(drop),
        (Entry::Lost, Access::Connected) => lost(tx, mailbox),
        (Entry::Closed, Access::Connected | Access::Lost) => {
            edit(tx, id, |mailbox| mailbox.status = Access::Waiting)?;
            reading::stop(tx, id)
        }
        (Entry::Open, Access::Waiting | Access::Connected)
        | (Entry::Lost, Access::Waiting | Access::Lost)
        | (Entry::Closed, Access::Waiting) => link(tx, id, &server).map(drop),
    }
}

fn lost(tx: &mut Tx, mailbox: &Mailbox) -> Result<()> {
    const WHY: &str = "Google refused the Gmail connector's saved access: it was revoked or it expired, or its OAuth client was deleted";
    let id = mailbox.id;
    log!("mailbox {id}: the connection is lost: {WHY}");
    edit(tx, id, |mailbox| mailbox.status = Access::Lost)?;
    reading::stop(tx, id)?;
    let text = format!(
        "Your mailbox read through {} ({id}) lost its connection: {WHY}. Its Mail triggers wait. The user signs the connector in again with Reconnect on the trigger in your settings, or in MCP Servers; you may offer the card with boite mochi mail connect {id}.",
        mailbox.connector.as_deref().unwrap_or("the Gmail connector")
    );
    let key = format!("mail-lost:{id}:{}", mailbox.connected_at.unwrap_or(Time(0)).0);
    facts::tell(tx, mailbox.agent_id, Fact { key, text, after: Duration::ZERO, ..Fact::default() })
}

/// The mochi stops reading. The server stays signed in, for whatever else uses it.
pub fn disconnect(tx: &mut Tx, asked: DisconnectParams) -> Result<Disconnected> {
    let mailbox = tx.get::<Mailbox>(asked.mailbox_id)?;
    if let Some(mochi) = speaker(tx, asked.thread_id, SETS_UP)? {
        refuse_other(&mailbox, &mochi)?;
    }
    let id = mailbox.id;
    tx.app.mail.awaited.lock().remove(&id);
    reading::forget(tx, &mailbox)?;
    let mailbox = edit(tx, id, |mailbox| {
        (mailbox.server_id, mailbox.connector, mailbox.has_client) = (None, None, false);
        (mailbox.status, mailbox.withheld) = (Access::Waiting, None);
    })?;
    Ok(Disconnected { mailbox })
}

/// A mochi leaves this machine: its mailboxes go, and the server stays.
pub fn forget_all(tx: &mut Tx, mochi: api::MochiId) -> Result<()> {
    of(tx, mochi)?.iter().try_for_each(|mailbox| forget(tx, mailbox))
}

pub fn forget(tx: &mut Tx, mailbox: &Mailbox) -> Result<()> {
    tx.app.mail.awaited.lock().remove(&mailbox.id);
    reading::forget(tx, mailbox)?;
    reading::erase(tx, mailbox.id)?;
    cards::forget(tx, mailbox.id)?;
    tx.remove::<Mailbox>(mailbox.id).map(drop)
}
