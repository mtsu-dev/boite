//! The scripts of OpenAI for Windows, in the Bun of Boite. Node takes its place where there is no Bun to test with.

use super::{Folder, PICTURE, acting, asks, begun, lines, ran, refused, status};
use crate::core::{holds, script, sh, soon};
use api::{
    desktop::{Backend, ComputerUse, Kind, Start, StartParams},
    messages::Decision,
    threads::{Archive, ArchiveParams},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

const INSIDE: &str = "sky/dist/project/cua/sky_js/src/targets/windows/internal";

const TRANSPORT: &str = r"
import { note } from './note.js';
export class WindowsHelperTransport {
  constructor(options) { note({ transport: options }); }
  async request(method) { note({ request: method }); return null; }
}";

const CLIENT: &str = r"
import { note } from './note.js';
export class WindowsComputerUseClient {
  async list_apps() {
    return [{ id: 'notepad', displayName: 'Notepad', isRunning: true, windows: [{ app: 'notepad', id: 7, title: 'Untitled' }] }];
  }
  async get_window_state({ window }) {
    const url = 'data:image/png;base64,PICTURE';
    return { window, screenshots: [{ id: 's1', url, width: 1, height: 1 }], accessibility: { tree: '1 button OK' } };
  }
  async click(args) {
    const approved = globalThis.nodeRepl.requestMeta['x-oai-cua-approved-app'] ?? null;
    note({ click: args, approved });
    if (approved) return;
    const meta = { persist: ['always', 'session'], tool_title: 'Notepad', tool_params: { app: 'notepad' } };
    const answer = await globalThis.nodeRepl.createElicitation({ message: 'Allow Codex to use Notepad?', meta });
    note({ answer });
    if (answer.action !== 'accept') throw new Error('Computer Use was not approved for notepad');
  }
  async close() { note({ close: true }); }
}";

/// The package of OpenAI as the ChatGPT app installs it.
struct Sky(PathBuf);

impl Sky {
    fn new(folder: &Folder) -> Self {
        let here = folder.path().join("openai");
        fs::create_dir_all(here.join(INSIDE)).unwrap();
        let write = |name: &str, text: &str| fs::write(here.join(INSIDE).join(name), text).unwrap();
        let note = "import { appendFileSync } from 'node:fs';\nexport const note = what => appendFileSync(FILE, \
                    `${JSON.stringify(what)}\\n`);";
        write("note.js", &note.replace("FILE", &json!(here.join("told")).to_string()));
        write("helper_transport.js", TRANSPORT);
        write("computer_use_client.js", &CLIENT.replace("PICTURE", PICTURE));
        fs::write(here.join("sky/package.json"), r#"{ "name": "@oai/sky", "type": "module" }"#).unwrap();
        // It is told two things of Bun before the script.
        let engine = ["bun", "node"].into_iter().find_map(host::locate).expect("Bun or Node is installed");
        script(&here.join("bun"), &format!("shift 2\nexec '{}' \"$@\"", sh(&engine)));
        Self(here)
    }

    fn env(&self) -> [(&'static str, String); 2] {
        let windows = json!({ "package": self.0.join("sky"), "helper": self.0.join("helper.exe"), "codex": self.0.join("codex.exe") });
        let found = json!({ "version": "@oai/sky 0.0.0", "parts": { "windows": windows } });
        let bun = self.0.join(format!("bun{}", std::env::consts::EXE_SUFFIX));
        [("BOITE_COMPUTER_USE", found.to_string()), ("BOITE_BUN", bun.to_string_lossy().into())]
    }

    /// What its scripts were asked, by the name of each thing.
    fn told(&self, what: &str) -> Vec<Value> {
        let told = lines(&self.0.join("told")).into_iter().filter_map(|line| serde_json::from_str(&line).ok());
        told.filter_map(|told: Value| told.get(what).map(|_| told.clone())).collect()
    }
}

#[tokio::test]
async fn the_scripts_of_openai_act_on_windows() {
    let folder = Folder::new();
    let sky = Sky::new(&folder);
    let (mut core, thread) = begun(&folder, sky.env()).await;
    let said = ran(&mut core, thread, &["help", "list-apps"]).await;
    let listed = "Notepad - notepad [running] - windows: 7 - notepad - \"Untitled\"";
    holds(&said, &["backend: Codex Computer Use (Windows)", listed]);
    let options = &sky.told("transport")[0]["transport"];
    assert_eq!(options["helperCommand"], json!(sky.0.join("helper.exe")));
    assert_eq!((&options["helperArgs"][0], &options["timeoutMs"]), (&json!("--parent-pid"), &json!(600_000)));
    assert_eq!(options["helperEnv"], json!({ "CODEX_CLI_PATH": sky.0.join("codex.exe") }));
    soon("the turn of the agent ends its own", async || !sky.told("request").is_empty()).await;
    assert_eq!(sky.told("request")[0]["request"], "end_turn");

    let state = asks(thread, "get_window_state", json!({ "window": { "app": "notepad", "id": 7 } }));
    let did = core.ask::<ComputerUse>(state).await;
    holds(&did.text, &["window: 7 - notepad", "accessibility tree:\n1 button OK"]);
    let picture = did.images[0].path.clone();
    assert!(image::open(&picture).is_ok());

    // What a person allows is so until the end of it.
    let click = "/run boite desktop click --app notepad --window 7 --x 5 --y 5";
    let turn = core.prompt(thread, click).await;
    core.decide(Decision::Deny).await;
    core.finished(turn.id).await;
    holds(&core.last_words(thread).await, &["click failed: the owner declined the approval card"]);
    let turn = core.prompt(thread, click).await;
    core.decide(Decision::Allow).await;
    core.finished(turn.id).await;
    core.turn(thread, click).await;
    assert!(!core.last_words(thread).await.contains("approvals asked"));
    let approved: Vec<_> = sky.told("click").iter().map(|click| click["approved"].clone()).collect();
    assert_eq!(approved, [Value::Null, Value::Null, json!("notepad")]);
    let answers: Vec<_> = sky.told("answer").iter().map(|told| told["answer"].clone()).collect();
    assert_eq!(
        answers,
        [json!({ "action": "decline" }), json!({ "action": "accept", "content": { "persist": "session" } })]
    );

    core.call::<Archive>(ArchiveParams { thread_id: thread, archived: None, only_if_idle: false }).await;
    soon("it ends, and its pictures go", async || !sky.told("close").is_empty() && !picture.exists()).await;
    core.stop().await;
}

/// `agent-desktop` must never act on the desktop of a person.
#[tokio::test]
async fn the_desktop_of_the_person_is_only_for_what_they_allow() {
    let folder = Folder::new();
    let sky = Sky::new(&folder);
    let (mut core, thread) = begun(&folder, sky.env()).await;
    let start = StartParams { thread_id: thread, width: None, height: None };
    assert_eq!(core.call::<Start>(start).await.session.kind, Kind::Session);
    core.ask::<ComputerUse>(asks(thread, "list_apps", json!({}))).await;
    assert!(acting(&core, thread).await.is_some());

    core.set(json!({ "codexComputerUse": false })).await;
    soon("it ends", async || !sky.told("close").is_empty()).await;
    let answer = status(&core, thread).await;
    assert_eq!((answer.backend, answer.session.is_none()), (Backend::AgentDesktop, true));
    assert!(refused(&core, thread, "list_apps", json!({})).await.contains("Codex Computer Use is off"));
    let said = ran(&mut core, thread, &["list-windows"]).await;
    assert!(said.contains("no desktop yet") || said.contains("no virtual desktop on this machine"), "{said}");
    core.stop().await;
}
