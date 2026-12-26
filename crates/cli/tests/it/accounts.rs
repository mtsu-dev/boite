//! Who pays: accounts with a folder of their own, and sign-ins played by scripts. No test signs in anywhere.

#[cfg(unix)]
mod known;
#[cfg(unix)]
mod linked;
mod share;

use crate::{
    core::{Core, Folder, script, sh},
    problems::problems,
    providers::{alone, describe},
};
use api::{
    AccountId, Empty,
    accounts::{self, Account, AccountStatus, Login, LoginState, QuotaStatus},
    providers::Probed,
    terminals::{self, Exited, Printed, WriteParams},
    turns::TurnStatus,
};
use serde_json::{Value, json};
use std::{fs, path::Path};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

/// An agent whose login is `auth.json` in the folder that `HERMES_HOME` names.
fn agent(folder: &Folder, id: &str, more: Value) {
    let system = std::env::consts::OS;
    let profile = json!({
        "executable": [{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }],
        "env": { "BOITE_ECHO_MODELS": "small" },
        "isolation": { "HERMES_HOME": "{isolationDir}" },
    });
    let mut file = json!({
        "auth": { "kind": "oauth-cli", "session": ["auth.json"] },
        "profiles": { system: profile },
    });
    for (name, value) in more.as_object().unwrap() {
        file[name] = value.clone();
    }
    describe(folder, id, json!([]), file);
}

pub async fn add(core: &Core, provider: &str, own: bool) -> Account {
    let label = " Work ".into();
    let params =
        accounts::AddParams { provider_id: provider.into(), label, use_default_location: !own, antigravity_cli: None };
    core.call::<accounts::Add>(params).await
}

async fn list(core: &Core) -> Vec<Account> {
    core.call::<accounts::List>(Empty {}).await
}

fn of(account_id: AccountId) -> accounts::Named {
    accounts::Named { account_id }
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

#[tokio::test]
async fn an_account_of_its_own_has_what_the_person_has() {
    let folder = Folder::new();
    let person = folder.path().join("home").join(".hermes");
    fs::create_dir_all(person.join("skills/one")).unwrap();
    let config =
        |home: &Path| format!("skills = {}\n# {0:?} or {}", home.join("skills").display(), sh(&home.join("skills")));
    fs::write(person.join("config"), config(&person)).unwrap();
    fs::write(folder.path().join("home/.hermes.json"), r#"{"servers":{"a":1},"secret":"mine"}"#).unwrap();
    agent(
        &folder,
        "sharer",
        json!({
            "shared": [{ "variable": "HERMES_HOME", "paths": ["config", "skills", "absent"], "retarget": { "config": ["skills"] } }],
            "sharedKeys": [{ "variable": "HERMES_HOME", "path": "state.json", "home": "~/.hermes.json", "keys": ["servers"] }],
            "seedFiles": { "settings/first": "seed" },
        }),
    );
    let mut core = alone(&folder).await;
    assert!(!list(&core).await.is_empty(), "nothing can sign it in, so its own login is there, whatever it is worth");

    let account = add(&core, "sharer", true).await;
    assert_eq!((&*account.label, account.status), ("Work", AccountStatus::Unauthenticated));
    let own = Path::new(account.isolation_dir.as_ref().unwrap()).to_path_buf();
    assert_eq!(read(own.join("config")), config(&own));
    assert_eq!(read(own.join("settings/first")), "seed");
    assert!(own.join("skills/one").exists() && !own.join("absent").exists());
    let state = || serde_json::from_str::<Value>(&read(own.join("state.json"))).unwrap();
    assert_eq!(state(), json!({ "servers": { "a": 1 } }), "and nothing else of that file");

    // Somebody signed in with the agent itself, outside Boite.
    fs::write(own.join("auth.json"), "{}").unwrap();
    let check = accounts::CheckParams { account_id: account.id, refresh: false };
    assert_eq!(core.call::<accounts::Check>(check).await.status, AccountStatus::Ok);

    // The agent writes its own state, the person changes theirs, and the next start of the agent has both.
    fs::write(own.join("state.json"), r#"{"servers":{"a":1},"mine":true}"#).unwrap();
    fs::write(folder.path().join("home/.hermes.json"), r#"{"servers":{"a":1,"b":2}}"#).unwrap();
    fs::remove_file(person.join("config")).unwrap();
    let params = json!({ "providerId": "sharer", "accountId": account.id });
    core.ask::<api::providers::Probe>(params).await;
    assert_eq!(state(), json!({ "servers": { "a": 1, "b": 2 }, "mine": true }));
    assert!(!own.join("config").exists());

    let renamed = accounts::RenameParams { account_id: account.id, label: "Home".into() };
    assert_eq!(core.call::<accounts::Rename>(renamed.clone()).await.label, "Home");
    let nameless = accounts::RenameParams { label: "  ".into(), ..renamed };
    assert!(core.client.call::<accounts::Rename>(&nameless).await.is_err());
    core.call::<accounts::Remove>(of(account.id)).await;
    core.hear::<accounts::Removed>(|event| event.account_id == account.id).await;
    assert!(!own.exists() && person.join("skills/one").exists(), "what it shared is the person's");
    core.stop().await;
}

#[tokio::test]
async fn a_subagent_of_another_agent_has_the_login_that_is_there() {
    let folder = Folder::new();
    let auth = json!({ "kind": "oauth-cli", "session": ["auth.json"], "optional": true });
    agent(&folder, "eager", json!({ "auth": auth }));
    let core = alone(&folder).await;
    let first = list(&core).await.into_iter().find(|one| one.provider_id == "eager").unwrap();
    assert_eq!((first.isolation_dir, first.status), (None, AccountStatus::Unknown));
    let other = add(&core, "eager", true).await;
    fs::write(Path::new(&other.isolation_dir.unwrap()).join("auth.json"), "{}").unwrap();
    let check = accounts::CheckParams { account_id: other.id, refresh: false };
    assert_eq!(core.call::<accounts::Check>(check).await.status, AccountStatus::Ok);
    let parent = core.thread(&folder).await.id;
    let models = core.ask::<api::team::ListModels>(json!({ "threadId": parent })).await;
    let offered = models.choices.iter().find(|choice| choice.provider_id == "eager").unwrap();
    assert_eq!(offered.account_id, other.id);
    core.stop().await;
}

#[tokio::test]
async fn the_hooks_of_a_person_are_counted_where_the_agent_reads_them() {
    let folder = Folder::new();
    let person = folder.path().join("home").join(".hermes");
    for inside in ["hooks", "plugins/one", "plugins/.cache"] {
        fs::create_dir_all(person.join(inside)).unwrap();
    }
    let hooks = |count| json!({ "hooks": { "Stop": [{ "hooks": vec![json!({}); count] }] } }).to_string();
    let odd = json!({ "hooks": { "PreToolUse": [{ "command": "x" }, { "hooks": [{}] }], "Stop": "x" } });
    let files = [
        ("hooks/a.json", odd.to_string()),
        ("hooks/b.json", hooks(2)),
        ("hooks/notes.md", hooks(4)),
        ("plugins/two.ts", hooks(0)),
    ];
    files.iter().for_each(|(path, text)| fs::write(person.join(path), text).unwrap());
    let can = json!({
        "approvals": true, "hooks": true, "checkpoint": false, "images": true, "planMode": false, "resume": true,
    });
    let from = json!([
        { "variable": "HERMES_HOME", "path": "hooks", "format": "events" },
        { "variable": "HERMES_HOME", "path": "plugins", "format": "modules" },
        { "path": "~/.claude/settings.json", "format": "events" },
    ]);
    let shared = json!([{ "variable": "HERMES_HOME", "paths": ["hooks", "plugins"] }]);
    agent(&folder, "hooked", json!({ "capabilities": can, "hookSources": from, "shared": shared }));
    let core = alone(&folder).await;
    add(&core, "hooked", true).await;
    let read = async || {
        let all = core.call::<api::hooks::Read>(Empty {}).await.providers;
        all.into_iter().find(|one| one.provider_id == "hooked").unwrap()
    };
    let told = read().await;
    let found: Vec<_> = told.sources.iter().map(|source| (&*source.path, source.count)).collect();
    let wanted = [("~/.hermes/hooks", Some(4)), ("~/.hermes/plugins", Some(2)), ("~/.claude/settings.json", None)];
    assert_eq!((told.runs_hooks, told.reports, &found[..]), (true, false, &wanted[..]));
    let [account] = &told.accounts[..] else { panic!("{told:?}") };
    assert_eq!((&*account.label, &account.problems[..]), ("Work", &[][..]));

    // A hook is no longer what it was.
    fs::write(person.join("hooks/b.json"), "{ not").unwrap();
    let told = read().await;
    assert_eq!((told.accounts[0].problems.len(), &*told.sources[0].path), (0, "~/.hermes/hooks/b.json"));
    assert!(told.sources[0].error.as_ref().unwrap().contains("not valid JSON"), "{told:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_program_signs_someone_in() {
    let folder = Folder::new();
    let signs = script(
        &folder.path().join("signs"),
        r#"
        echo "Terms: https://agent.example/terms"
        printf '\033[1mOpen:https://agent.example/oauth?state=1\033[0m\n' >&2
        read code
        test "$code" = right || { echo "Wrong code"; exit 3; }
        echo "$PLACE" > "$1/auth.json"
        echo Welcome"#,
    );
    let login = json!({ "command": [signs, "{isolationDir}"], "env": { "PLACE": "{isolationDir}" } });
    agent(&folder, "signer", json!({ "login": login }));
    let mut core = alone(&folder).await;
    let all = list(&core).await;
    assert!(all.iter().all(|account| account.provider_id != "signer"), "it waits to be signed in");
    let default = add(&core, "signer", false).await;
    let refused = core.client.call::<accounts::SignIn>(&of(default.id)).await.unwrap_err();
    assert!(refused.message.contains("outside Boite"), "{}", refused.message);

    let id = add(&core, "signer", true).await.id;
    core.call::<accounts::SignIn>(of(id)).await;
    let link = |login: &Login| login.url.as_ref().is_some_and(|url| url == "https://agent.example/oauth?state=1");
    core.hear::<Login>(|login| login.output.ends_with("state=1") && link(login)).await;
    assert!(core.client.call::<accounts::SignIn>(&of(id)).await.is_err(), "one at a time");
    assert!(link(&core.call::<accounts::SignIns>(Empty {}).await[0]));
    let input = |text: &str| accounts::InputParams { account_id: id, text: text.into() };
    core.call::<accounts::SignInInput>(input("wrong")).await;
    let failed = core.hear::<Login>(|login| login.state == LoginState::Failed).await;
    assert_eq!((&*failed.output, failed.exit_code), ("Wrong code", Some(3)));
    let known = problems(&core).await;
    assert!(known.contains(&("accounts/account.login.failed".into(), Some("signer".into()))), "{known:?}");

    core.call::<accounts::SignIn>(of(id)).await;
    core.call::<accounts::SignInInput>(input("right")).await;
    let account = core.hear::<accounts::Updated>(|event| event.0.status == AccountStatus::Ok).await.0;
    assert!(account.login_revision.is_some());
    assert_eq!(core.hear::<Login>(|login| login.state != LoginState::Running).await.state, LoginState::Done);
    core.hear::<Probed>(|event| event.account_id == id && event.sign_in == Some(true)).await;
    let own = account.isolation_dir.unwrap();
    assert_eq!(read(Path::new(&own).join("auth.json")).trim(), own);

    core.call::<accounts::SignIn>(of(id)).await;
    core.call::<accounts::CancelSignIn>(of(id)).await;
    assert!(core.call::<accounts::SignIns>(Empty {}).await.is_empty(), "it is over once the answer is there");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_draws_its_sign_in_does_so_in_a_terminal() {
    let folder = Folder::new();
    let signs = script(
        &folder.path().join("signs"),
        r#"
        printf 'Code? '
        read code
        test "$code" = right && echo "$PLACE" > "$HERMES_HOME/auth.json"
        echo "over in $(pwd -W 2> /dev/null || pwd)""#,
    );
    let login = json!({ "command": [signs, "it's"], "terminal": true, "env": { "PLACE": "{isolationDir}" } });
    agent(&folder, "drawer", json!({ "login": login }));
    let mut core = alone(&folder).await;
    let account = add(&core, "drawer", true).await;
    let (id, own) = (account.id, account.isolation_dir.unwrap());
    // A shell tells where it is without the links on the way.
    let places = [Path::new(&own), &host::real(Path::new(&own)).unwrap()].map(|path| format!("over in {}", sh(path)));
    let refused = core.client.call::<accounts::SignIn>(&of(id)).await.unwrap_err();
    assert!(refused.message.contains("no login command"), "{}", refused.message);

    for (code, status) in [("wrong", AccountStatus::Unauthenticated), ("right", AccountStatus::Ok)] {
        let size = accounts::SignInTerminalParams { account_id: id, cols: 200, rows: 24 };
        let shell = core.call::<accounts::SignInTerminal>(size).await;
        assert_eq!((shell.id.to_string(), &shell.cwd), (format!("login:{id}"), &own));
        core.call::<terminals::Write>(WriteParams { id: shell.id, data: format!("{code}\r") }).await;
        let mut screen = shell.output;
        core.hear::<Printed>(|event| {
            screen += &event.data;
            places.iter().any(|place| screen.contains(place))
        })
        .await;
        core.call::<terminals::Write>(WriteParams { id: shell.id, data: "exit\r".into() }).await;
        core.hear::<Exited>(|event| event.id == shell.id).await;
        if status == AccountStatus::Ok {
            let updated = core.hear::<accounts::Updated>(|event| event.0.status == status).await.0;
            assert!(updated.login_revision.is_some());
            core.hear::<Probed>(|event| event.account_id == id && event.sign_in == Some(true)).await;
        }
        assert_eq!(list(&core).await.iter().find(|one| one.id == id).unwrap().status, status);
    }

    let size = accounts::SignInTerminalParams { account_id: id, cols: 80, rows: 24 };
    let shell = core.call::<accounts::SignInTerminal>(size).await;
    core.call::<accounts::Remove>(of(id)).await;
    let gone = core.client.call::<terminals::Write>(&WriteParams { id: shell.id, data: "x".into() }).await;
    assert!(gone.is_err() && !Path::new(&own).exists(), "its shell goes with it");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_signs_someone_in_itself() {
    let folder = Folder::new();
    // The browser of the person came back to an address of this machine, where the agent listens.
    let agent_listens = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = agent_listens.local_addr().unwrap().port();
    let acp = script(
        &folder.path().join("acp"),
        &format!(
            r#"
        read hello; echo 'Starting up'; echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'
        read authenticate
        case "$authenticate" in *'"methodId":"web"'*) ;; *) exit 1;; esac
        echo "https://agent.example/auth?redirect_uri=http%3A%2F%2F127.0.0.1%3A{port}%2Fback" >&2
        read nothing"#
        ),
    );
    let codex = script(
        &folder.path().join("codex"),
        r#"
        read hello; echo '{"id":1,"result":{}}'
        read initialized; read start
        case "$start" in
            *account/read*) echo '{"id":2,"result":{"account":{"email":"me@example.com"}}}'; read nothing; exit;;
        esac
        echo '{"id":2,"result":{"loginId":"a","verificationUrl":"https://agent.example/device","userCode":"AB-12"}}'
        if [ -e "$HERMES_HOME/auth.json" ]; then echo 'ERROR no plugins' >&2; exit 3; fi
        echo '{}' > "$HERMES_HOME/auth.json"
        echo '{"method":"account/login/completed","params":{"loginId":"a","success":true,"error":null}}'
        read nothing"#,
    );
    let played = |program: &Path| {
        let profile = json!({
            "executable": [{ "kind": "file", "value": program }], "isolation": { "HERMES_HOME": "{isolationDir}" },
        });
        json!({ std::env::consts::OS: profile })
    };
    let login = json!({ "acp": { "methodId": "web" } });
    agent(&folder, "talker", json!({ "protocol": "acp", "login": login, "profiles": played(&acp) }));
    let login = json!({ "command": ["unused"] });
    agent(&folder, "coder", json!({ "protocol": "codex-appserver", "login": login, "profiles": played(&codex) }));
    let mut core = alone(&folder).await;

    let id = add(&core, "talker", true).await.id;
    core.call::<accounts::SignIn>(of(id)).await;
    core.hear::<Login>(|login| login.account_id == id && login.url.is_some()).await;
    let input = |text: String| accounts::InputParams { account_id: id, text };
    let elsewhere = input("http://127.0.0.1:1/back?code=1".into());
    assert!(core.client.call::<accounts::SignInInput>(&elsewhere).await.is_err());
    let hears = async {
        let (stream, _) = agent_listens.accept().await.unwrap();
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
        line
    };
    let back = input(format!(" http://127.0.0.1:{port}/back?code=1 "));
    let (heard, _) = tokio::join!(hears, core.call::<accounts::SignInInput>(back));
    assert_eq!(heard.trim(), "GET /back?code=1 HTTP/1.1");
    core.call::<accounts::Remove>(of(id)).await;
    let failed = core.hear::<Login>(|login| login.state != LoginState::Running).await;
    assert!(failed.output.contains("cancelled"), "{}", failed.output);

    let id = add(&core, "coder", true).await.id;
    core.call::<accounts::SignIn>(of(id)).await;
    let code = core.hear::<Login>(|login| login.account_id == id && login.url.is_some()).await;
    assert_eq!(
        (&*code.output, &*code.url.unwrap()),
        ("https://agent.example/device\nAB-12", "https://agent.example/device")
    );
    core.hear::<Login>(|login| login.state == LoginState::Done).await;

    core.call::<accounts::SignIn>(of(id)).await;
    let ended = |login: &Login| {
        let shows = login.url.is_none() || login.output.contains("AB-12");
        assert!(login.state != LoginState::Running || shows, "its log took the place of the code: {}", login.output);
        login.state == LoginState::Failed
    };
    let failed = core.hear::<Login>(ended).await;
    assert_eq!(failed.output, "Codex closed during sign-in (exit 3). Retry the connection.");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_says_how_its_account_is_doing() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let mine = |quotas: Vec<accounts::Quota>| {
        quotas.into_iter().find(|one| one.account_id == thread.account_id.to_string()).unwrap()
    };
    assert_eq!(
        mine(core.call::<accounts::Quotas>(accounts::QuotasParams::default()).await).status,
        QuotaStatus::Unsupported
    );
    core.prompt(thread.id, "/used 42").await;
    // Whoever runs the tests may have accounts of other agents, which are told as well.
    let its = thread.account_id.to_string();
    let is_read = |one: &accounts::Quota| one.account_id == its && one.status == QuotaStatus::Ready;
    let quota = mine(core.hear::<accounts::QuotasUpdated>(|told| told.0.iter().any(is_read)).await.0);
    assert_eq!((quota.status, quota.limits.windows[0].used_percent), (QuotaStatus::Ready, 42.0));

    assert_eq!(core.call::<accounts::Threads>(of(thread.account_id)).await.count, 1);
    // The limits are told while the turn still runs.
    core.rests(thread.id).await;
    let turn = core.prompt(thread.id, "/slow 300\none two three").await;
    let refused = core.client.call::<accounts::Remove>(&of(thread.account_id)).await.unwrap_err();
    assert!(refused.message.contains("is running a turn"), "{}", refused.message);
    core.finished(turn.id).await;

    let turn = core.prompt(thread.id, "/signout").await;
    let account = core.hear::<accounts::Updated>(|event| event.0.id == thread.account_id).await.0;
    assert_eq!(account.status, AccountStatus::Unauthenticated);
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Error);
    let check = |refresh| accounts::CheckParams { account_id: thread.account_id, refresh };
    assert_eq!(core.call::<accounts::Check>(check(false)).await.status, AccountStatus::Unauthenticated);
    assert_eq!(core.call::<accounts::Check>(check(true)).await.status, AccountStatus::Ok);
    core.stop().await;

    let core = Core::start(&folder).await;
    assert_eq!(
        mine(core.call::<accounts::Quotas>(accounts::QuotasParams::default()).await).limits.windows[0].used_percent,
        42.0
    );
    core.call::<accounts::Remove>(of(thread.account_id)).await;
    core.stop().await;
    let core = Core::start(&folder).await;
    assert!(list(&core).await.iter().all(|account| account.provider_id != "echo"), "it stays away");
    core.stop().await;
}
