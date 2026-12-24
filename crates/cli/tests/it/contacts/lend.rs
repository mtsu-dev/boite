//! Work that the agent of one owner has done on the machine of the other.

use super::{
    Person,
    closed::has_walls,
    letters::Desk,
    meet,
    moves::people,
    shared::{agree, associate},
    through::opened,
};
use crate::{
    core::{git, repository},
    group::AsItIs,
    mcp::Agent,
    workflows::when,
};
use api::{
    Problem, ThreadId,
    contacts::Update,
    questions::Asked,
    shared::{CancelJob, Changed, Configure, GetJob, Host, HostOf, Jobs, Models, Revoke, SendJob, StartJob, Threads},
    turns::Finished,
    workflows::{self, RunStatus},
};
use client::Client;
use serde_json::{Value, json};
use std::time::Duration;

/// Where both have the project from.
const ORIGIN: &str = "https://example.com/ada/shed.git";

/// A machine that is lent, and the agent of somebody else who has work for it.
struct Loan {
    ada: Desk,
    bob: Desk,
    /// The machine of hers that is linked to him, where that is another one.
    _between: Option<Desk>,
    place: Value,
    id: String,
    /// The last commit that both have.
    base: String,
}

/// Both have the project. Gives its last commit.
fn both_have_it(host: &Person, guest: &Person) -> String {
    let project = repository(&host.folder);
    git(&project, &["remote", "add", "origin", ORIGIN]);
    let copy = guest.folder.path().join("project");
    git(&copy, &["clone", "-q", project.to_str().unwrap(), "."]);
    git(&copy, &["remote", "set-url", "origin", ORIGIN]);
    git(&copy, &["rev-parse", "HEAD"])
}

impl Loan {
    async fn new(host: Person, mut guest: Person) -> Self {
        let base = both_have_it(&host, &guest);
        let (host, [host_id, guest_id]) = meet(host, &mut guest).await;
        let mut ada = Desk::new(host, &host_id, "I paint the shed").await;
        let mut bob = Desk::new(guest, &guest_id, "I buy the paint").await;
        let id = associate(&mut ada, &mut bob).await;
        bob.listens(&id).await;
        Self { place: ada.place(), ada, bob, _between: None, id, base }
    }

    /// The same where another machine of hers is linked to him.
    async fn behind(before: &[&str]) -> Option<Self> {
        let [ada, barn, bob] = people(before).await?;
        let base = both_have_it(&barn, &bob);
        let [ada, mut barn, mut bob] = opened([ada, barn, bob]).await;
        let place = barn.place_behind(&ada);
        let id = agree((bob.place(), &mut bob), (place.clone(), &mut barn), "first").await;
        bob.listens(&id).await;
        Some(Self { ada: barn, bob, _between: Some(ada), place, id, base })
    }

    /// Ada lets Bob's agents take one of hers, or no longer.
    async fn lend(&mut self, enabled: bool) {
        let compute = json!({ "enabled": enabled, "profiles": ["conversation"], "permissionMode": "default",
            "maxConcurrent": 1 });
        let asked = json!({ "sharedProjectId": self.id, "compute": compute, "computeThreadId": self.ada.thread });
        self.ada.core().ask::<AsItIs<Configure>>(asked).await;
        let is_lent = |access: &Value| access["compute"]["enabled"] == true;
        self.bob.finds(|one| one["shared"]["access"].as_array().unwrap().iter().any(is_lent) == enabled).await;
    }

    fn scope(&self, more: Value) -> Value {
        let mut all = json!({ "threadId": self.bob.thread, "sharedProjectId": self.id });
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        all
    }

    /// Bob's conversation asks for something.
    async fn start(&self, name: &str, task: &str, more: Value) -> Result<Value, Problem> {
        let mut asked = self.scope(json!({ "requestId": name, "host": self.place, "profileId": "conversation",
            "task": task, "baseCommit": self.base }));
        asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.bob.core().attempt::<AsItIs<StartJob>>(asked).await
    }

    /// A job as Bob's side knows it, once `status` is what became of it.
    async fn became(&mut self, job: &Value, status: &str) -> Value {
        loop {
            let all = self.bob.core().ask::<AsItIs<Jobs>>(self.scope(json!({}))).await;
            let found = all.as_array().unwrap().iter().find(|it| it["id"] == job["id"]).unwrap().clone();
            if found["status"] == status {
                return found;
            }
            assert!(!["done", "failed"].contains(&found["status"].as_str().unwrap()), "not {status}: {found}");
            self.bob.person.core.hear::<Changed>(|_| true).await;
        }
    }

    /// The same as Ada's side knows it.
    async fn here(&self, job: &Value) -> Value {
        let scope = json!({ "threadId": self.ada.thread, "sharedProjectId": self.id });
        let all = self.ada.core().ask::<AsItIs<Jobs>>(scope).await;
        all.as_array().unwrap().iter().find(|it| it["id"] == job["id"]).unwrap().clone()
    }
}

async fn is_lent(mut loan: Loan) {
    let models = loan.scope(json!({ "host": loan.place }));
    loan.bob.core().refused::<Models>(models.clone()).await;
    let early = loan.start("early", "Paint the door", json!({})).await.unwrap_err();
    assert_eq!(early.message, "compute: the remote host has not offered this profile");

    loan.lend(true).await;
    let of = json!({ "sharedProjectId": loan.id });
    let Host { thread_id } = loan.ada.core().ask::<HostOf>(of).await;
    assert_eq!(thread_id, Some(loan.ada.thread));
    let routes = loan.bob.core().ask::<AsItIs<Models>>(models).await;
    let route = &routes[0];
    assert_eq!((&route["profileId"], &route["providerId"]), (&json!("conversation"), &json!("echo")));
    assert_eq!(route["protection"], json!({ "supported": true, "boundary": "no-tools" }));
    loan.start("other", "Paint the door", json!({ "profileId": "other" })).await.unwrap_err();
    loan.start("nowhere", "Paint the door", json!({ "baseCommit": "0".repeat(40) })).await.unwrap_err();

    // It is done once, however often it is asked for, and git says what came of it.
    let job = loan.start("door", "Paint the door", json!({})).await.unwrap();
    let again = loan.start("door", "Paint the door", json!({})).await.unwrap();
    assert_eq!(again["id"], job["id"]);
    loan.start("door", "Paint the roof", json!({})).await.unwrap_err();
    let done = loan.became(&job, "done").await;
    let result = &done["result"];
    assert!(result["text"].as_str().unwrap().contains("Paint the door"), "{result}");
    assert_eq!((&result["commit"], &result["dirty"]), (&json!(loan.base), &json!(false)));
    assert!(result["branch"].as_str().unwrap().starts_with("boite/sub-"));
    assert_eq!(loan.here(&job).await["result"], *result);
    // Nobody finds the one that did it among those who work there. One that did not change yet names it.
    let found = loan.bob.core().ask::<AsItIs<Threads>>(loan.scope(json!({}))).await;
    let worker = &done["worker"]["threadId"];
    let is_found = found["threads"].as_array().unwrap().iter().any(|one| one["ref"]["threadId"] == *worker);
    assert_eq!(is_found, loan.ada.person.is_shipped, "{found}");

    // One that is done takes more.
    let more = loan.scope(json!({ "jobId": job["id"], "text": "And the roof", "requestId": "roof" }));
    loan.bob.core().ask::<AsItIs<SendJob>>(more).await;
    let done = loan.became(&job, "done").await;
    assert!(done["result"]["text"].as_str().unwrap().contains("And the roof"), "{done}");

    // A step of a workflow is done there too, and what it says goes into the next one.
    let steps = json!([
        { "id": "gate", "task": "Paint the gate", "compute": {
            "sharedProjectId": loan.id, "host": loan.place, "profileId": "conversation",
            "baseCommit": loan.base } },
        { "id": "next", "task": "After {{gate}}" },
    ]);
    let plan = |steps: &Value| {
        json!({ "threadId": loan.bob.thread, "requestId": "paint",
        "plan": { "name": "Paint", "steps": steps } })
    };
    let mut other = steps.clone();
    other[0]["compute"]["profileId"] = json!("other");
    let why = loan.bob.core().refused::<workflows::Start>(plan(&other)).await.message;
    assert_eq!(why, "compute.profileId: step gate must use an explicitly offered host profile");
    let run = loan.bob.core().ask::<workflows::Start>(plan(&steps)).await;
    let run = when(&mut loan.bob.person.core, &run, |run| run.status != RunStatus::Running).await;
    assert_eq!((run.status, &run.error), (RunStatus::Done, &None));
    let gate = &run.nodes[0].instances[0];
    let lent = gate.compute.as_ref().unwrap();
    assert_eq!((gate.thread_id, &lent.result.as_ref().unwrap().commit), (None, &loan.base));
    assert!(run.nodes[1].instances[0].task.as_ref().unwrap().contains("Paint the gate"));

    // No more than the owner allows at once, and one that is given up stops there too.
    let held = loan.start("held", "[question]", json!({})).await.unwrap();
    let full = loan.start("full", "Paint the fence", json!({})).await.unwrap_err();
    assert!(full.message.contains("compute.maxConcurrent"), "{full:?}");
    let named = loan.scope(json!({ "jobId": held["id"], "requestId": "cancel" }));
    let ended = loan.bob.core().ask::<AsItIs<CancelJob>>(named).await;
    assert_eq!((&ended["status"], &ended["result"]), (&json!("cancelled"), &Value::Null));
    assert_eq!(loan.here(&held).await["status"], "cancelled");
    let seen = loan.bob.core().ask::<AsItIs<GetJob>>(loan.scope(json!({ "jobId": held["id"] }))).await;
    assert_eq!(seen["status"], "cancelled");

    // Nothing goes on that the owner no longer lends.
    let held = loan.start("last", "[question]", json!({})).await.unwrap();
    loan.lend(false).await;
    loan.became(&held, "revoked").await;
    // One that did not change yet first waits for its agent to stop.
    while loan.ada.person.is_shipped && loan.here(&held).await["status"] == "uncertain" {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(loan.here(&held).await["status"], "revoked");
    loan.start("late", "Paint the fence", json!({})).await.unwrap_err();
}

#[tokio::test]
async fn an_agent_has_work_done_on_the_machine_of_somebody_else() {
    is_lent(Loan::new(Person::new("Ada").await, Person::new("Bob").await).await).await;
}

#[tokio::test]
async fn a_machine_that_did_not_change_yet_is_lent() {
    let Some(shipped) = Person::shipped("Ada").await else { return };
    is_lent(Loan::new(shipped, Person::new("Bob").await).await).await;
}

#[tokio::test]
async fn a_machine_is_lent_to_one_that_did_not_change_yet() {
    let Some(shipped) = Person::shipped("Bob").await else { return };
    is_lent(Loan::new(Person::new("Ada").await, shipped).await).await;
}

#[tokio::test]
async fn a_machine_behind_another_is_lent() {
    is_lent(Loan::behind(&[]).await.unwrap()).await;
}

#[tokio::test]
async fn a_machine_behind_one_that_did_not_change_yet_is_lent() {
    let Some(loan) = Loan::behind(&["Ada"]).await else { return };
    is_lent(loan).await;
}

#[tokio::test]
async fn one_that_did_not_change_yet_behind_another_is_lent() {
    let Some(loan) = Loan::behind(&["Barn"]).await else { return };
    is_lent(loan).await;
}

#[tokio::test]
async fn a_machine_behind_another_is_lent_to_one_that_did_not_change_yet() {
    let Some(loan) = Loan::behind(&["Bob"]).await else { return };
    is_lent(loan).await;
}

/// Both Boites change, one after the other: nobody agrees to anything again, and what was done once is not done twice.
#[tokio::test]
async fn a_machine_stays_lent_when_both_boites_change() {
    let Some(host) = Person::shipped("Ada").await else { return };
    let mut loan = Loan::new(host, Person::shipped("Bob").await.unwrap()).await;
    loan.lend(true).await;
    let door = loan.start("door", "Paint the door", json!({})).await.unwrap();
    let done = loan.became(&door, "done").await;
    let held = loan.start("held", "[question]", json!({})).await.unwrap();
    loan.became(&held, "running").await;

    loan.ada.person = loan.ada.person.renewed().await;
    assert_eq!(loan.here(&door).await["result"], done["result"]);
    let [ada, bob] = [loan.ada.person.id().await, loan.bob.person.id().await];
    let url = loan.ada.core().url.clone();
    loan.bob.core().ask::<AsItIs<Update>>(json!({ "coreId": ada, "url": url })).await;
    loan.ada.person.linked(&bob).await;
    let cut = loan.became(&held, "uncertain").await;
    assert_eq!(cut["error"], "Host restarted; execution was not retried");
    // It has the only place there until whoever asked for it gives it up.
    let named = loan.scope(json!({ "jobId": held["id"], "requestId": "cancel" }));
    assert_eq!(loan.bob.core().ask::<AsItIs<CancelJob>>(named).await["status"], "cancelled");
    let gate = loan.start("gate", "Paint the gate", json!({})).await.unwrap();
    loan.became(&gate, "done").await;

    loan.bob.person = loan.bob.person.renewed().await;
    loan.bob.person.linked(&ada).await;
    loan.bob.listens(&loan.id).await;
    let again = loan.start("door", "Paint the door", json!({})).await.unwrap();
    assert_eq!((&again["id"], &again["result"]), (&door["id"], &done["result"]));
    let more = loan.scope(json!({ "jobId": door["id"], "text": "And the roof", "requestId": "roof" }));
    loan.bob.core().ask::<AsItIs<SendJob>>(more).await;
    let done = loan.became(&door, "done").await;
    assert!(done["result"]["text"].as_str().unwrap().contains("And the roof"), "{done}");
    let fence = loan.start("fence", "Paint the fence", json!({})).await.unwrap();
    loan.became(&fence, "done").await;
    // Whose agent does it is told nothing of what it answered.
    let turns = "SELECT count(*) FROM turns WHERE thread = ?1";
    let journal = loan.ada.person.folder.journal();
    let turns = journal.query_row(turns, [loan.ada.thread.to_string()], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(turns, 1);
}

/// Work that was refused is not done later, once there is room for it.
#[tokio::test]
async fn work_that_was_refused_never_starts() {
    let mut loan = Loan::new(Person::new("Ada").await, Person::new("Bob").await).await;
    loan.lend(true).await;
    // More than these at once is too much from one contact.
    for round in 0..10 {
        let held = loan.start(&format!("held-{round}"), "[question]", json!({})).await.unwrap();
        let full = loan.start(&format!("full-{round}"), "[question]", json!({})).await.unwrap_err();
        assert!(full.message.contains("compute.maxConcurrent"), "{full:?}");
        let named = loan.scope(json!({ "jobId": held["id"], "requestId": format!("cancel-{round}") }));
        loan.bob.core().ask::<AsItIs<CancelJob>>(named).await;
    }
    let scope = json!({ "threadId": loan.ada.thread, "sharedProjectId": loan.id });
    let taken = loan.ada.core().ask::<AsItIs<Jobs>>(scope).await;
    let names = taken.as_array().unwrap().iter().map(|job| job["requestId"].as_str().unwrap());
    assert!(names.clone().count() == 10 && names.clone().all(|name| name.starts_with("held-")), "{taken}");
}

/// What became of a job, and that all of it ended, is heard by a machine that was off then.
#[tokio::test]
async fn a_machine_that_was_off_hears_what_became_of_it() {
    let mut loan = Loan::new(Person::new("Ada").await, Person::new("Bob").await).await;
    loan.lend(true).await;
    let job = loan.start("door", "Paint the door [question]", json!({})).await.unwrap();
    let asked = loan.ada.person.core.hear::<Asked>(|_| true).await.0;
    let answered = async {
        loan.ada.core().reply(&asked, "yes").await;
        loan.ada.person.core.hear::<Finished>(|turn| turn.0.thread_id == asked.thread_id).await;
    };
    loan.bob.person = loan.bob.person.away(answered).await;
    // The conversation it worked beside has nothing to do with it.
    assert_eq!(loan.ada.core().first_messages(loan.ada.thread).await.len(), 2);
    loan.bob.listens(&loan.id).await;
    let done = loan.became(&job, "done").await;
    assert_eq!((&done["worker"]["threadId"], &done["result"]["commit"]), (&json!(asked.thread_id), &json!(loan.base)));

    let end = json!({ "sharedProjectId": loan.id, "requestId": "end" });
    let ended = async { drop(loan.ada.core().ask::<AsItIs<Revoke>>(end).await) };
    loan.bob.person = loan.bob.person.away(ended).await;
    loan.bob.one("revoked").await;
    let problem = loan.bob.core().refused::<AsItIs<GetJob>>(loan.scope(json!({ "jobId": job["id"] }))).await;
    assert!(problem.message.contains("not active"), "{problem:?}");
}

/// The worker commits what it made in its closed room, on a branch of its own.
#[tokio::test]
async fn what_was_made_for_somebody_else_is_a_commit() {
    if !has_walls() {
        return;
    }
    let mut loan = Loan::new(Person::new("Ada").await, Person::new("Bob").await).await;
    loan.lend(true).await;
    let project = loan.ada.person.folder.path().join("project");
    git(&project, &["config", "user.name", "Ada"]);
    git(&project, &["config", "user.email", "ada@example.com"]);
    let task = "[spawn:printenv BOITE_AGENT_TOKEN] [question]";
    let asked = loan.scope(json!({ "requestId": "door", "host": loan.place, "profileId": "conversation",
        "task": task, "baseCommit": loan.base }));
    // Bob's agent asks for it here, with what it was given to speak for its conversation.
    let agent = Agent::new(&mut loan.bob.person.core, loan.bob.thread).await;
    let (hand, ..) = Client::connect(&loan.bob.core().url, &agent.token, "boite").await.unwrap();
    let job = hand.call::<AsItIs<StartJob>>(&serde_json::from_value(asked).unwrap()).await.unwrap();
    let worker = loan.became(&job, "running").await["worker"]["threadId"].clone();
    loan.ada.thread = serde_json::from_value::<ThreadId>(worker).unwrap();
    let asked = loan.ada.person.core.hear::<Asked>(|_| true).await.0;
    assert_eq!(asked.thread_id, loan.ada.thread);
    let said = loan.ada.core().last_words(loan.ada.thread).await;
    let is_token =
        |word: &&str| word.len() > 30 && word.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    let agent = Agent::of(loan.ada.core(), said.split_whitespace().find(is_token).unwrap());

    loan.ada.runs(&agent, "echo blue > door.txt").await.unwrap();
    // A commit that fails leaves nothing in the way of the next one.
    git(&project, &["config", "user.name", ""]);
    let failed = loan.ada.uses(&agent, "boite_commit", json!({ "message": "Paint the door" })).await.unwrap_err();
    assert!(failed.contains("git commit failed"), "{failed}");
    git(&project, &["config", "user.name", "Ada"]);
    let commit = loan.ada.uses(&agent, "boite_commit", json!({ "message": "Paint the door" })).await.unwrap();
    loan.ada.core().reply(&asked, "yes").await;
    let done = loan.became(&job, "done").await;
    let result = &done["result"];
    assert_eq!((&result["commit"], &result["dirty"]), (&json!(commit), &json!(false)));
    assert_eq!(result["baseCommit"], loan.base);
    assert_eq!(git(&project, &["show", &format!("{commit}:door.txt")]), "blue");
    assert_eq!(git(&project, &["rev-parse", &format!("{commit}^")]), loan.base);
    assert_eq!(git(&project, &["rev-parse", result["branch"].as_str().unwrap()]), commit);
}
