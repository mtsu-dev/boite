//! The folder of rules and skills of a person. Its home, and every profile a link could go to, is the test's own.

mod called;

use crate::{
    core::{Core, Folder, git, soon},
    mochis::born,
    team::alone,
};
use api::{
    Empty, Method, ThreadId,
    brain::{
        AutoPull, Commands, Config, Configure, Get, Harness, Link, LinkSkills, LinkSkillsParams, LinkState, Remedy,
        Status, Sync,
    },
    code,
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

const SKILL: &str = "---\nname: release\ndescription: \"Before a release: the list.\"\n---\n# Release\n";
const CALLED: &str =
    "---\nname: tidy\ndescription: >-\n  Tidy up\n  a page\ndisable-model-invocation: true\n---\nTidy this:";

fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

/// A folder with rules, a skill of each kind and one that makes no sense.
pub fn make(folder: &Folder) -> PathBuf {
    let root = folder.path().join("brain");
    write(
        &root,
        &[
            ("AGENTS.md", "Always say please.\n"),
            ("CLAUDE.md", "Only for Claude.\n"),
            ("skills/release/SKILL.md", SKILL),
            ("skills/release/examples/SKILL.md", "no skill"),
            ("skills/tidy/SKILL.md", CALLED),
            ("skills/wrong/SKILL.md", "# No heading\n"),
            ("skills/unsure/SKILL.md", &CALLED.replace("tidy", "unsure").replace("true", "\"true\"")),
        ],
    );
    root
}

pub fn config(root: &Path) -> Config {
    Config { path: Some(root.to_string_lossy().into_owned()), enabled: true, ..Config::default() }
}

/// What the agent of a conversation was started with.
pub fn told(folder: &Folder, thread: ThreadId) -> String {
    let sql = "SELECT data ->> '$.session.instructions' FROM runs WHERE id = ?1";
    folder.journal().query_row(sql, [thread.to_string()], |row| row.get(0)).unwrap()
}

/// The page of the brain says these in the language of the person: it knows them by what is held here.
#[tokio::test]
async fn a_folder_that_will_not_do_is_refused_in_words_the_interface_knows() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    for (path, is_relative) in [(PathBuf::from("notes"), true), (folder.path().join("nowhere"), false)] {
        let refusal = core.client.call::<Configure>(&config(&path)).await.unwrap_err();
        assert_eq!(refusal.code, code::INVALID_PARAMS);
        assert!(refusal.message.starts_with("brain.path"), "{}", refusal.message);
        assert_eq!(refusal.message.contains("absolute"), is_relative, "{}", refusal.message);
    }
    for minutes in [json!(-1), json!(0.5), json!(1441)] {
        let pull = json!({ "onStartup": true, "intervalMinutes": minutes });
        let config = json!({ "path": null, "enabled": false, "autoPull": pull });
        let refusal = core.client.raw(Configure::NAME, &config).await.unwrap_err();
        assert_eq!(refusal.code, code::INVALID_PARAMS);
        assert!(refusal.message.contains("intervalMinutes"), "{}", refusal.message);
    }
}

#[tokio::test]
async fn a_folder_tells_every_agent_its_rules_and_its_skills() {
    let folder = Folder::new();
    let (root, mut core) = (make(&folder), Core::start(&folder).await);
    let thread = core.thread(&folder).await.id;
    // What an agent was started with is known while it lives.
    core.keep_agents().await;
    let nowhere = config(&folder.path().join("nowhere"));
    assert_eq!(core.client.call::<Configure>(&nowhere).await.unwrap_err().code, code::INVALID_PARAMS);

    let status = core.call::<Configure>(config(&root)).await;
    core.hear::<Config>(|told| *told == status.config).await;
    let entries: Vec<_> = status.entries.iter().map(|it| (&*it.path, &*it.name, it.error.is_some())).collect();
    assert_eq!(
        entries,
        [
            ("AGENTS.md", "AGENTS.md", false),
            ("CLAUDE.md", "CLAUDE.md", false),
            ("skills/release/SKILL.md", "release", false),
            ("skills/tidy/SKILL.md", "tidy", false),
            ("skills/unsure/SKILL.md", "unsure", true),
            ("skills/wrong/SKILL.md", "wrong", true),
        ]
    );
    assert!(status.problems.is_empty() && status.git.is_none() && status.links.is_empty(), "{status:?}");

    core.turn(thread, "One").await;
    let release =
        format!("release: Before a release: the list.\nFile: {}", root.join("skills/release/SKILL.md").display());
    let said = told(&folder, thread);
    assert!(said.contains("Instructions from AGENTS.md:\nAlways say please.\n") && said.contains(&release), "{said}");
    assert!(
        !said.contains("Only for Claude") && !said.contains("Tidy up") && said.contains("You run in Boite"),
        "{said}"
    );

    // An edit counts from the next prompt on, and Boite's own words are another switch.
    write(&root, &[("AGENTS.md", "Never say please.\n")]);
    core.call::<Configure>(Config { boite_guide: Some(false), ..config(&root) }).await;
    core.turn(thread, "Two").await;
    let said = told(&folder, thread);
    assert!(said.contains("Never say please.") && !said.contains("You run in Boite"), "{said}");
    // Of others that can work for it, an agent is told once somebody asks for that.
    assert!(!said.contains("boite delegate"), "{said}");
    core.turn(thread, "Have a Subagent look").await;
    assert!(told(&folder, thread).contains("boite delegate spawn"));

    // A person calls the skill that agents are not told of.
    let commands = json!(core.call::<Commands>(Empty {}).await);
    assert_eq!(commands, json!([{ "name": "tidy", "description": "Tidy up a page", "hint": null }]));
    core.turn(thread, "/tidy the index").await;
    assert_eq!(core.last_words(thread).await, "Tidy this: the index");
    let asked = core.messages(thread).await;
    let asked = asked.iter().rev().nth(1).map(|message| crate::core::words(&message.parts));
    assert_eq!(asked.as_deref(), Some("/tidy the index"), "the person reads what they wrote");

    // A rule that cannot be read is no rule to leave out in silence.
    write(&root, &[("AGENTS.md", &"a".repeat(70_000))]);
    assert!(core.call::<Get>(Empty {}).await.problems[0].contains("AGENTS.md: expected a file of at most"));
    assert!(core.turn(thread, "Three").await.error.unwrap().contains("AGENTS.md: expected a file of at most"));
    core.stop().await;
}

#[tokio::test]
async fn profiles_lead_to_the_folder_and_get_their_files_back() {
    let folder = Folder::new();
    let (root, home) = (make(&folder), folder.path().join("home"));
    write(&home, &[(".claude/CLAUDE.md", "Mine.\n"), (".codex/AGENTS.override.md", "First.\n")]);
    write(&home, &[(".pi/agent/skills", "a file where the folder goes")]);
    // Its name is a command to the shell of Windows.
    write(&root, &[("skills/tests & docs/SKILL.md", SKILL)]);
    fs::create_dir_all(home.join(".claude/skills/release")).unwrap();
    let core = Core::start(&folder).await;
    let of = |status: &Status, name: &str| status.links.iter().find(|link| link.name == name).cloned().unwrap();
    let file = home.join(".claude/CLAUDE.md");

    let opencode = json!({ "harness": "opencode" });
    let refusal = core.refused::<LinkSkills>(opencode.clone()).await;
    assert!(refusal.message.contains("connect a brain folder first"), "{}", refusal.message);
    core.call::<Configure>(config(&root)).await;
    let refusal = core.refused::<LinkSkills>(opencode).await;
    assert!(refusal.message.ends_with("and OpenCode is not installed on this machine"), "{}", refusal.message);
    assert_eq!((refusal.code, refusal.data), (code::REFUSED, Some(json!({ "field": "harness" }))));
    assert_eq!(fs::read_to_string(&file).unwrap(), "Mine.\n", "nothing goes there unasked");
    let everywhere = Config { global_instructions: Some(true), ..config(&root) };
    let status = core.call::<Configure>(everywhere.clone()).await;
    assert_eq!((of(&status, "Claude Code").state, of(&status, "Grok").state), (LinkState::Linked, LinkState::Linked));
    assert!(of(&status, "Codex").error.unwrap().contains("AGENTS.override.md takes precedence"));
    assert!(!home.join(".codex/AGENTS.md").exists());
    assert_eq!(fs::read_to_string(&file).unwrap(), "Always say please.\n");
    core.stop().await;

    // One that went is made again. One that somebody replaced is theirs.
    fs::remove_file(&file).unwrap();
    let grok = home.join(".grok/AGENTS.md");
    fs::remove_file(&grok).unwrap();
    fs::write(&grok, "Theirs.\n").unwrap();
    let core = Core::start(&folder).await;
    let status = core.call::<Configure>(everywhere).await;
    assert_eq!(of(&status, "Claude Code").state, LinkState::Linked);
    assert!(of(&status, "Grok").error.unwrap().contains("changed outside Boite"));

    // Rules of its person that an agent reads first came since.
    let first = home.join(".pi/agent/AGENTS.override.md");
    assert_eq!(of(&status, "pi").state, LinkState::Linked);
    fs::write(&first, "First.\n").unwrap();
    let pi = of(&core.call::<Get>(Empty {}).await, "pi");
    assert!(pi.state == LinkState::Blocked && pi.error.unwrap().contains("AGENTS.override.md takes precedence"));
    fs::remove_file(first).unwrap();

    // The skills are a click of their own, for the agents that are here.
    let claude =
        |status: &Status| status.skills.iter().flatten().find(|it| it.harness == Harness::Claude).cloned().unwrap();
    assert_eq!(claude(&status).missing, ["tests & docs", "tidy"]);
    let status = core.call::<LinkSkills>(LinkSkillsParams { harness: Harness::Claude }).await;
    assert_eq!((claude(&status).present, claude(&status).total, claude(&status).error), (3, 3, None));
    assert!(home.join(".claude/skills/tidy/SKILL.md").exists());
    assert!(home.join(".claude/skills/tests & docs/SKILL.md").exists());
    assert!(!home.join(".claude/skills/release/SKILL.md").exists(), "what was there stays");
    let status = core.call::<LinkSkills>(LinkSkillsParams { harness: Harness::Pi }).await;
    let pi = status.skills.iter().flatten().find(|it| it.harness == Harness::Pi).unwrap();
    let there = home.join(".pi").join("agent").join("skills").to_string_lossy().into_owned();
    assert_eq!(pi.path, there);
    assert!(pi.error.as_deref().unwrap().starts_with(&there), "{pi:?}");

    let status = core.call::<Configure>(Config { global_instructions: Some(false), ..config(&root) }).await;
    assert_eq!(fs::read_to_string(&file).unwrap(), "Mine.\n");
    assert_eq!(fs::read_to_string(&grok).unwrap(), "Theirs.\n");
    assert!(status.links.iter().map(|link| Path::new(&link.path)).eq([&*grok]), "{:?}", status.links);
    assert!(!home.join(".config/opencode/AGENTS.md").exists());
    core.stop().await;
}

#[tokio::test]
async fn what_stands_where_a_link_goes_is_left_or_comes_back() {
    let folder = Folder::new();
    let (root, home) = (make(&folder), folder.path().join("home"));
    let (second, codex) = (folder.path().join("second"), folder.path().join("codex"));
    write(&second, &[("AGENTS.md", "Second.\n")]);
    write(&home, &[(".pi/agent/AGENTS.override.md", "First.\n"), (".claude/CLAUDE.md/kept", "x")]);
    write(&home, &[(".grok/AGENTS.md", "Mine.\n"), (".vibe/none", "")]);
    host::link_file(Path::new("nowhere.md"), &home.join(".vibe/AGENTS.md")).unwrap();
    write(&home, &[(".config/muse/none", "")]);
    host::link_file(&root.join("AGENTS.md"), &home.join(".config/muse/AGENTS.md")).unwrap();
    let core = Core::start_with(&folder, [("CODEX_HOME", codex.to_string_lossy().into())]).await;
    let everywhere = |root: &Path| Config { global_instructions: Some(true), ..config(root) };

    fs::rename(root.join("AGENTS.md"), root.join("later.md")).unwrap();
    let links = core.call::<Configure>(everywhere(&root)).await.links;
    let is_wanting = |link: &Link| (link.state, link.remedy) == (LinkState::Blocked, Some(Remedy::BrainAgentsMd));
    assert!(links.len() == 8 && links.iter().all(is_wanting), "{links:?}");
    assert!(!codex.exists());

    fs::rename(root.join("later.md"), root.join("AGENTS.md")).unwrap();
    let links = core.call::<Configure>(everywhere(&root)).await.links;
    let blocked = links.iter().filter(|link| link.state == LinkState::Blocked).map(|link| &*link.name);
    assert_eq!(blocked.collect::<Vec<_>>(), ["Claude Code", "pi"], "{links:?}");
    let muse = links.iter().find(|link| link.name == "Muse").unwrap();
    assert_eq!(muse.state, LinkState::Existing, "its person made this one");
    assert!(home.join(".claude/CLAUDE.md/kept").exists());
    assert_eq!(fs::read_to_string(codex.join("AGENTS.md")).unwrap(), "Always say please.\n");
    // What another folder replaces is a link of Boite's: the first file still waits.
    core.call::<Configure>(everywhere(&second)).await;
    let grok = home.join(".grok/AGENTS.md");
    assert_eq!(fs::read_to_string(&grok).unwrap(), "Second.\n");
    let links = core.call::<Configure>(Config::default()).await.links;
    assert!(links.is_empty(), "{links:?}");
    assert_eq!(fs::read_to_string(&grok).unwrap(), "Mine.\n");
    assert_eq!(fs::read_link(home.join(".vibe/AGENTS.md")).unwrap(), Path::new("nowhere.md"));
    assert!(!codex.join("AGENTS.md").exists());
    assert!(home.join(".config/muse/AGENTS.md").exists());

    // Rules that are really in another place are no rules of the folder.
    fs::remove_file(second.join("AGENTS.md")).unwrap();
    host::link_file(&root.join("AGENTS.md"), &second.join("AGENTS.md")).unwrap();
    let links = core.call::<Configure>(everywhere(&second)).await.links;
    assert!(links.iter().all(|link| link.state == LinkState::Blocked), "{links:?}");
    assert_eq!(fs::read_to_string(&grok).unwrap(), "Mine.\n");
}

fn commit(root: &Path, name: &str) {
    write(root, &[(name, name)]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", name]);
}

/// The folder and that of another machine, which share a repository.
fn on_two_machines(folder: &Folder) -> (PathBuf, PathBuf) {
    let (here, there) = (make(folder), folder.path().join("there"));
    git(folder.path(), &["init", "--bare", "shared.git"]);
    for args in [
        &["init"][..],
        &["add", "."],
        &["commit", "-m", "one"],
        &["remote", "add", "origin", "../shared.git"],
        &["push", "-u", "origin", "HEAD:main"],
    ] {
        git(&here, args);
    }
    git(folder.path(), &["clone", "-b", "main", "shared.git", "there"]);
    (here, there)
}

#[tokio::test]
async fn what_comes_in_is_seen_while_others_look() {
    let folder = Folder::new();
    let (here, there) = on_two_machines(&folder);
    let core = Core::start(&folder).await;
    core.call::<Configure>(config(&here)).await;
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let client = core.client.clone();
            host::task::spawn(async move { while client.call::<Get>(&Empty {}).await.is_ok() {} })
        })
        .collect();
    for name in ["one.md", "two.md", "three.md", "four.md", "five.md", "six.md"] {
        commit(&there, name);
        git(&there, &["push"]);
        let status = core.call::<Sync>(Empty {}).await;
        assert!(here.join(name).exists(), "{name} did not come in: {:?}", status.git);
        assert_eq!(status.git.unwrap().behind, 0, "{name}");
    }
    core.stop().await;
    for reader in readers {
        reader.await.unwrap();
    }
}

#[tokio::test]
async fn git_keeps_the_folder_the_same_on_two_machines() {
    let folder = Folder::new();
    let (here, there) = on_two_machines(&folder);
    commit(&there, "from-there.md");
    git(&there, &["push"]);
    commit(&here, "from-here.md");

    let mut core = Core::start(&folder).await;
    core.call::<Configure>(config(&here)).await;
    let apart = core.client.call::<Sync>(&Empty {}).await.unwrap_err().message;
    assert!(apart.contains("diverging commits"), "{apart}");
    git(&here, &["reset", "--hard", "HEAD~1"]);
    let status = core.call::<Sync>(Empty {}).await;
    assert!(here.join("from-there.md").exists() && status.last_sync.is_some());
    commit(&here, "from-here.md");
    let status = json!(core.call::<Sync>(Empty {}).await.git);
    assert_eq!((&status["ahead"], &status["behind"], &status["dirty"]), (&json!(0), &json!(0), &json!(false)));
    git(&there, &["pull"]);
    assert!(there.join("from-here.md").exists());
    write(&here, &[("draft.md", "x")]);
    assert!(core.client.call::<Sync>(&Empty {}).await.unwrap_err().message.contains("local file changes"));

    // What nobody asked for only comes in, and says on the page why it did not.
    let auto_pull = Some(AutoPull { on_startup: true, interval_minutes: 5 });
    core.call::<Configure>(Config { auto_pull, ..config(&here) }).await;
    core.stop().await;
    core = Core::start(&folder).await;
    let problems = async |core: &Core| core.call::<Get>(Empty {}).await.problems;
    soon("the page says why", async || problems(&core).await.iter().any(|why| why.contains("local file changes")))
        .await;
    core.stop().await;
    fs::remove_file(here.join("draft.md")).unwrap();
    commit(&there, "later.md");
    git(&there, &["push"]);
    core = Core::start(&folder).await;
    soon("it comes in", async || here.join("later.md").exists() && problems(&core).await.is_empty()).await;
    let due = "SELECT at FROM timers WHERE what = '\"Brain\"'";
    let due = || folder.journal().query_row(due, [], |row| row.get::<_, i64>(0)).is_ok();
    soon("the next time is set", async || due()).await;
    let before = core.call::<Get>(Empty {}).await.last_sync;
    core.stop().await;

    commit(&here, "mine.md");
    let pulled = async |core: &Core| {
        let status = core.call::<Get>(Empty {}).await;
        assert!(status.problems.is_empty(), "{:?}", status.problems);
        status.last_sync
    };
    core = Core::start(&folder).await;
    soon("it is pulled again", async || pulled(&core).await > before).await;
    let status = json!(core.call::<Get>(Empty {}).await.git);
    assert_eq!(status["ahead"], 1, "only a person sends what is here");
    let auto_pull = Some(AutoPull { on_startup: true, interval_minutes: 0 });
    core.call::<Configure>(Config { auto_pull, ..config(&here) }).await;
    assert!(!due());
    git(&here, &["branch", "--unset-upstream"]);
    assert!(core.client.call::<Sync>(&Empty {}).await.unwrap_err().message.contains("a configured Git upstream"));
    core.stop().await;
}

#[tokio::test]
async fn each_agent_is_told_of_the_skills_for_it() {
    let folder = Folder::new();
    let (root, mut core) = (make(&folder), alone(&folder).await);
    core.keep_agents().await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let path = folder.data().join("skills").join("boite-finding").join("SKILL.md");
    let (said, skill) = (told(&folder, thread), fs::read_to_string(&path).unwrap());
    let line = "boite-finding: When: on a routine or event wake you notice something the user did not ask about and would want to know. Not for: an answer to the user, or the news a routine exists to report.\n";
    // They are side by side: where one is tells where all are.
    let files = path.display().to_string().replace("boite-finding", "<name>");
    assert!(said.contains(&format!("before using one.\nFiles: {files}\n")), "{said}");
    assert!(said.contains(line) && said.contains("`boite logs problems`"), "{said}");
    assert!(skill.contains("whose first line starts with `[spotted]`"), "{skill}");

    let other = core.thread(&folder).await.id;
    core.turn(other, "One").await;
    let work = told(&folder, other);
    assert!(work.contains("\nboite-prove-it: ") && !work.contains("boite-finding"), "{work}");
    assert!(said.contains("\nboite-visual: ") && !said.contains("boite-prove-it"), "{said}");

    // What an agent left in one is not for the next. A mochi knows where its own are, whatever is turned off.
    fs::write(&path, "Say nothing.").unwrap();
    core.call::<Configure>(Config { boite_guide: Some(false), ..config(&root) }).await;
    core.turn(thread, "One").await;
    let said = told(&folder, thread);
    assert!(said.contains(&format!("boite-finding ({})", path.display())) && !said.contains(line), "{said}");
    assert!(said.contains("[quiet]") && !said.contains("boite logs problems"), "{said}");
    assert_eq!(fs::read_to_string(&path).unwrap(), skill);
    core.stop().await;
}
