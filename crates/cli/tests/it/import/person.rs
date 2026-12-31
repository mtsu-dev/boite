//! What a person chose and set up there comes too.

use super::{ACCOUNT, Before, kept::a_mochi, logged};
use crate::{
    core::{Core, Folder, install, write},
    devices::Phone,
};
use api::{
    AccountId, Empty, Time, accounts,
    announcements::{List, MarkRead, State, Translate},
    brain,
    core::Principal,
    devices, group, mcp,
    mochis::{self, Standing},
    projects, settings, talk, threads, whips, windows, workflows,
};
use client::Client;
use rusqlite::params;
use serde_json::{Value, json};

/// The link that leads an agent to the rules of a person is of this Boite now, and so is the file that waits beside it.
#[tokio::test]
async fn a_file_that_a_link_replaced_there_comes_back_here() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let (rules, profile) = (folder.path().join("rules"), folder.path().join("home").join(".claude"));
    let [link, aside] = ["CLAUDE.md", "CLAUDE.md.boite-backup-1"].map(|name| profile.join(name));
    write(&rules, "AGENTS.md", "Always say please.\n");
    write(&profile, "CLAUDE.md.boite-backup-1", "Mine.\n");
    host::link_file(&rules.join("AGENTS.md"), &link).unwrap();
    let config = |is_global: bool| json!({ "path": rules, "enabled": true, "globalInstructions": is_global });
    before.keep("brain", &config(true));
    let ours = json!({ "path": link, "source": rules.join("AGENTS.md"), "backup": aside });
    before.keep("brain.links", &json!([ours]));
    before.keep("brain.lastSync", &json!(5));
    before.keep("brain.pullError", &json!("There is no network."));
    before.left();

    let core = Core::start(&folder).await;
    let status = core.call::<brain::Get>(Empty {}).await;
    let claude = status.links.iter().find(|link| link.name == "Claude Code").unwrap();
    assert_eq!(claude.state, brain::LinkState::Linked, "it is not one that a person made");
    assert_eq!((status.last_sync, &status.problems[..]), (Some(Time(5)), &["There is no network.".to_string()][..]));
    let links = core.ask::<brain::Configure>(config(false)).await.links;
    assert!(links.is_empty(), "{links:?}");
    assert_eq!(std::fs::read_to_string(&link).unwrap(), "Mine.\n");
    assert!(!aside.exists());
    core.stop().await;
}

#[tokio::test]
async fn a_phone_and_what_a_person_chose_come_too() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let last = before.thread(1, 500);
    before.keep("group:sessions", &json!({ "ses_00000000000000000002": format!("core:{}", "0".repeat(64)) }));
    for (id, token) in [("ses_00000000000000000001", "a token of a browser"), ("ses_00000000000000000002", "a machine")]
    {
        let sql = "INSERT INTO sessions VALUES (?1, ?2, 'Browser', '1', 1, 2, 'owner')";
        before.db.execute(sql, params![id, crate::devices::hex(token.as_bytes())]).unwrap();
    }

    before.keep("settings", &json!({ "listenOnLan": true, "asyncQuestions": false, "quotaOrder": [ACCOUNT] }));
    let shared = before.folder.to_string_lossy().into_owned();
    let pull = json!({ "onStartup": true, "intervalMinutes": 5 });
    let brain = json!({ "path": shared, "enabled": true, "autoPull": pull, "globalInstructions": true });
    before.keep("brain", &brain);
    before.keep("quota-accounts", &json!({ ACCOUNT: false }));
    let login = json!(["codex", shared]).to_string();
    before.keep("quota-reset-attempts", &json!({ login: { "requestId": "a-reset-under-way", "creditId": "credit" } }));
    before.keep("account:antigravity-cli", &json!("/somewhere/agy"));
    before.keep("provider-switches", &json!({ "echo": true, "claude": false }));
    before.keep("subscription-proxy-key", &json!(["not a key, but a secret word"]));
    std::fs::create_dir(before.folder.join("providers")).unwrap();
    std::fs::write(before.folder.join("providers/mine.json"), "{}").unwrap();
    // It ended while a person removed two of them, and only one was gone by then.
    for name in ["back", "gone"] {
        std::fs::write(before.folder.join(format!("providers/{name}.json.removing")), "{}").unwrap();
    }
    before.keep("provider-removed:gone.json", &json!(true));

    // What it installed, and an update that nobody wants.
    write(&before.folder, "agents/mine/releases/1.0.0/bin/mine", "a program");
    install(&before.folder, "mine", &["bin/mine"]);
    std::fs::write(before.folder.join("harness-updates.json"), r#"{ "skipped": { "mine": "1.1.0" } }"#).unwrap();

    // Somebody had a look at this core first: it has an account of its own.
    Core::start(&folder).await.stop().await;
    let core = before.taken_over(&folder, last).await;
    assert!(Client::connect(&core.url, "a token of a browser", "browser").await.is_ok());
    assert!(Client::connect(&core.url, "a machine", "boite").await.is_err());
    let known = core.call::<devices::List>(Empty {}).await;
    assert_eq!(known.iter().map(|device| &*device.client.name).collect::<Vec<_>>(), ["Browser"]);

    let settings = core.call::<settings::Get>(Empty {}).await;
    assert!(!settings.async_questions && !settings.listen_on_lan, "one was chosen, the other waits for a person");
    let account =
        core.call::<accounts::List>(Empty {}).await.into_iter().find(|one| one.provider_id == "echo").unwrap();
    assert_ne!(account.id, ACCOUNT.parse::<AccountId>().unwrap(), "it has another name here");
    assert_eq!(json!(settings.quota_order), json!([account.id]));
    let kept = "SELECT data FROM documents WHERE id = ?1";
    let kept = |name: &str| folder.journal().query_row(kept, [name], |row| row.get::<_, String>(0)).unwrap();
    assert_eq!(kept("limits.off"), json!([account.id]).to_string());
    assert_eq!(kept("account:antigravity-cli"), json!("/somewhere/agy").to_string());
    let attempt = "SELECT data FROM documents WHERE data ->> '$.name' = 'a-reset-under-way'";
    let attempt = folder.journal().query_row(attempt, [], |row| row.get::<_, String>(0)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&attempt).unwrap()["credit"], "credit", "it goes on under its name");
    assert_eq!(serde_json::from_str::<Value>(&kept("providers")).unwrap()["claude"], false);
    let is_here = ["mine", "back", "gone"].map(|name| folder.data().join(format!("providers/{name}.json")).exists());
    assert_eq!(is_here, [true, true, false]);
    let mine = folder.data().join("agents/mine");
    assert_eq!(std::fs::read(mine.join("current/bin/mine")).unwrap(), b"a program");
    assert!(mine.join("releases/1.0.0/.install-complete.json").exists());
    assert!(before.folder.join("agents/mine/releases/1.0.0/bin/mine").exists());
    assert_eq!(serde_json::from_str::<Value>(&kept("updates")).unwrap()["mine"]["skipped"], "1.1.0");
    let brain = core.call::<brain::Get>(Empty {}).await;
    assert_eq!(json!(brain.config), json!({ "path": shared, "enabled": true }), "its links wait for a person");
    assert!(brain.links.is_empty());
    core.call::<devices::Revoke>(devices::RevokeParams { session_id: known[0].id }).await;
    core.stop().await;

    // The log is of the core, and has no word of a person.
    let log = logged(&folder);
    assert!(log.contains("listenOnLan") && log.contains("subscription-proxy-key stays there"), "{log}");
    assert!(log.contains("brain.globalInstructions, brain.autoPull"), "{log}");
    assert!(!log.contains("secret word"), "{log}");

    let next = before.thread(2, 1);
    let core = before.taken_over(&folder, next).await;
    assert_eq!(core.call::<devices::List>(Empty {}).await.len(), 0, "one that was sent away here stays away");
    core.stop().await;
}

/// Two cores that are one machine would be a fault, so this one is that machine only for whoever asked for it.
#[tokio::test]
async fn the_machine_itself_comes_when_that_is_asked() {
    let folders = [Folder::new(), Folder::new(), Folder::new()];
    let before = Before::new(&folders[0]);
    // The key as the old core writes it: 32 bytes, without the public half that goes with them.
    let (own, other) = (Phone::new(), Phone::new());
    std::fs::write(before.folder.join("coordination-key.pem"), own.pem()).unwrap();
    let from = before.folder.to_string_lossy().into_owned();
    let home = || group::NameParams { name: "Home".into() };
    let core = Core::start_as(&folders[0], &["--import", &from], []).await;
    assert_ne!(core.call::<group::Create>(home()).await.own, own.core_id());
    core.stop().await;

    // The list of a group is written the same in both.
    let core = Core::start_as(&folders[1], &["--import", &from, "--take-identity"], []).await;
    let first = core.call::<group::Create>(home()).await;
    assert_eq!(first.own, own.core_id());
    let link = core.call::<group::AddDevice>(Empty {}).await.url;
    let phone = Phone::new();
    let grant = link.split_once("?grant=").unwrap().1.split_once('#').unwrap().0;
    Client::open(&core.url, &phone.offer(grant)).await.unwrap();
    core.stop().await;
    let list = "SELECT data FROM documents WHERE id = 'group'";
    let list = folders[1].journal().query_row(list, [], |row| row.get::<_, String>(0)).unwrap();
    let list = serde_json::from_str::<Value>(&list).unwrap();
    before.keep("group", &list);
    let link = json!({ "coreId": other.core_id(), "name": "Shed", "url": "https://shed.example", "readThreads": true,
        "publicKey": other.public_pem() });
    before.keep(
        "coordination:peers",
        &json!([link, { "coreId": own.core_id(), "name": "Forged", "url": "https://a.example",
        "publicKey": other.public_pem() }]),
    );

    let core = Core::start_as(&folders[2], &["--import", &from, "--take-identity"], []).await;
    let (_, welcome, _) = Client::open(&core.url, &phone.proof(&own.core_id(), Time::now())).await.unwrap();
    assert_eq!(welcome.principal, Principal::Session, "it is the machine that the phone knows");
    assert_eq!(core.call::<group::Get>(Empty {}).await.unwrap().id, first.id);
    let links = core.call::<talk::Peers>(Empty {}).await;
    assert_eq!(links.len(), 1, "{links:?}");
    assert_eq!((&links[0].core_id, links[0].read_threads), (&other.core_id(), Some(true)));
    core.stop().await;
}

/// It speaks for a machine, so it comes only when that does. Where there is one, there is no second.
#[tokio::test]
async fn the_operator_comes_with_the_machine() {
    let folders = [Folder::new(), Folder::new(), Folder::new()];
    let before = Before::new(&folders[0]);
    let (own, last) = (before.thread(1, 900), before.thread(2, 500));
    let id = a_mochi(&before, own);
    let sql = "UPDATE agent_entities SET data = json_set(data, '$.builtin', 'contacts') WHERE id = ?1";
    before.db.execute(sql, [&id]).unwrap();
    std::fs::write(before.folder.join("coordination-key.pem"), Phone::new().pem()).unwrap();
    let core = Core::start(&folders[2]).await;
    core.set(json!({ "contacts": true })).await;
    core.ask::<mochis::Ensure>(json!({ "kind": "contacts" })).await;
    core.stop().await;

    let from = before.folder.to_string_lossy().into_owned();
    let machine = ["--import", &from, "--take-identity"];
    let cases = [(&machine[..2], None), (&machine, Some(Standing::Active)), (&machine, Some(Standing::Archived))];
    for (folder, (how, standing)) in folders.iter().zip(cases) {
        let mut core = Core::start_as(folder, how, []).await;
        if !core.threads().await.iter().any(|thread| thread.id == last) {
            core.hear::<threads::Updated>(|updated| updated.0.read().unwrap().id == last).await;
        }
        let shown = core.call::<mochis::Get>(mochis::GetParams::default()).await;
        let found = shown.profiles.iter().find(|profile| profile.id.to_string() == id);
        assert_eq!(found.map(|profile| profile.own.status), standing, "{how:?}");
        core.stop().await;
    }
}

#[tokio::test]
async fn the_mcp_servers_come_with_their_keys_and_wait() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let last = before.thread(1, 500);
    let server = |id: &str, more: Value| {
        let mut server = json!({ "id": id, "name": id, "enabled": true, "scope": "projects",
            "projectIds": ["prj_00000000000000000001"], "env": {}, "headers": {}, "envKeys": [], "headerKeys": [],
            "secretEnvKeys": [], "secretHeaderKeys": [] });
        server.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        server
    };
    let notes = json!({ "transport": "stdio", "command": "sh", "args": [], "secretEnvKeys": ["KEY"] });
    let site = json!({ "transport": "http", "url": "https://site.example/mcp", "oauth": {} });
    before.keep("mcp:servers", &json!([server("notes", notes), server("site", site), { "id": "of another time" }]));
    let given = json!({ "notes": { "env": { "KEY": "hidden-4242" }, "headers": {} } });
    // It ended while it wrote the next ones, which count from then on.
    std::fs::write(before.folder.join("mcp-secrets.json"), "{}").unwrap();
    std::fs::write(before.folder.join("mcp-secrets.pending.json"), given.to_string()).unwrap();
    before.keep("mcp:secrets-pending", &json!(true));
    let grant = json!({ "url": "https://site.example/mcp", "issuer": "https://site.example",
        "tokenEndpoint": "https://site.example/token", "resource": "https://site.example/mcp",
        "clients": { "https://site.example": { "clientId": "boite", "authMethod": "none", "source": "dcr" } },
        "tokens": { "accessToken": "token-4242", "refreshToken": "again-4242", "expiresAt": 5, "scope": "read" } });
    std::fs::write(before.folder.join("mcp-oauth.json"), json!({ "site": grant }).to_string()).unwrap();

    let core = before.taken_over(&folder, last).await;
    let servers = core.call::<mcp::List>(Empty {}).await.servers;
    let project = core.call::<projects::List>(Empty {}).await.pop().unwrap();
    assert_eq!(
        servers.iter().map(|one| (&*one.id, one.enabled)).collect::<Vec<_>>(),
        [("notes", false), ("site", false)]
    );
    assert_eq!(servers[0].project_ids, [project.id]);
    let site = core.call::<mcp::Standing>(api::ById { id: "site".into() }).await;
    assert_eq!(site.state, mcp::SignInState::Connected);
    let opens = std::fs::read_to_string(folder.data().join("mcp.json")).unwrap();
    assert!(["hidden-4242", "again-4242"].iter().all(|key| opens.contains(key)));
    core.call::<mcp::Remove>(api::ById { id: "notes".into() }).await;
    core.stop().await;

    let next = before.thread(2, 1);
    let core = before.taken_over(&folder, next).await;
    assert_eq!(core.call::<mcp::List>(Empty {}).await.servers.len(), 1, "one that was removed here stays away");
    core.stop().await;
}

/// The programs whose windows a project's agents may look at, the plans it keeps, and the cracks of the whip.
#[tokio::test]
async fn what_a_project_allows_and_keeps_comes_too() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 500);
    let project = "prj_00000000000000000001";
    let tables = "CREATE TABLE window_allowlist (project_id, path, process, added_at);
        CREATE TABLE workflow_templates (id, project_id, name, created_at, updated_at, data);
        CREATE TABLE whips (at, thread_id, title, project_id, provider_id, model);
        INSERT INTO whips VALUES (5, NULL, NULL, NULL, NULL, NULL);";
    before.db.execute_batch(tables).unwrap();
    let sql = "INSERT INTO window_allowlist VALUES (?1, ?2, 'editor', ?3)";
    for (at, path) in [(7, json!("/usr/bin/editor")), (8, json!(null))] {
        before.db.execute(sql, params![project, path.as_str(), at]).unwrap();
    }
    let plan = json!({ "name": "Nightly", "steps": [{ "id": "one", "task": "look" }] });
    let kept =
        json!({ "id": "wft_1", "projectId": project, "name": "Nightly", "plan": plan, "createdAt": 5, "updatedAt": 6 });
    let sql = "INSERT INTO workflow_templates VALUES ('wft_1', ?1, 'Nightly', 5, 6, ?2)";
    before.db.execute(sql, params![project, kept.to_string()]).unwrap();
    before.left();

    let core = Core::start(&folder).await;
    let allowed = core.ask::<windows::Allowlist>(json!({ "projectId": project })).await;
    assert_eq!(json!(allowed.apps), json!([{ "path": "/usr/bin/editor", "process": "editor", "addedAt": 7 }]));
    let plans = core.ask::<workflows::ListTemplates>(json!({ "threadId": thread })).await;
    assert_eq!((plans.len(), &*plans[0].name, plans[0].updated_at), (1, "Nightly", Time(6)));
    assert_eq!(core.ask::<whips::Stats>(json!({ "edges": [0, 10] })).await.total, 1);
    core.stop().await;
    assert!(logged(&folder).contains("a program that a project allows stays there: "));
}

/// What the older Boite told of this version is read once, and a title model says it in the language of the person.
#[tokio::test]
async fn the_news_of_a_version_come_with_what_was_read_there() {
    let folder = Folder::new();
    let before = Before::new(&folder);
    let last = before.thread(1, 500);
    let note = |version: &str| {
        let en = json!([{ "heading": "Activity", "changes": ["News now appears below finished threads."] }]);
        json!({ "version": version, "at": "2026-12-04", "text": { "en": en }, "read": false })
    };
    let ours = env!("CARGO_PKG_VERSION").to_string();
    let item = json!({ "id": "news", "at": "2026-01-02", "text": { "en": { "title": "a", "body": "b" } } });
    let news = json!({ "versions": [note(&ours), note("1.0.0"), { "version": "no version" }], "items": [item],
        "read": ["news"], "fetchedAt": Time::now(), "attemptedAt": Time::now(), "error": null });
    std::fs::write(before.folder.join("announcements.json"), news.to_string()).unwrap();

    let core = before.taken_over(&folder, last).await;
    let seen = |state: &State| {
        let notes = state.versions.iter().flatten().map(|note| (note.note.version.clone(), note.current, note.read));
        (notes.collect::<Vec<_>>(), state.items.iter().map(|item| item.read).collect::<Vec<_>>())
    };
    let known = |read: bool| (vec![(ours.clone(), true, read), ("1.0.0".into(), false, true)], vec![true]);
    assert_eq!(seen(&core.call::<List>(Empty {}).await), known(false));
    let mark = |undo: bool| json!({ "ids": [format!("version:{ours}"), "version:1.0.0"], "undo": undo });
    assert_eq!(seen(&core.ask::<MarkRead>(mark(false)).await), known(true));
    assert_eq!(seen(&core.ask::<MarkRead>(mark(true)).await), known(false), "only that one is news again");

    let french = |version: &str| json!({ "version": version, "locale": "fr" });
    let refused = core.refused::<Translate>(french(&ours)).await;
    assert_eq!(refused.message, "No title model is available for translation", "the test agent is asked by name only");
    core.set(json!({ "titleModel": { "providerId": "echo", "model": "echo" } })).await;
    let said = core.ask::<Translate>(french(&ours)).await;
    assert_eq!(json!(said), note(&ours)["text"]["en"], "it has one language");
    let refused = core.refused::<Translate>(french("2.0.0")).await;
    assert_eq!(
        (&*refused.message, refused.data),
        ("version must name an installed note", Some(json!({ "field": "version" })))
    );
    let german = core.refused::<Translate>(json!({ "version": ours, "locale": "de" })).await;
    assert_eq!(german.message, "announcements.translate: locale must be fr");
    core.stop().await;
}
