use super::{
    failure::{LIMIT, read},
    meta,
    models::{Plan, catalog, plan},
    payload,
};
use crate::{Failure, Outcome, Session};
use api::{context::ContextMode, providers::Model};
use serde_json::json;
use std::collections::BTreeSet;

fn models(ids: &[&str]) -> Vec<Model> {
    ids.iter().map(|id| Model { id: (*id).into(), name: (*id).into(), ..Model::default() }).collect()
}

#[test]
fn names_that_say_an_effort_are_one_model() {
    let ids =
        ["gemini-3.8-flash-low", "gemini-3.8-flash-high", "gemini-3.8-flash-extra-low", "claude-opus-high", "auto"];
    let mut listed = models(&ids);
    listed[0].name = "Gemini 3.8 Flash (Low)".into();
    listed[1].default = true;
    let shown = catalog(&listed, &[], &BTreeSet::new());
    let ids: Vec<_> = shown.iter().map(|model| &*model.id).collect();
    assert_eq!(ids, ["gemini-3.8-flash", "claude-opus-high", "auto"], "a name of its own stays");
    let effort = shown[0].effort.as_ref().unwrap();
    let levels: Vec<_> = effort.levels.iter().map(|level| &*level.id).collect();
    assert_eq!((levels, effort.default.as_deref()), (vec!["extra-low", "low", "high"], Some("high")));
    assert_eq!((&*shown[0].name, shown[0].default, shown[0].aliases.len()), ("Gemini 3.8 Flash", true, 3));

    let values: Vec<_> = listed.iter().map(|model| model.id.clone()).collect();
    let choose = |model: &str, effort: Option<&str>| plan(&shown, &values, model, effort, None);
    let name = |model: &str| Ok(Plan { model: model.into(), effort: None });
    assert_eq!(choose("gemini-3.8-flash", Some("low")), name("gemini-3.8-flash-low"));
    assert_eq!(choose("gemini-3.8-flash", None), name("gemini-3.8-flash-high"));
    assert_eq!(choose("gemini-3.8-flash-extra-low", None), name("gemini-3.8-flash-extra-low"));
    assert_eq!(choose("claude-opus-high", None), name("claude-opus-high"));
    let refused = "thread.effort: Antigravity offers no max effort for gemini-3.8-flash; expected low, high, extra-low";
    assert_eq!(choose("gemini-3.8-flash", Some("max")), Err(refused.into()));
    assert_eq!(choose("gone", None), Err("thread.model: Antigravity offers no model gone".into()));
}

#[test]
fn a_failure_says_what_it_calls_for() {
    let limit = |why| (why, "Antigravity has reached its quota or request limit.".to_string());
    let busy = |message: &str| (Failure::Busy, message.to_string());
    let api =
        |code: u32, more: &str| format!("Agent execution error: Error {code}, Message: Slow down, Status: X {more}");
    for (said, expected) in [
        (
            format!("{LIMIT} Your limit will reset in 1 hour, 2 minutes."),
            limit(Failure::LimitFor { millis: 3_720_000 }),
        ),
        (
            format!("{LIMIT} Your limit will reset on December 23, 2026 at 4:00 PM UTC."),
            limit(Failure::Limit { resets_at: Some(1_798_041_600_000) }),
        ),
        (api(429, "{\"quotaResetDelay\": \"1h0m1.5s\"}"), limit(Failure::LimitFor { millis: 3_601_500 })),
        (
            api(429, "\"quotaResetTimeStamp\": \"2026-12-23T16:00:00Z\""),
            limit(Failure::Limit { resets_at: Some(1_798_041_600_000) }),
        ),
        (api(429, ""), limit(Failure::Limit { resets_at: None })),
        (api(503, ""), busy("Slow down")),
        (
            "Agent execution error: request failed: Post \"https://x\": unexpected EOF".into(),
            busy("Antigravity lost its network connection."),
        ),
        (
            "Agent connection was lost and could not be re-established: gone".into(),
            busy("The Antigravity connection was lost."),
        ),
        ("Agent execution error: a tool broke".into(), (Failure::Other, "Agent execution error: a tool broke".into())),
    ] {
        let Outcome::Failed { why, message } = read(&said, &said, false) else { panic!("{said}") };
        assert_eq!((why, message), expected, "{said}");
    }
}

#[test]
fn a_card_has_the_command_and_its_folder_by_one_name_and_no_picture() {
    let picture = json!({ "type": "image", "data": "aGk=" });
    let given = json!({ "command_line": " ls ", "WorkingDirectory": "/project", "shot": picture });
    let shown = json!({ "command_line": " ls ", "WorkingDirectory": "/project", "command": "ls", "cwd": "/project",
        "shot": { "type": "image" } });
    assert_eq!(payload::input(&given, &json!(null)), shown);
    let long = "x".repeat(9000);
    assert_eq!(payload::output(&json!({ "combined_output": "a\n", "exit_code": 2 })), "a\n[exit 2]");
    assert!(payload::output(&json!(long)).starts_with("[earlier output truncated]\n\nx"));
}

#[test]
fn an_old_version_takes_no_choice_of_tools() {
    let told = |version: &str| json!({ "agentInfo": { "version": version } });
    let all = Session::default();
    let some = ContextMode {
        label: "custom".into(),
        instructions: true,
        guides: true,
        mcp: true,
        hooks: true,
        tools: Some(vec!["view_file".into(), "run_workflow".into()]),
        rules: None,
        partly: vec![],
    };
    let some = Session { context: Some(some), ..Session::default() };
    let off = json!(["run_workflow", "invoke_subagent"]);
    assert_eq!(meta(&told("1.4.1"), &all), Ok(None));
    assert_eq!(meta(&told("1.4.2"), &all), Ok(Some(json!({ "antigravity": { "disabledTools": off } }))));
    let both = json!({ "antigravity": { "disabledTools": off, "enabledTools": ["view_file"] } });
    assert_eq!(meta(&told("2.0.0"), &some), Ok(Some(both)));
    let why = "context.tools: Antigravity 1.4.1 cannot start with only some of its tools; that needs 1.4.2 or later";
    assert_eq!(meta(&told("1.4.1"), &some), Err(why.into()));
}
