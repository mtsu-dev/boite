//! What an account of its own has from the person, and what it had before that.

use super::{add, agent, list, read};
use crate::{
    core::{Core, Folder},
    providers::{alone, describe},
};
use api::{Empty, accounts::AccountStatus, hooks};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// What is in a folder under a name that nobody chose.
fn aside(folder: &Path, name: &str) -> Vec<String> {
    let names = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.filter(|found| found.starts_with(&format!("{name}.own-"))).collect()
}

/// `from an older Boite`, as it wrote it down.
const OLD: &str = "01fe187b91d12371d9721d29a98bd074d5e1ad0b6df38c9155abda2449b9e082";

#[tokio::test]
async fn what_an_account_had_of_its_own_is_kept_beside_what_it_shares() {
    let folder = Folder::new();
    let person = folder.path().join("home/.hermes");
    fs::create_dir_all(person.join("skills/one")).unwrap();
    fs::create_dir_all(person.join("deep/inner")).unwrap();
    fs::write(person.join("rules"), "of the person").unwrap();
    fs::write(person.join("old"), "from an older Boite").unwrap();
    fs::write(person.join("state.json"), r#"{"servers":{"a":1}}"#).unwrap();
    let can = json!({
        "approvals": true, "hooks": true, "checkpoint": false, "images": true, "planMode": false, "resume": true,
    });
    let shared = json!([{ "variable": "HERMES_HOME", "paths": ["skills", "rules", "old", "deep/inner"] }]);
    let keys = json!([{ "variable": "HERMES_HOME", "path": "state.json", "keys": ["servers"] }]);
    agent(&folder, "sharer", json!({ "capabilities": can, "shared": shared, "sharedKeys": keys }));
    let core = alone(&folder).await;
    let own = add(&core, "sharer", true).await.isolation_dir.unwrap();
    let own = Path::new(&own);
    // Looking at the hooks makes the folders ready, as the start of an agent does.
    let look = async || {
        let all = core.call::<hooks::Read>(Empty {}).await.providers;
        let told = all.into_iter().find(|one| one.provider_id == "sharer").unwrap();
        told.accounts[0].problems.iter().map(|missed| missed.message.clone()).collect::<Vec<_>>()
    };
    assert_eq!((look().await.len(), read(own.join("rules"))), (0, "of the person".into()));

    // As the Boite before this one left it: it knew of one copy, and the account wrote the rest itself.
    let mark = json!({ "links": [], "files": { "old": OLD }, "keys": {} });
    fs::write(own.join(".boite-shared.json"), mark.to_string()).unwrap();
    fs::remove_file(own.join("skills")).or_else(|_| fs::remove_dir(own.join("skills"))).unwrap();
    fs::create_dir_all(own.join("skills/mine")).unwrap();
    fs::write(own.join("rules"), "its own").unwrap();
    fs::write(own.join("state.json"), r#"{"servers":{"mine":1},"other":true}"#).unwrap();
    fs::remove_file(person.join("old")).unwrap();
    for _ in 0..2 {
        assert_eq!(look().await.len(), 0);
    }
    assert!(own.join("skills/one").exists() && !own.join("old").exists());
    assert_eq!(read(own.join("rules")), "of the person");
    let [skills, rules, state] = ["skills", "rules", "state.json"].map(|name| aside(own, name));
    assert_eq!([skills.len(), rules.len(), state.len()], [1, 1, 1], "and once is enough");
    assert!(own.join(&skills[0]).join("mine").exists());
    assert_eq!(read(own.join(&rules[0])), "its own");
    let parsed = |name: &str| serde_json::from_str::<Value>(&read(own.join(name))).unwrap();
    assert_eq!(parsed(&state[0]), json!({ "servers": { "mine": 1 } }));
    assert_eq!(parsed("state.json"), json!({ "servers": { "a": 1 }, "other": true }));

    // The account changes a copy that came from the person, who then takes theirs away: its version stays.
    fs::write(own.join("rules"), "changed").unwrap();
    fs::remove_file(person.join("rules")).unwrap();
    look().await;
    assert_eq!(read(own.join("rules")), "changed");

    // Nothing is written through a link that leads out of its folder.
    let outside = folder.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::remove_dir_all(own.join("deep")).unwrap();
    host::link_folder(&outside, &own.join("deep")).unwrap();
    let missed = look().await;
    assert!(missed.len() == 1 && missed[0].contains("outside the account directory"), "{missed:?}");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    assert!(!list(&core).await.is_empty());
    core.stop().await;
}

/// Pi reads the variable that names its folder in its own way. Where it is signed in, Boite says so, and what it has
/// there is shared.
#[tokio::test]
async fn the_folder_of_an_agent_is_the_one_that_it_reads() {
    let folder = Folder::new();
    let pi = folder.home().join("my pi");
    fs::create_dir_all(&pi).unwrap();
    for name in ["auth.json", "settings.json"] {
        fs::write(pi.join(name), "{}").unwrap();
    }
    let profile = json!({
        "executable": [{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }],
        "isolation": { "PI_CODING_AGENT_DIR": "{isolationDir}" },
    });
    let more = json!({
        "auth": { "kind": "oauth-cli", "session": ["auth.json"] },
        "shared": [{ "variable": "PI_CODING_AGENT_DIR", "paths": ["settings.json"] }],
        "profiles": { std::env::consts::OS: profile },
    });
    describe(&folder, "signer", json!([]), more);
    let root = if cfg!(windows) { "file:///" } else { "file://" };
    let address = format!("{root}{}", pi.to_string_lossy().replace('\\', "/").replace(' ', "%20"));
    // One that is not whole is in each folder that the agent works in, and this account may have a login there.
    for (set, status) in [("~/my pi", AccountStatus::Ok), (&address, AccountStatus::Ok), ("pi", AccountStatus::Unknown)]
    {
        let core = Core::start_with(&folder, [("PI_CODING_AGENT_DIR", set.to_string())]).await;
        assert_eq!(add(&core, "signer", false).await.status, status, "{set}");
        let own = add(&core, "signer", true).await.isolation_dir.unwrap();
        assert_eq!(Path::new(&own).join("settings.json").exists(), status == AccountStatus::Ok, "{set}");
        core.stop().await;
    }
}
