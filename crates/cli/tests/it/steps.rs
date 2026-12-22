//! What was done in a turn, for a client that does not read it.

use crate::core::{Core, Folder};
use api::{
    ThreadId, Time,
    permissions::ListParams,
    questions,
    steps::{Kind, Stepped, Steps, StepsParams, Work},
    turns::{self, TurnStatus},
};
use std::collections::BTreeMap;

async fn done(core: &Core, thread: ThreadId, since: Option<Time>) -> Vec<Work> {
    core.call::<Steps>(StepsParams { thread_ids: vec![thread], since }).await.turns
}

#[tokio::test]
async fn a_client_draws_a_turn_that_it_does_not_read() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let first = core.prompt(thread.id, "/think hard\n/tool hi; cat notes\n/tool rest\n/ask which one?").await;

    let mut told = BTreeMap::new();
    let mut follow = |Stepped { step, .. }: &Stepped| {
        told.insert(step.part_index, *step);
        step.kind == Kind::Wait
    };
    core.hear::<Stepped>(&mut follow).await;
    let asked = core.call::<questions::List>(ListParams { thread_id: Some(thread.id) }).await.remove(0);
    let params = questions::SkipParams { thread_id: thread.id, question_id: asked.id };
    core.call::<questions::Skip>(params).await;
    core.hear::<Stepped>(&mut follow).await;
    let first = core.finished(first.id).await;

    let [work] = &done(&core, thread.id, None).await[..] else { panic!("the last turn") };
    assert_eq!((work.turn_id, work.status), (first.id, TurnStatus::Done));
    let kinds: Vec<_> = work.steps.iter().map(|step| (step.kind, step.lines, step.failed)).collect();
    let expected = [(Kind::Think, 0), (Kind::Read, 1), (Kind::Run, 0), (Kind::Wait, 0)];
    assert_eq!(kinds, expected.map(|(kind, lines)| (kind, lines, false)));
    assert!(work.steps.iter().all(|step| step.finished_at.is_some_and(|end| end >= step.started_at)));
    // Whoever heard of each step knows the same.
    assert_eq!(told.into_values().collect::<Vec<_>>(), work.steps);

    // A call that was cut is one that failed.
    let second = core.prompt(thread.id, "/slow 60000\n/tool forever").await;
    core.hear::<Stepped>(|told| told.turn_id == second.id).await;
    let [work] = &done(&core, thread.id, None).await[..] else { panic!("the turn that runs") };
    assert_eq!((work.turn_id, work.steps.len(), work.steps[0].finished_at), (second.id, 1, None));
    core.call::<turns::Stop>(turns::StopParams { thread_id: thread.id, expected_turn_id: None }).await;
    core.finished(second.id).await;
    let since = |turns: Vec<Work>| turns.iter().map(|work| work.turn_id).collect::<Vec<_>>();
    let both = done(&core, thread.id, first.started_at).await;
    assert!(both[1].steps[0].failed);
    assert_eq!(since(both), [first.id, second.id]);
    assert_eq!(since(done(&core, thread.id, Some(Time(Time::now().0 + 60_000))).await), []);
    core.stop().await;
}
