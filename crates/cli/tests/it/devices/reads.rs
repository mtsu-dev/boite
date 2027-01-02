//! What a device that was let in reads of this machine.

use super::{Phone, paired, paired_as};
use crate::core::{Core, Folder, git, write};
use api::{
    Method, Problem, browser, code,
    devices::{Pair, PairParams, Role},
    files, git as repository, panel_apps,
    projects::{self, Added},
    settings, threads, todos,
};
use client::Client;
use serde_json::{Value, json};
use std::{fs, path::Path};

pub async fn let_in(core: &Core) -> Client {
    let_in_as(core, Role::Device).await
}

async fn let_in_as(core: &Core, role: Role) -> Client {
    let link = core.call::<Pair>(PairParams { role }).await;
    Client::open(&core.url, &Phone::new().offer(&link.grant)).await.unwrap().0
}

async fn ask<M: Method>(phone: &Client, params: Value) -> Result<M::Answer, Problem> {
    phone.call::<M>(&serde_json::from_value(params).unwrap()).await
}

/// Why the device does not get it.
async fn kept<M: Method>(phone: &Client, params: Value) -> String {
    let refused = ask::<M>(phone, params.clone()).await.err();
    let refused = refused.unwrap_or_else(|| panic!("{} {params} was not refused", M::NAME));
    assert_eq!(refused.code, code::REFUSED, "{}", refused.message);
    refused.message
}

#[tokio::test]
async fn a_device_reads_the_work_of_a_conversation_and_no_key_in_it() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let project = folder.path().join("project");
    git(&project, &["init", "-q"]);
    for (name, text) in [
        ("a.txt", "one\n"),
        ("deploy.pem", "no key, and long enough to be known again\n"),
        ("drafts/e.txt", "a draft, and long enough to be known again\n"),
    ] {
        write(&project, name, text);
    }
    git(&project, &["add", "."]);
    git(&project, &["commit", "-qm", "first"]);
    // A key that became a note is still a key in the last commit.
    git(&project, &["mv", "deploy.pem", "notes.txt"]);
    for name in [".env", ".env.example", ".ssh/config", "server.key"] {
        write(&project, name, "token\n");
    }
    write(&project, "a.txt", "two\n");
    write(folder.path(), "beside.txt", "of somebody else\n");
    #[cfg(unix)]
    {
        // Its folder leads nowhere now, so nobody can say what the file was.
        git(&project, &["mv", "drafts/e.txt", "e.txt"]);
        let _ = fs::remove_dir_all(project.join("drafts"));
        std::os::unix::fs::symlink(project.join("nowhere"), project.join("drafts")).unwrap();
    }
    let thread = core.thread(&folder).await.id;
    let phone = let_in(&core).await;

    let of = |path: &str| json!({ "threadId": thread, "path": path });
    let diff = ask::<repository::Diff>(&phone, of("a.txt")).await.unwrap();
    assert_eq!((diff.old_text.as_deref(), diff.new_text.as_deref()), (Some("one\n"), Some("two\n")));
    ask::<repository::Status>(&phone, json!({ "threadId": thread })).await.unwrap();
    for path in ["a.txt", ".env.example", "notes.txt"] {
        ask::<files::Read>(&phone, of(path)).await.unwrap();
    }
    for path in [".env", ".ssh/config", "server.key", ".git/config"] {
        let why = kept::<files::Read>(&phone, of(path)).await;
        assert!(why.starts_with("a paired device does not read credential files"), "{why}");
        ask::<files::Read>(&core.client, of(path)).await.expect("the owner does");
    }
    for keys in [".git", ".ssh"] {
        assert!(kept::<files::List>(&phone, of(keys)).await.contains("credential files"));
    }
    let renamed = json!({ "threadId": thread, "path": "notes.txt", "oldPath": "deploy.pem" });
    for asked in [of("notes.txt"), renamed, of(".env")] {
        let why = kept::<repository::Diff>(&phone, asked).await;
        assert!(why.contains("credential files"), "{why}");
    }
    #[cfg(unix)]
    for asked in [of("e.txt"), json!({ "threadId": thread, "path": "e.txt", "oldPath": "drafts/e.txt" })] {
        let why = kept::<repository::Diff>(&phone, asked.clone()).await;
        assert!(why.contains("outside the thread's working directory"), "{why}");
        ask::<repository::Diff>(&core.client, asked).await.expect("the owner does");
    }
    let elsewhere = "leaves the thread's working directory";
    assert!(kept::<files::Read>(&phone, of("../beside.txt")).await.contains(elsewhere));
    assert!(kept::<repository::Diff>(&phone, of("../beside.txt")).await.contains(elsewhere));
    let earlier = json!({ "threadId": thread, "path": "a.txt", "ref": "HEAD~1" });
    let why = "git.diff: paired devices compare the working tree with HEAD only";
    assert_eq!(kept::<repository::Diff>(&phone, earlier).await, why);
    assert_eq!(
        kept::<files::Write>(&phone, json!({ "threadId": thread, "path": "a.txt", "text": "" })).await,
        "files.write is for the owner only"
    );
    core.stop().await;
}

#[tokio::test]
async fn a_device_adds_a_folder_of_work_and_none_that_holds_a_login() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let home = folder.home();
    for name in ["work/app", ".config/gh", ".worktrees/app", "keys/.aws/app"] {
        fs::create_dir_all(home.join(name)).unwrap();
    }
    fs::create_dir_all(folder.data().join("inside")).unwrap();
    let phone = let_in(&core).await;

    for (path, why) in [
        (folder.data().join("inside"), "a paired device does not add boite's data folder"),
        (home.clone(), "a paired device does not add the home folder"),
        (home.parent().unwrap().into(), "a paired device does not add the home folder"),
        (home.ancestors().last().unwrap().into(), "a paired device does not add the home folder"),
        (home.join(".config/gh"), "a paired device does not add a folder that holds keys or tokens"),
        (home.join(".config"), "a paired device does not add a folder that holds keys or tokens"),
        (home.join("keys/.aws/app"), "a paired device does not add a folder that holds keys or tokens"),
    ] {
        let refused = ask::<projects::Add>(&phone, json!({ "path": path })).await.unwrap_err();
        assert!(refused.message.starts_with(why), "{}: {}", path.display(), refused.message);
        let data = refused.data.unwrap();
        assert_eq!((&data["field"], &data["reason"]), (&json!("path"), &json!("device-kept")));
    }
    for name in ["work/app", ".worktrees/app"] {
        let path = home.join(name).to_string_lossy().into_owned();
        ask::<projects::Add>(&phone, json!({ "path": path })).await.unwrap();
        core.hear::<Added>(|added| Path::new(&added.0.path).ends_with(name)).await;
    }
    let refused = ask::<settings::Set>(&phone, json!({ "listenOnLan": true })).await.unwrap_err();
    assert_eq!(refused.message, "settings.set is for the owner only");
    core.stop().await;
}

/// What nobody may read has no name there either.
#[tokio::test]
async fn a_device_is_told_no_name_of_what_it_may_not_read() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let project = folder.path().join("project");
    for name in ["notes.txt", ".env", ".env.example", ".ssh/config", "deploy/server.key", "deploy/run.sh"] {
        write(&project, name, "token\n");
    }
    git(&project, &["init", "-q"]);
    let id = core.thread(&folder).await.project_id.unwrap();
    let phone = let_in(&core).await;
    let named = async |client: &Client, query: &str| {
        let asked = json!({ "projectId": id, "query": query });
        let mut files = ask::<projects::ListFiles>(client, asked).await.unwrap().files;
        files.sort();
        files
    };
    // The owner asks first, and what they were told is not kept for the device.
    let all = [".env", ".env.example", ".ssh/config", "deploy/run.sh", "deploy/server.key", "notes.txt"];
    assert_eq!(named(&core.client, "").await, all);
    assert_eq!(named(&phone, "").await, [".env.example", "deploy/run.sh", "notes.txt"]);
    assert_eq!(named(&core.client, "").await, all);
    for (query, files) in [(".env", &[".env.example"][..]), ("server", &[]), ("config", &[])] {
        assert_eq!(named(&phone, query).await, files, "{query}");
    }

    let home = folder.home();
    for name in ["work/app", "work/.aws/app", ".config/gh", ".config/app", ".ssh/old"] {
        fs::create_dir_all(home.join(name)).unwrap();
    }
    fs::create_dir_all(folder.data().join("inside")).unwrap();
    let at = |path: &Path| json!({ "path": path });
    let shown = async |client: &Client, path: &Path| {
        let shown = ask::<projects::Browse>(client, at(path)).await.unwrap();
        shown.directories.into_iter().map(|folder| folder.name).collect::<Vec<_>>()
    };
    let has = |names: &[String], name: &str| names.iter().any(|it| it == name);
    let (mine, theirs) = (shown(&core.client, &home).await, shown(&phone, &home).await);
    assert!(has(&mine, ".ssh") && has(&mine, ".config") && has(&mine, "work"), "{mine:?}");
    assert!(!has(&theirs, ".ssh") && has(&theirs, ".config") && has(&theirs, "work"), "{theirs:?}");
    assert_eq!(shown(&phone, &home.join(".config")).await, ["app"]);
    assert_eq!(shown(&phone, &home.join("work")).await, ["app"]);
    for path in [home.join(".ssh"), home.join("work/.aws/app"), home.join(".config/gh"), folder.data()] {
        let refused = ask::<projects::Browse>(&phone, at(&path)).await.unwrap_err();
        let data = refused.data.unwrap();
        assert_eq!((&data["field"], &data["reason"]), (&json!("path"), &json!("device-kept")), "{}", refused.message);
        ask::<projects::Browse>(&core.client, at(&path)).await.expect("the owner does");
    }
    core.stop().await;
}

/// The owner was told that no phone shows what they hide. A phone that started one has it, and no other phone does.
#[tokio::test]
async fn a_device_knows_no_incognito_conversation_but_its_own() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (phone, mut events) = paired_as(&core, "pwa").await;
    let other = paired(&core).await;
    let hidden = core.incognito("echo").await;
    let thread = hidden.id;
    core.turn(thread, "Say nothing of this").await;
    core.change(thread, json!({ "title": "A surprise" })).await;

    let edges = json!([0, api::Time::now().0 + 86_400_000]);
    let lists = [
        ("threads.list", json!({ "includeArchived": true })),
        ("threads.listChanges", json!({})),
        ("usage.history", json!({ "edges": edges })),
    ];
    let knows = async |client: &Client, thread: api::ThreadId| {
        let mut known = vec![];
        for (method, params) in &lists {
            let answer = client.raw(method, params).await.unwrap();
            if answer.to_string().contains(&thread.to_string()) {
                known.push(*method);
            }
        }
        known
    };
    let all = lists.each_ref().map(|(method, _)| *method);
    assert_eq!(knows(&core.client, thread).await, all);
    assert!(knows(&phone, thread).await.is_empty(), "{:?}", knows(&phone, thread).await);
    let past = phone.raw("usage.history", &lists[2].1).await.unwrap();
    assert_eq!(past["incognito"]["inputTokens"], 0, "nor how much there was: {past}");
    for (method, params) in [
        ("threads.get", json!({ "threadId": thread })),
        ("threads.subscribe", json!({ "threadId": thread })),
        ("threads.update", json!({ "threadId": thread, "title": "Mine" })),
        ("threads.archive", json!({ "threadId": thread })),
        ("threads.remove", json!({ "threadId": thread })),
        ("turns.start", json!({ "threadId": thread, "prompt": "Who is there?" })),
        ("usage.thread", json!({ "threadId": thread, "edges": edges })),
        ("files.read", json!({ "threadId": thread, "path": "a.txt" })),
        ("todos.list", json!({ "threadId": thread })),
    ] {
        let refused = phone.raw(method, &params).await.expect_err(method);
        assert_eq!((refused.code, refused.message), (code::NOT_FOUND, format!("unknown thread {thread}")), "{method}");
    }
    assert_eq!(core.row(thread).await.title, "A surprise");

    // The one it starts is there for it and for the owner.
    let asked = json!({ "projectId": hidden.project_id, "providerId": "echo", "accountId": hidden.account_id,
        "incognito": true, "subscribe": true });
    let own = ask::<threads::Create>(&phone, asked).await.unwrap().read().unwrap().id;
    let prompt = json!({ "threadId": own, "prompt": "Between us" });
    phone.raw("turns.start", &prompt).await.unwrap();
    core.next_end(own).await;
    assert_eq!((knows(&phone, own).await, knows(&core.client, own).await), (all.into(), all.into()));
    assert!(knows(&other, own).await.is_empty());
    // Its cards are those of the project of the drafts, which every conversation there has.
    let text = "Hide the present";
    core.ask::<todos::Add>(json!({ "threadId": thread, "text": text })).await;
    let cards = async |client: &Client| {
        let listed = ask::<todos::List>(client, json!({ "threadId": own })).await.unwrap();
        listed.into_iter().map(|todo| todo.text).collect::<Vec<_>>()
    };
    let theirs = ask::<todos::Add>(&phone, json!({ "threadId": own, "text": "Buy milk" })).await.unwrap();
    assert_eq!((cards(&core.client).await.len(), cards(&phone).await), (2, vec!["Buy milk".into()]));
    // A page that is pinned shows in all of them too.
    core.ask::<settings::Set>(json!({ "panelApps": true })).await;
    let page = json!({ "threadId": thread, "name": "Gifts", "mission": text, "html": "<b>1</b>" });
    let page = core.ask::<panel_apps::Create>(page).await.summary.id;
    core.ask::<panel_apps::Pin>(json!({ "threadId": thread, "id": page, "pinned": true })).await;
    let pages = json!({ "threadId": own });
    assert_eq!(core.ask::<panel_apps::List>(pages.clone()).await.len(), 1);
    assert!(ask::<panel_apps::List>(&phone, pages).await.unwrap().is_empty());
    ask::<panel_apps::Read>(&phone, json!({ "threadId": own, "id": page })).await.unwrap_err();
    // What it changes of a card stays for who had it, and what it wrote goes with it.
    core.ask::<todos::Update>(json!({ "threadId": thread, "todoId": theirs.id, "text": "Buy oats" })).await;
    assert_eq!(cards(&phone).await, ["Buy oats"]);
    core.ask::<threads::Remove>(json!({ "threadId": thread })).await;
    assert_eq!(cards(&core.client).await, ["Buy oats"]);
    phone.raw("threads.get", &json!({ "threadId": own })).await.unwrap();
    other.raw("threads.get", &json!({ "threadId": own })).await.unwrap_err();

    let told: Vec<_> = std::iter::from_fn(|| events.try_next()).collect();
    let of = |thread: api::ThreadId| told.iter().filter(move |it| it.text().contains(&thread.to_string()));
    assert_eq!(of(thread).map(|it| &*it.name).collect::<Vec<_>>(), Vec::<&str>::new());
    assert!(of(own).count() > 0);
    assert!(!told.iter().any(|it| it.text().contains(text)), "{told:?}");
    phone.raw("threads.remove", &json!({ "threadId": own })).await.unwrap();
    core.stop().await;
}

/// No tab is open, which is all that keeps either of them from it.
#[tokio::test]
async fn another_computer_of_the_owner_changes_who_a_tab_is_as_this_one_does() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let laptop = let_in_as(&core, Role::Owner).await;
    let thread = core.thread(&folder).await.id;
    let switch = json!({ "threadId": thread, "action": { "kind": "profile-switch", "profile": "default" } });
    let here = kept::<browser::Command>(&core.client, switch.clone()).await;
    assert_eq!(kept::<browser::Command>(&laptop, switch).await, here);
    core.stop().await;
}
