//! Projects that belong together with those of a contact, the machines that are lent for them, and what waits in both.

use super::{ACCOUNT, Before, logged, next::all_here, people::contact};
use crate::{
    core::{Core, Folder, repository},
    group::AsItIs,
};
use api::{
    Empty, ThreadId, Time, contacts,
    shared::{Activity, Configure, Decide, Get, Jobs, Offer},
    workflows,
};
use ring::digest::{SHA256, digest};
use rusqlite::params;
use serde_json::{Value, json};
use std::fs;

pub(super) const PROJECT: &str = "prj_00000000000000000001";
const TABLES: &str = "
    CREATE TABLE shared_projects (id TEXT PRIMARY KEY, contact_id, project_id, data);
    CREATE TABLE shared_project_outbox (id INTEGER PRIMARY KEY, contact_id, association_id, data);
    CREATE TABLE shared_project_receipts (actor, request_id, fingerprint, data, PRIMARY KEY (actor, request_id));
    CREATE TABLE shared_compute_jobs (id, role, association_id, worker_id, data, PRIMARY KEY (id, role));
    CREATE TABLE shared_access_events (sequence INTEGER PRIMARY KEY, id TEXT UNIQUE, association_id, data);
    CREATE TABLE shared_file_overrides (id TEXT PRIMARY KEY, association_id, data);
    CREATE TABLE shared_review_config (association_id TEXT PRIMARY KEY, revision, data);
    CREATE TABLE shared_review_work (event_id TEXT PRIMARY KEY, association_id, revision, authority, state, verdict_id);
    CREATE TABLE shared_review_verdicts (id TEXT PRIMARY KEY, association_id, data);";

/// The Boite before this one, and Bob, whose projects belong together with the one here.
pub(super) struct Friends {
    pub(super) before: Before,
    pub(super) me: String,
    pub(super) bob: String,
}

pub(super) fn with(mut one: Value, more: Value) -> Value {
    one.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    one
}

pub(super) fn place(owner: &str, core: &str, project: &str) -> Value {
    json!({ "ownerCoreId": owner, "coreId": core, "projectId": project })
}

/// A conversation in one of the two projects.
fn end(place: &Value, thread: impl ToString) -> Value {
    let thread = thread.to_string();
    json!({ "project": place, "threadId": thread, "address": { "coreId": place["ownerCoreId"], "threadId": thread } })
}

pub(super) fn access(place: &Value, revision: u64) -> Value {
    let compute = json!({ "enabled": true, "profiles": ["conversation"], "permissionMode": "default",
        "maxConcurrent": 1 });
    json!({ "project": place, "revision": revision, "board": false, "compute": compute, "revokedAt": null })
}

impl Friends {
    pub(super) async fn new(folder: &Folder) -> Self {
        // It has its name from a key, which stays when its Boite changes.
        let core = Core::start(folder).await;
        let state = core.call::<AsItIs<contacts::Get>>(Empty {}).await;
        core.stop().await;
        for name in ["boite.db", "boite.db-wal", "boite.db-shm"] {
            let _ = fs::remove_file(folder.data().join(name));
        }
        let before = Before::in_place(folder);
        before.db.execute_batch(TABLES).unwrap();
        let (me, bob) = (state["self"]["coreId"].as_str().unwrap().to_string(), "b".repeat(64));
        let more = json!({ "grants": [{ "projectId": PROJECT, "readThreads": false, "grantedAt": 4 }],
            "capabilities": { "sharedProjects": 1 } });
        before.keep("contacts", &json!([with(contact(&bob), more)]));
        // Without it no agent here may ask Bob for anything.
        before.keep("contacts:settings", &json!({ "minTier": 2 }));
        Self { before, me, bob }
    }

    pub(super) fn here(&self) -> Value {
        place(&self.me, &self.me, PROJECT)
    }

    pub(super) fn there(&self) -> Value {
        place(&self.bob, &self.bob, "prj_00000000000000000077")
    }

    pub(super) fn associates(&self, id: &str, projects: [Value; 2], state: &str) {
        let data = json!({ "id": id, "projects": projects, "authority": projects[0], "state": state,
            "access": [access(&projects[0], 3), access(&projects[1], 2)], "createdAt": 5, "updatedAt": 6 });
        let sql = "INSERT INTO shared_projects VALUES (?1, ?2, ?3, ?4)";
        self.before.db.execute(sql, params![id, self.bob, PROJECT, data.to_string()]).unwrap();
    }

    /// A job as both sides have it, which `more` says the rest of. The one that has it done is `role`.
    pub(super) fn job(&self, id: &str, role: &str, status: &str, more: Value) -> Value {
        let (here, there, is_here) = (self.here(), self.there(), role == "host");
        let (source, host) = if is_here { (&there, &here) } else { (&here, &there) };
        let from = if is_here { 77 } else { 1 };
        let job = json!({ "id": id, "revision": 4, "sharedProjectId": "shp_own", "requestId": id,
            "source": end(source, format!("thr_{from:020}")), "host": host, "worker": null,
            "grantRevision": if is_here { 3 } else { 2 }, "profileId": "conversation", "providerId": "echo",
            "model": null, "effort": null, "permissionMode": "default", "status": status, "claimId": null,
            "result": null, "error": null, "createdAt": 5, "updatedAt": 6 });
        with(job, more)
    }

    pub(super) fn has_job(&self, role: &str, job: &Value, more: Value) {
        let input = json!({ "requestId": job["requestId"], "host": job["host"], "profileId": "conversation",
            "task": "Paint the door", "baseCommit": "a".repeat(40) });
        let record = json!({ "role": role, "job": job, "input": input, "repository": "example.com/ada/shed",
            "fingerprint": "f" });
        let of = (job["id"].as_str(), job["sharedProjectId"].as_str(), job["worker"]["threadId"].as_str());
        let sql = "INSERT INTO shared_compute_jobs VALUES (?1, ?2, ?3, ?4, ?5)";
        let record = with(record, more).to_string();
        self.before.db.execute(sql, params![of.0, role, of.1, of.2, record]).unwrap();
    }

    /// A child that does a job of Bob's. Nothing but that job says so.
    fn worker(&self, number: i64, parent: ThreadId) -> Value {
        let worker = self.before.thread(number, 900 - number);
        self.before.set(worker, &format!("parent_thread_id = '{parent}', branch = 'boite/sub-0'"));
        end(&self.here(), worker)
    }
}

/// As that Boite makes them.
fn hash(job: &Value) -> String {
    let mut job = job.clone();
    job.sort_all_objects();
    digest(&SHA256, job.to_string().as_bytes()).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) async fn jobs(core: &Core, thread: ThreadId) -> Value {
    core.ask::<AsItIs<Jobs>>(json!({ "threadId": thread, "sharedProjectId": "shp_own" })).await
}

/// What became of each job, by its name.
pub(super) fn status<'a>(jobs: &'a Value, id: &str) -> (&'a str, Option<&'a str>) {
    let job = jobs.as_array().unwrap().iter().find(|job| job["id"] == id).unwrap_or_else(|| panic!("{id}: {jobs}"));
    (job["status"].as_str().unwrap(), job["error"].as_str())
}

pub(super) fn count(folder: &Folder, sql: &str) -> i64 {
    folder.journal().query_row(sql, [], |row| row.get(0)).unwrap()
}

#[tokio::test]
async fn projects_that_belong_together_still_do() {
    let folder = Folder::new();
    repository(&folder);
    let friends = Friends::new(&folder).await;
    let (before, bob, here, there) = (&friends.before, &friends.bob, friends.here(), friends.there());
    let [own, reader, board] = [1, 5, 6].map(|number| before.thread(number, 900 - number));
    for thread in [own, reader, board] {
        let talk = json!({ "mode": "team", "resources": "", "remote": true, "paused": false });
        before.keep(&format!("coordination:{thread}"), &talk);
    }
    friends.associates("shp_own", [here.clone(), there.clone()], "active");
    friends.associates("shp_two", [here.clone(), there.clone()], "active");
    friends.associates("shp_new", [there.clone(), here.clone()], "pending");
    // One through a machine that is of no group with this one any more, one of two others, and one that cannot be read.
    let other = "c".repeat(64);
    friends.associates("shp_via", [place(&other, &friends.me, PROJECT), there.clone()], "active");
    friends.associates("shp_far", [place(&other, &other, PROJECT), there.clone()], "active");
    before.db.execute("INSERT INTO shared_projects VALUES ('shp_bad', 'x', 'y', '{}')", []).unwrap();
    // What Bob did not hear yet.
    let told = json!({ "method": "access", "requestId": "tell", "grantRevision": 2,
        "source": { "kind": "human", "project": here }, "params": { "access": access(&here, 3) } });
    let queue = "INSERT INTO shared_project_outbox (contact_id, association_id, data) VALUES (?1, ?2, ?3)";
    for id in ["shp_own", "shp_via"] {
        let told = with(told.clone(), json!({ "sharedProjectId": id })).to_string();
        before.db.execute(queue, [bob, id, &*told]).unwrap();
    }
    let receipt = "INSERT INTO shared_project_receipts VALUES (?1, 'offer', 'f', ?2)";
    before.db.execute(receipt, [format!("owner:offer:{PROJECT}"), json!("shp_own").to_string()]).unwrap();
    // One conversation read a letter of the first, and the goal of another was a card of the board they had.
    let from = end(&there, "thr_00000000000000000077");
    let job = json!({ "id": null, "sharedProjectId": "shp_own", "grantRevision": 2, "source": from });
    let binding = json!({ "job": job, "checkoutPath": "/", "threadId": reader });
    let read = json!({ "bindings": [binding], "legacy": false, "peers": [bob], "trusted": [], "toolsHeld": false });
    before.keep(&format!("shared-file-letters:{reader}"), &read);
    let card = json!({ "sharedProjectId": "shp_own", "cardId": "card", "claimId": "claim" });
    before.keep(&format!("activity:shared:{board}"), &card);
    let actor = with(from, json!({ "kind": "agent", "agent": "Bob's" }));
    let scope = with(card, json!({ "revision": 1, "root": "/", "actor": actor }));
    before.keep(&format!("shared-file-board:{board}"), &scope);
    friends.before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let scope = |thread: ThreadId, id: &str| json!({ "threadId": thread, "sharedProjectId": id });
    let seen = core.ask::<AsItIs<Get>>(scope(own, "shp_own")).await;
    let shared = &seen["shared"];
    assert_eq!((&shared["state"], &shared["access"][0]["revision"]), (&json!("active"), &json!(3)), "{seen}");
    assert_eq!((&seen["local"], &seen["remote"], &seen["contact"]["name"]), (&here, &there, &json!("Bob")));
    let decide = json!({ "sharedProjectId": "shp_new", "accept": true, "requestId": "accept" });
    assert_eq!(core.ask::<AsItIs<Decide>>(decide).await["shared"]["state"], "active");
    assert_eq!(core.ask::<AsItIs<Get>>(scope(own, "shp_via")).await["shared"]["state"], "revoked");
    core.refused::<Get>(scope(own, "shp_far")).await;
    // It was offered already, whatever else is said of it now.
    let offer = json!({ "coreId": bob, "projectId": PROJECT, "remote": there, "requestId": "offer" });
    assert_eq!(core.ask::<AsItIs<Offer>>(offer).await["shared"]["id"], "shp_own");
    let waiting = "SELECT data FROM shared_queue ORDER BY seq";
    let first: String = folder.journal().query_row(waiting, [], |row| row.get(0)).unwrap();
    let first = serde_json::from_str::<Value>(&first).unwrap();
    assert_eq!((&first["requestId"], &first["route"]), (&json!("tell"), &json!({ "source": here, "target": there })));
    assert_eq!(count(&folder, "SELECT count(*) FROM shared_queue"), 2, "that, and what was decided now");

    // Whoever read a letter of one goes on in the closed room of that one.
    core.ask::<AsItIs<Get>>(scope(reader, "shp_own")).await;
    let why = core.refused::<Get>(scope(reader, "shp_two")).await.message;
    assert_eq!(why, "shared file policy: expected this worker association");
    assert_eq!(core.open(board).await["contactHold"], json!({ "contacts": ["Bob"] }));
    core.stop().await;
    let said = logged(&folder);
    for line in ["an association stays there: neither of its projects", "an association with a contact stays there: "] {
        assert!(said.contains(line), "{line}: {said}");
    }
}

/// What tells a file from any other. The path in front was written another way there.
#[cfg(unix)]
fn identity(path: &std::path::Path) -> String {
    use std::os::unix::fs::MetadataExt;
    let file = fs::metadata(path).unwrap();
    let at = |seconds: i64, more: i64| seconds * 1_000_000_000 + more;
    let (written, changed) = (at(file.mtime(), file.mtime_nsec()), at(file.ctime(), file.ctime_nsec()));
    format!("elsewhere|{}|{}|{}|{written}|{changed}", file.dev(), file.ino(), file.size())
}

#[cfg(not(unix))]
fn identity(_: &std::path::Path) -> String {
    "elsewhere|0|0|0|0|0".into()
}

#[tokio::test]
async fn a_machine_that_was_lent_still_is() {
    let folder = Folder::new();
    let project = repository(&folder);
    let friends = Friends::new(&folder).await;
    let (before, here, there) = (&friends.before, friends.here(), friends.there());
    let own = before.thread(1, 900);
    let talk = json!({ "mode": "team", "resources": "", "remote": true, "paused": false });
    before.keep(&format!("coordination:{own}"), &talk);
    before.keep("shared-compute-host:shp_own", &json!(own));
    friends.associates("shp_own", [here.clone(), there.clone()], "active");

    let root = json!({ "rootId": own, "accountId": ACCOUNT, "checkoutPath": project });
    let result = |branch: &str| {
        json!({ "repository": "example.com/ada/shed", "branch": branch, "baseCommit": "a".repeat(40),
            "commit": "b".repeat(40), "dirty": false, "text": "The door is blue" })
    };
    let done = json!({ "worker": friends.worker(2, own), "result": result("boite/sub-0") });
    let done = friends.job("scj_done", "host", "done", done);
    friends.has_job("host", &done, with(root.clone(), json!({ "notified": hash(&done) })));
    let cut = json!({ "worker": friends.worker(3, own) });
    friends.has_job("host", &friends.job("scj_cut", "host", "running", cut), root.clone());
    let ends = json!({ "worker": friends.worker(4, own) });
    let ends = friends.job("scj_ends", "host", "running", ends);
    friends.has_job("host", &ends, with(root.clone(), json!({ "stopping": "cancelled" })));
    let theirs = json!({ "result": result("boite/sub-1") });
    friends.has_job("source", &friends.job("scj_theirs", "source", "done", theirs), json!({}));
    let given_up = json!({ "error": "Cancellation pending" });
    let given_up = friends.job("scj_given", "source", "uncertain", given_up);
    friends.has_job("source", &given_up, json!({ "cancelRequest": "enough" }));

    fs::write(project.join(".env"), "KEY=one\n").unwrap();
    let until = Time::now().0 + 600_000;
    let lent = json!({ "id": "sfo_one", "sharedProjectId": "shp_own", "path": ".env", "actions": ["read"],
        "jobId": null, "reason": "It asks", "expiresAt": until, "revokedAt": null });
    let root = host::real(&project).unwrap();
    let lent = json!({ "value": lent, "root": root, "identity": identity(&root.join(".env")), "revision": 3 });
    let sql = "INSERT INTO shared_file_overrides VALUES ('sfo_one', 'shp_own', ?1)";
    before.db.execute(sql, [lent.to_string()]).unwrap();
    let reviewer = json!({ "enabled": true, "providerId": "echo", "accountId": ACCOUNT, "model": null, "effort": null,
        "revokeOnViolation": true });
    let sql = "INSERT INTO shared_review_config VALUES ('shp_own', 1, ?1)";
    before.db.execute(sql, [reviewer.to_string()]).unwrap();
    for (seq, state) in (1..).zip([Some("done"), Some("running"), None]) {
        let deed = json!({ "id": format!("sae_{seq}"), "sharedProjectId": "shp_own", "action": "read",
            "actor": { "kind": "human", "project": there }, "decision": "allowed", "reason": "scoped-request",
            "classification": null, "jobId": null, "at": seq });
        let sql = "INSERT INTO shared_access_events VALUES (?1, 'sae_' || ?1, 'shp_own', ?2)";
        before.db.execute(sql, params![seq, deed.to_string()]).unwrap();
        let sql = "INSERT INTO shared_review_work VALUES ('sae_' || ?1, 'shp_own', 1, 'f', ?2, iif(?2 = 'done', 'srv_1', NULL))";
        state.map(|state| before.db.execute(sql, params![seq, state]).unwrap());
    }
    let verdict = json!({ "id": "srv_1", "sharedProjectId": "shp_own", "eventIds": ["sae_1"], "verdict": "legitimate",
        "reason": "It read.", "action": "none", "at": 2 });
    let sql = "INSERT INTO shared_review_verdicts VALUES ('srv_1', 'shp_own', ?1)";
    before.db.execute(sql, [verdict.to_string()]).unwrap();
    friends.before.left();

    let core = Core::start(&folder).await;
    // At once, while the conversations still come in: what the owner allows is looked at, and all of it holds.
    let compute = access(&here, 3)["compute"].take();
    let asked = json!({ "sharedProjectId": "shp_own", "compute": compute });
    let seen = core.ask::<AsItIs<Configure>>(asked).await;
    assert_eq!(seen["shared"]["access"][0]["revision"], 3, "nothing is new");
    all_here(&folder).await;
    let protection = &seen["protection"];
    assert_eq!(protection["activeOverrides"], if cfg!(unix) { 1 } else { 0 });
    assert_eq!(protection["reviewer"], "unavailable", "the last look was cut");

    let found = jobs(&core, own).await;
    assert_eq!(status(&found, "scj_done"), ("done", None));
    let restarted = Some("Host restarted; execution was not retried");
    assert_eq!(status(&found, "scj_cut"), ("uncertain", restarted), "what was at work is not tried twice");
    assert_eq!(status(&found, "scj_ends"), ("cancelled", None));
    assert_eq!(status(&found, "scj_theirs"), ("done", None));
    assert_eq!(status(&found, "scj_given"), ("uncertain", Some("Cancellation pending")));
    let told = "SELECT count(*) FROM shared_jobs WHERE data ->> 'is_here' AND data ->> 'told' = data ->> 'revision'";
    assert_eq!(count(&folder, told), 1, "Bob is yet to hear of the other two");
    let closed = "SELECT count(*) FROM documents WHERE id LIKE 'bound/%' OR id LIKE 'child/%' AND data ->> 'job'";
    assert_eq!(count(&folder, closed), 6, "whoever works for Bob stays in a closed room, and tells nobody here");

    let page = core.ask::<AsItIs<Activity>>(json!({ "threadId": own, "sharedProjectId": "shp_own" })).await;
    let events = page["events"].as_array().unwrap().iter().map(|one| one["id"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(events, ["sae_1", "sae_2", "sae_3"]);
    let verdicts = page["verdicts"].as_array().unwrap().iter().map(|one| &one["reason"]).collect::<Vec<_>>();
    assert_eq!(verdicts, ["It read.", "Review interrupted by core restart; inference was not replayed."]);
    core.stop().await;
}

/// What became of a job while nobody waited for it here is what became of its step.
#[tokio::test]
async fn steps_that_a_contact_does_go_on_there() {
    let folder = Folder::new();
    repository(&folder);
    let friends = Friends::new(&folder).await;
    let (before, here, there) = (&friends.before, friends.here(), friends.there());
    let own = before.thread(1, 900);
    friends.associates("shp_own", [here, there.clone()], "active");
    let result = json!({ "repository": "example.com/ada/shed", "branch": "boite/sub-1", "baseCommit": "a".repeat(40),
        "commit": "b".repeat(40), "dirty": false, "text": "The door is blue" });
    let jobs = [("built", "done", json!({ "result": result })), ("cut", "uncertain", json!({ "error": "It is away" }))];
    for (id, status, more) in jobs {
        friends.has_job("source", &friends.job(id, "source", status, more), json!({}));
    }
    let named = ["built", "cut", "gone"];
    let step = |id: &str| {
        json!({ "id": id, "task": "Paint", "compute": { "sharedProjectId": "shp_own", "host": there,
            "profileId": "conversation", "baseCommit": "a".repeat(40) } })
    };
    let node = |id: &str| {
        let (status, error) =
            if id == "cut" { ("waiting", Some("Interrupted by a core restart")) } else { ("running", None) };
        let lent = json!({ "requestId": id, "jobId": id, "host": there, "worker": null, "result": null });
        let one = json!({ "key": id, "index": null, "label": "", "threadId": null, "providerId": "echo", "model": null,
            "effort": null, "contextMode": null, "usage": null, "status": status, "attempts": 1, "task": "Paint",
            "result": null, "output": null, "error": error, "startedAt": 1, "finishedAt": null, "compute": lent });
        json!({ "id": id, "title": id, "profileId": null, "after": [], "forEach": null, "status": "running",
            "instances": [one], "error": null, "startedAt": 1, "finishedAt": null })
    };
    let nothing = json!({ "inputTokens": 0, "outputTokens": 0, "cacheReadTokens": 0, "cacheWriteTokens": 0,
        "costUsdEquivalent": null });
    let run = "wfr_00000000000000000001";
    let whole = json!({ "id": run, "rootThreadId": own, "name": "Ship", "status": "paused",
        "plan": { "name": "Ship", "steps": named.map(step) }, "nodes": named.map(node),
        "limits": { "maxConcurrent": 4, "maxSteps": 40 }, "error": null, "launchedBy": "agent", "templateId": null,
        "delivered": false, "usage": nothing, "createdAt": 1, "updatedAt": 1, "finishedAt": null });
    let sql = "INSERT INTO workflow_runs VALUES (?1, ?2, 'paused', ?3)";
    before.db.execute(sql, params![run, own.to_string(), whole.to_string()]).unwrap();
    friends.before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let run = core.ask::<AsItIs<workflows::Get>>(json!({ "threadId": own, "runId": run })).await;
    let one = |n: usize| {
        let one = &run["nodes"][n]["instances"][0];
        (one["status"].as_str().unwrap(), one["result"].as_str().or(one["error"].as_str()), one["compute"].is_null())
    };
    assert_eq!(run["status"], "paused");
    assert_eq!(one(0), ("done", Some("The door is blue"), false));
    assert_eq!(one(1), ("failed", Some("It is away"), false));
    assert_eq!(one(2), ("waiting", None, true), "nobody took that one, so it is asked for anew");
    core.stop().await;
}
