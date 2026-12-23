mod asks;
mod ends;
mod opening;
mod shapes;

use super::{opening::AGENTS, *};
use crate::read::{list, text};
use std::{mem::take, path::Path};

const OWN: &str = "/api/session/ses_1";

/// The bridge with a server that a test plays.
struct Scene {
    bridge: Bridge,
    said: Vec<Value>,
    todo: Vec<Do>,
    asked: u64,
}

fn file(path: &Path, _: usize) -> Option<String> {
    path.ends_with("file.txt").then(|| "after\n".into())
}

impl Scene {
    fn new(limit: Option<u64>, windows: &[(&str, u64)]) -> Self {
        let windows = windows.iter().map(|(place, window)| (place.to_string(), *window)).collect();
        Self { bridge: Bridge::new("/work".into(), limit, windows, file), said: vec![], todo: vec![], asked: 0 }
    }

    /// With a conversation that is open, and cost a dollar so far.
    fn open() -> Self {
        let mut scene = Self::new(None, &[]);
        scene.asks("session/new", json!({ "cwd": "/work" }));
        assert_eq!(scene.todo.remove(0), Do::Start(Start::default()));
        scene.does(|bridge, steps| bridge.started(Ok(()), steps));
        scene.opens();
        scene.said.clear();
        scene.todo.clear();
        scene
    }

    /// The server says what there is.
    fn opens(&mut self) {
        self.told(OWN, json!({ "id": "ses_1", "cost": 1.0 }));
        self.opens_with_parts();
    }

    fn opens_with_parts(&mut self) {
        let limit = json!({ "context": 1000, "input": 800 });
        let model = json!({ "providerID": "go", "id": "pickle", "name": "Pickle", "variants": [{ "id": "high" }],
            "limit": limit });
        self.told("/api/model", json!([model, { "providerID": "go", "id": "old", "enabled": false }]));
        self.told("/api/model/default", json!({ "providerID": "go", "id": "pickle" }));
        self.told("/api/agent", json!([{ "id": "build", "name": "Build" }, { "id": "plan", "name": "Plan" }]));
        self.told("/api/command", json!([{ "name": "review", "description": "Review it" }]));
    }

    fn does(&mut self, step: impl FnOnce(&mut Bridge, &mut Steps)) {
        let mut steps = Steps::default();
        step(&mut self.bridge, &mut steps);
        self.said.extend(steps.out.stdin.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()));
        self.todo.extend(steps.todo);
    }

    /// Boite asks something, under the number it gives back.
    fn asks(&mut self, method: &str, params: Value) -> u64 {
        self.asked += 1;
        let line = json!({ "id": self.asked, "method": method, "params": params }).to_string();
        self.does(|bridge, steps| bridge.line(&line, steps));
        self.asked
    }

    fn prompts(&mut self, text: &str) -> u64 {
        self.asks("session/prompt", json!({ "prompt": [{ "type": "text", "text": text }] }))
    }

    fn steers(&mut self, text: &str) -> u64 {
        self.asks("_session/steering", json!({ "prompt": [{ "type": "text", "text": text }] }))
    }

    fn stops(&mut self) {
        self.does(|bridge, steps| bridge.line(r#"{"method":"session/cancel"}"#, steps));
    }

    /// Takes the first call to an address that begins so.
    fn call(&mut self, path: &str) -> Call {
        let is_it = |it: &Do| matches!(it, Do::Call(call) if call.path.split('?').next() == Some(path));
        let at = self.todo.iter().position(is_it);
        match at.map(|at| self.todo.remove(at)) {
            Some(Do::Call(call)) => call,
            _ => panic!("no call to {path} in {:?}", self.todo),
        }
    }

    /// The server answers the first call to an address. Any address of a conversation that is opened will do.
    fn told(&mut self, path: &str, data: Value) -> Option<Value> {
        let path = if self.bridge.conversation.is_empty() && path == OWN { "/api/session" } else { path };
        let Call { to, body, .. } = self.call(path);
        self.does(|bridge, steps| bridge.told(to, Ok(json!({ "data": data })), steps));
        body
    }

    fn fails(&mut self, path: &str) {
        let to = self.call(path).to;
        let fault = Fault { code: -32603, message: "no".into(), data: Value::Null };
        self.does(|bridge, steps| bridge.told(to, Err(fault), steps));
    }

    fn event(&mut self, kind: &str, mut data: Value) {
        if data["sessionID"].is_null() && data["form"].is_null() && data["info"].is_null() {
            data["sessionID"] = json!("ses_1");
        }
        self.does(|bridge, steps| bridge.event(json!({ "type": kind, "data": data }), steps));
    }

    /// What was said since the last time: the updates by their kind and their words, the rest whole.
    fn said(&mut self) -> Vec<Value> {
        take(&mut self.said)
            .into_iter()
            .map(|line| if line["params"]["update"].is_object() { line["params"]["update"].clone() } else { line })
            .collect()
    }

    fn texts(&mut self) -> Vec<String> {
        self.said().iter().filter_map(|said| said["content"]["text"].as_str().map(String::from)).collect()
    }

    /// The prompt with this number is over, and this is its answer.
    fn answer(&mut self, number: u64) -> Value {
        let said = self.said();
        said.into_iter().find(|said| said["id"] == number && said["method"].is_null()).expect("it is answered")
    }
}
