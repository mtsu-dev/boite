//! Servers where a person signs in.

use super::{
    Agent, save,
    site::{Asked, Said, Site, get, result},
};
use crate::core::{Core, Folder, soon};
use api::{
    ById, code,
    mcp::{self, SignIn, SignInState},
};
use serde_json::{Value, json};
use std::{
    fs,
    sync::{Arc, Mutex},
};
use tokio::net::{TcpListener, TcpStream};

/// What the servers of a test take and give.
#[derive(Default)]
struct Desk {
    /// The token it takes.
    good: String,
    /// How long what it gives next is good, in seconds.
    lasts: u32,
    /// Nobody is let in any more, whatever they renew with.
    is_over: bool,
    /// It wants more than the token is for.
    wants: bool,
}

/// A server where one signs in, at any host: `old.example` does not register its clients by itself.
fn guarded(asked: &Asked, desk: &Mutex<Desk>) -> Said {
    let host = asked.header("host");
    let json = |status, body: Value| (status, ("content-type", "application/json".into()), body.to_string());
    let mut desk = desk.lock().unwrap();
    let about = |error: &str| {
        let about = format!("Bearer {error}resource_metadata=\"https://{host}/about\", scope=\"read write\"");
        ("www-authenticate", about)
    };
    match asked.what.split_once(host).unwrap().1 {
        "/about" => json(
            200,
            json!({ "resource": format!("https://{host}/mcp"), "scopes_supported": ["read"],
            "authorization_servers": [format!("https://{host}")] }),
        ),
        "/.well-known/oauth-authorization-server" => {
            let at = |path: &str| format!("https://{host}/{path}");
            let mut desk = json!({ "issuer": format!("https://{host}"), "authorization_endpoint": at("in"),
                "token_endpoint": at("token"), "revocation_endpoint": at("revoke"),
                "code_challenge_methods_supported": ["S256"],
                "authorization_response_iss_parameter_supported": true });
            if host != "old.example" {
                desk["registration_endpoint"] = at("register").into();
            }
            json(200, desk)
        }
        "/register" => json(201, json!({ "client_id": "boite-1", "token_endpoint_auth_method": "none" })),
        "/token" if desk.is_over => json(400, json!({ "error": "invalid_grant" })),
        "/token" => {
            let count = desk.good.trim_start_matches("access-").parse().unwrap_or(0) + 1;
            desk.good = format!("access-{count}");
            let tokens = json!({ "access_token": desk.good, "refresh_token": format!("renew-{count}"),
                "expires_in": desk.lasts });
            desk.lasts = 3600;
            json(200, tokens)
        }
        "/mcp" if asked.header("authorization") != format!("Bearer {}", desk.good) => (401, about(""), String::new()),
        "/mcp" if desk.wants => (403, about("error=\"insufficient_scope\", "), String::new()),
        "/mcp" if asked.json()["method"] == "initialize" => {
            result(asked, json!({ "protocolVersion": "2025-11-25", "capabilities": { "tools": {} } }))
        }
        "/mcp" if asked.json()["method"] == "tools/call" => {
            result(asked, json!({ "content": [{ "type": "text", "text": asked.header("authorization") }] }))
        }
        _ => json(202, Value::Null),
    }
}

/// Where the servers are, and the core that knows the internet by them.
async fn stage(folder: &Folder, lasts: u32) -> (Arc<Mutex<Desk>>, Site, Core) {
    let desk = Arc::new(Mutex::new(Desk { lasts, ..Desk::default() }));
    let takes = desk.clone();
    let site = Site::open(move |asked| guarded(asked, &takes)).await;
    let core = Core::start_with(folder, [("BOITE_WEB", site.address.clone())]).await;
    (desk, site, core)
}

fn server(name: &str) -> Value {
    json!({ "name": name, "transport": "http", "url": format!("https://{name}.example/mcp"), "scope": "global",
        "projectIds": [], "enabled": true, "oauth": {} })
}

async fn start(core: &Core, id: &str, client: Option<mcp::Client>) -> SignIn {
    core.call::<mcp::Start>(mcp::StartParams { id: id.into(), client }).await
}

async fn standing(core: &Core, id: &str) -> SignIn {
    core.call::<mcp::Standing>(ById { id: id.into() }).await
}

/// The address where the page of a sign-in ends.
fn back(open: &SignIn, id: &str) -> String {
    let state = open.url.as_deref().unwrap().split_once("&state=").unwrap().1.split('&').next().unwrap();
    format!("{}?code=c&state={state}&iss=https%3A%2F%2F{id}.example", open.redirect_uri.as_deref().unwrap())
}

fn port(open: &SignIn) -> u16 {
    let redirect = open.redirect_uri.as_deref().unwrap();
    redirect.strip_prefix("http://127.0.0.1:").unwrap().strip_suffix("/callback").unwrap().parse().unwrap()
}

#[tokio::test]
async fn a_person_signs_in_and_the_token_is_renewed_once_for_all() {
    let folder = Folder::new();
    // What it gives first ends too soon to be used.
    let (desk, site, mut core) = stage(&folder, 30).await;
    save(&core, server("mail")).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    let out = "needs its owner to sign in again in Boite (Settings, MCP Servers)";
    assert!(agent.call("mail", "look").await.unwrap_err().contains(out), "not signed in yet");

    let open = start(&core, "mail", None).await;
    assert_eq!((open.state, open.error.as_deref()), (SignInState::Pending, None));
    let page = open.url.clone().unwrap();
    assert!(page.starts_with("https://mail.example/in?response_type=code&client_id=boite-1&"), "{page}");
    assert!(page.contains("&scope=read%20write") && page.contains("&code_challenge_method=S256&"), "{page}");
    let astray = format!("{}?code=c&state=made-up", open.redirect_uri.as_deref().unwrap());
    assert_eq!(get(&astray).await, 400);
    assert_eq!(standing(&core, "mail").await.state, SignInState::Pending, "a page of nobody changes nothing");
    assert_eq!(get(&back(&open, "mail")).await, 200);
    assert!(TcpStream::connect(("127.0.0.1", port(&open))).await.is_err(), "the address is there for one sign-in");
    let asked = &site.asked("grant_type=authorization_code")[0].body;
    assert!(asked.contains("code_verifier=") && asked.contains("resource=https%3A%2F%2Fmail.example%2Fmcp"));

    // What it was given ends in half a minute. Both calls find it so.
    let (one, two) = tokio::join!(agent.call("mail", "look"), agent.call("mail", "look"));
    assert_eq!((one.as_deref(), two.as_deref()), (Ok("Bearer [redacted]"), Ok("Bearer [redacted]")));
    let renewals = |count: u32| site.asked(&format!("refresh_token=renew-{count}")).len();
    assert_eq!((renewals(1), renewals(2)), (1, 0));
    // The server takes it no more, whatever it said about its end.
    desk.lock().unwrap().good = "access-7".into();
    assert!(agent.call("mail", "look").await.is_ok());
    assert_eq!(renewals(2), 1);

    // It wants more. The next sign-in asks for it, and this one stays.
    desk.lock().unwrap().wants = true;
    assert!(agent.call("mail", "look").await.is_err());
    let now = standing(&core, "mail").await;
    assert_eq!((now.state, now.insufficient_scope), (SignInState::Connected, Some(true)));
    desk.lock().unwrap().wants = false;

    let runs = "SELECT count(*) FROM documents WHERE data LIKE '%access-%' OR data LIKE '%renew-%'";
    assert_eq!(folder.journal().query_row(runs, (), |row| row.get(0)), Ok(0));
    (desk.lock().unwrap().good, desk.lock().unwrap().is_over) = ("none".into(), true);
    let said = agent.call("mail", "look").await.unwrap_err();
    assert!(said.contains(out), "{said}");
    assert_eq!(standing(&core, "mail").await.state, SignInState::Reconnect);

    // They sign in again, at the same address, and out: the server hears that both tokens are of no use now.
    desk.lock().unwrap().is_over = false;
    let again = start(&core, "mail", None).await;
    assert_eq!(port(&again), port(&open), "a client may be registered for it");
    assert_eq!((get(&back(&again, "mail")).await, site.asked("/register").len()), (200, 1));
    let left = core.call::<mcp::Disconnect>(ById { id: "mail".into() }).await;
    assert_eq!(left.state, SignInState::Disconnected);
    let given_up = site.asked("mail.example/revoke");
    let is_given_up = |kind: &str| given_up.iter().any(|asked| asked.body.contains(kind));
    assert!(given_up.len() == 2 && is_given_up("=refresh_token") && is_given_up("=access_token"), "{given_up:?}");
}

#[tokio::test]
async fn a_person_brings_their_own_client_and_the_page_from_another_device() {
    let folder = Folder::new();
    let (_desk, site, core) = stage(&folder, 3600).await;
    save(&core, server("old")).await;
    let needs = start(&core, "old", None).await;
    assert_eq!((needs.needs_client, needs.state), (Some(true), SignInState::Disconnected));
    let own = |secret: &str| Some(mcp::Client { id: "mine".into(), secret: Some(secret.into()) });
    let open = start(&core, "old", own("hush-hush-1234")).await;
    assert_eq!(open.redirect_uri, needs.redirect_uri, "the person registered this one");

    let complete = |callback: String| core.attempt::<mcp::Complete>(json!({ "id": "old", "callback": callback }));
    let wrong = complete(back(&open, "old").replace("state=", "state=x")).await.unwrap_err();
    assert!(wrong.message.starts_with("callback must be http://127.0.0.1:"), "{}", wrong.message);
    let standing = complete(back(&open, "old")).await.unwrap();
    assert_eq!(standing.state, SignInState::Connected, "{:?}", standing.error);
    assert!(site.asked("old.example/token")[0].header("authorization").starts_with("Basic "));

    // Its address is the only one that client may come back to.
    core.call::<mcp::Disconnect>(ById { id: "old".into() }).await;
    let taken = TcpListener::bind(("127.0.0.1", port(&open))).await.unwrap();
    let busy = core.refused::<mcp::Start>(json!({ "id": "old" })).await;
    assert!(busy.message.contains("is taken by another program"), "{}", busy.message);
    drop(taken);
    let open = start(&core, "old", None).await;
    assert_eq!((open.state, open.redirect_uri), (SignInState::Pending, needs.redirect_uri));
    // They change their mind.
    let left = core.call::<mcp::Disconnect>(ById { id: "old".into() }).await;
    assert_eq!((left.state, left.error), (SignInState::Disconnected, None));
    assert_eq!(site.asked("grant_type=authorization_code").len(), 1);
}

#[tokio::test]
async fn what_a_server_gave_is_given_up_with_its_address() {
    let (folder, desk) = (Folder::new(), Mutex::new(Desk { lasts: 3600, ..Desk::default() }));
    let site = Site::open(move |asked| guarded(asked, &desk)).await;
    let policy = folder.path().join("policy.json");
    let env = [("BOITE_WEB", site.address.clone()), ("BOITE_POLICY_FILE", policy.to_string_lossy().into())];
    let core = Core::start_with(&folder, env).await;
    save(&core, server("mail")).await;
    let enter = async |host: &str| {
        let open = start(&core, "mail", None).await;
        assert_eq!(get(&back(&open, host)).await, 200);
        assert_eq!(standing(&core, "mail").await.state, SignInState::Connected);
    };
    enter("mail").await;
    // Who changes their mind keeps what they had.
    assert_eq!(start(&core, "mail", None).await.state, SignInState::Pending);
    let left = core.call::<mcp::Disconnect>(ById { id: "mail".into() }).await;
    assert_eq!((left.state, site.asked("/revoke").len()), (SignInState::Connected, 0));

    let mut moved = server("mail");
    (moved["id"], moved["url"]) = ("mail".into(), "https://post.example/mcp".into());
    save(&core, moved).await;
    soon("both tokens are given up", async || site.asked("mail.example/revoke").len() == 2).await;
    assert_eq!(standing(&core, "mail").await.state, SignInState::Disconnected);

    enter("post").await;
    fs::write(&policy, r#"{ "mcp": false }"#).unwrap();
    let refusal = core.refused::<mcp::Start>(json!({ "id": "mail" })).await;
    assert_eq!((refusal.code, &refusal.data.unwrap()["policy"]), (code::REFUSED, &json!("mcp")));
    fs::write(&policy, "{}").unwrap();
    core.call::<mcp::Remove>(ById { id: "mail".into() }).await;
    soon("both tokens are given up", async || site.asked("post.example/revoke").len() == 2).await;
}

/// The person signs out while a token is on its way: what comes then is for nobody.
#[tokio::test]
async fn a_token_that_comes_late_undoes_nothing() {
    let folder = Folder::new();
    let (_desk, site, mut core) = stage(&folder, 30).await;
    save(&core, server("mail")).await;
    let open = start(&core, "mail", None).await;
    assert_eq!(get(&back(&open, "mail")).await, 200);
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    let held = site.tokens.lock().await;
    let person = async {
        soon("it is renewed", async || site.asked("refresh_token=renew-1").len() == 1).await;
        core.call::<mcp::Disconnect>(ById { id: "mail".into() }).await;
        drop(held);
    };
    let (said, ()) = tokio::join!(agent.call("mail", "look"), person);
    assert!(said.is_err(), "{said:?}");
    soon("the new ones are given up", async || {
        let given_up = site.asked("mail.example/revoke");
        ["renew-2", "access-2"].iter().all(|token| given_up.iter().any(|asked| asked.body.contains(token)))
    })
    .await;
    assert_eq!(standing(&core, "mail").await.state, SignInState::Disconnected);
}

#[tokio::test]
async fn a_token_that_nobody_uses_is_renewed_before_its_end() {
    let folder = Folder::new();
    // It ends within five minutes of its sign-in, after which the core waits a minute at least.
    let (_desk, site, core) = stage(&folder, 200).await;
    save(&core, server("mail")).await;
    let open = start(&core, "mail", None).await;
    assert_eq!(get(&back(&open, "mail")).await, 200);
    assert_eq!(site.asked("grant_type=refresh_token").len(), 0);
    // The next core tried nothing yet.
    core.stop().await;
    let core = Core::start_with(&folder, [("BOITE_WEB", site.address.clone())]).await;
    soon("the token is another one", async || site.asked("refresh_token=renew-1").len() == 1).await;
    soon("its end is another one", async || {
        standing(&core, "mail").await.expires_at.is_some_and(|end| end.0 > api::Time::now().0 + 3_000_000)
    })
    .await;
}
