//! What a dsh is started with.

use super::*;
use crate::{Bridge, Compaction, Launch, Server};
use api::context::ContextMode;

#[test]
fn it_starts_with_one_model_and_nothing_that_goes_around_the_gateway() {
    let summary = Some("Keep the names.".to_string());
    let light = ContextMode {
        label: "light".into(),
        instructions: false,
        guides: true,
        mcp: true,
        hooks: true,
        tools: Some(vec!["bash".into()]),
        rules: None,
        partly: vec![],
    };
    let given = Session {
        args: vec!["bin.js".into()],
        model: Some("mistral/deepseek-v4-1-flash-1017".into()),
        permission_mode: PermissionMode::DontAsk,
        context: Some(light),
        servers: vec![Server { name: "mcp".into(), url: "http://127.0.0.1:1/mcp".into(), edition: 1 }],
        bridges: vec![Bridge {
            name: "dsh-hooks-codex".into(),
            module: "file:///h.js".into(),
            rules: "/r.json".into(),
        }],
        compaction: Some(Compaction { tokens: Some(100_000), summary, ..Compaction::default() }),
        ..session()
    };
    let Launch { args, env, files, .. } = launch(&given);
    let args = args.join(" ").replace('\\', "/");
    assert_eq!(args, "bin.js --profile sdk --patch /scratch/cordis.patch.yml");
    let value = |name: &str| env.iter().rfind(|(known, _)| known == name).map(|(_, value)| value.clone().unwrap());
    assert_eq!(value("HOME"), value("DSH_HOME"));
    assert_eq!(value("DSH_PERMISSION_MODE").unwrap(), "workspace-write");
    // What its shell keeps, it finds under this name.
    assert_eq!(value("BOITE_AGENT_PASS").as_deref(), Some(crate::TOKEN));
    assert!(value("BOITE_COMPACTION").unwrap().contains(r#""instructions":"Keep the names.""#));
    let rows: Vec<Value> = serde_json::from_str(&files[0].1).unwrap();
    let row = |id: &str| rows.iter().find(|row| row["id"] == id).unwrap_or_else(|| panic!("no {id}"));
    assert_eq!(row("tool-registry-native")["config"]["allow"], json!(["bash"]));
    assert!(["llm-deepseek", "tool-subagent", "agent-instructions"].iter().all(|id| row(id)["disabled"] == true));
    let served = &row("llm-pi-ai")["config"]["providers"]["douane"];
    assert_eq!((&served["baseURL"], &served["displayName"]), (&json!(given.relay), &json!("DeepSeek via Douane")));
    // Only the core knows who serves its conversation: one that moves goes on under the same name.
    assert_eq!(
        (&served["models"][0]["id"], &row("agent-default-model")["config"]["model"]),
        (&json!(ROUTE), &json!(ROUTE))
    );
    assert_eq!((&served["models"][0]["name"], files[0].1.contains("mistral")), (&json!("DeepSeek V4.1 Flash"), false));
    assert_eq!(row("approval")["config"]["policy"], "never");
    let bearer = &row("mcp-manager")["config"]["servers"]["mcp"]["headers"]["Authorization"];
    assert_eq!(*bearer, json!(format!("Bearer ${{credential:{}}}", api::agent::env::TOKEN)));
    let added = &rows.last().unwrap()["insert"];
    assert_eq!(
        (&added[0]["config"]["configPath"], &added[1]["name"]),
        (&json!("/r.json"), &json!("file:///scratch/sdk.mjs"))
    );
    assert_eq!(added[2]["config"]["thresholdRatio"], json!(0.1));

    let Launch { files, env, .. } = launch(&session());
    let rows: Vec<Value> = serde_json::from_str(&files[0].1).unwrap();
    assert!(
        !rows.iter().any(|row| row["id"] == "tool-skill") && !env.iter().any(|(name, _)| name == "BOITE_COMPACTION")
    );
    assert_eq!(rows.last().unwrap()["insert"][1]["config"]["thresholdRatio"], json!(0.8));
}

#[test]
fn a_private_conversation_has_no_copy_beside_it() {
    let copies = |private: bool| {
        let rows: Vec<Value> = serde_json::from_str(&launch(&Session { private, ..session() }).files[0].1).unwrap();
        !rows.iter().any(|row| row["id"] == "session-projection-cache" && row["disabled"] == true)
    };
    assert_eq!((copies(false), copies(true)), (true, false));
}

#[test]
fn a_path_is_the_address_of_its_module() {
    assert_eq!(address("/a b/é.mjs"), "file:///a%20b/%C3%A9.mjs");
}
