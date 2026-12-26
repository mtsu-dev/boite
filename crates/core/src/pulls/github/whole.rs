//! All that GitHub shows of one pull request, in one answer: what a watch and a review need.

use super::{Answer, LINK, LIST, Pull, ask, missing, nodes, pull, text};
use crate::order;
use crate::pulls::{
    address::Address,
    reading::{BaseRun, Reading, Run, RunState},
    remarks::{Remark, RemarkKind},
};
use api::{
    Time,
    pulls::{PullState, Queue},
};
use serde_json::Value;

const FAILED: [&str; 6] = ["FAILURE", "CANCELLED", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE", "ERROR"];
/// Pages of checks past the first and the last hundred.
const PAGES: usize = 5;

/// What people wrote is the bulk of it, and only asked for when there is something new. The lists that are there
/// anyway move with whatever they write or change.
const ALL: &str = "
query($owner: String!, $name: String!, $number: Int!, $remarks: Boolean!) {
  viewer { login }
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    @LINK body mergeable mergeStateStatus updatedAt closedAt
    mergedBy { login } mergeQueueEntry { position }
    timelineItems(last: 1, itemTypes: CLOSED_EVENT) { nodes { ... on ClosedEvent { actor { login } } } }
    commits(last: 1) { nodes { commit { statusCheckRollup {
      first: contexts(first: 100) { totalCount pageInfo { endCursor } nodes { ...Run } }
      last: contexts(last: 100) { nodes { ...Run } }
    } } } }
    baseRef {
      refUpdateRule { requiredStatusCheckContexts }
      rules(first: 100) { nodes { parameters {
        ... on RequiredStatusChecksParameters { requiredStatusChecks { context } }
      } } }
      target { ... on Commit { oid statusCheckRollup {
        first: contexts(first: 100) { nodes { ...Ran } } last: contexts(last: 100) { nodes { ...Ran } }
      } } }
    }
    count: comments { totalCount }
    moved: comments(first: 50, orderBy: { field: UPDATED_AT, direction: DESC }) {
      nodes { lastEditedAt ...Said @include(if: $remarks) }
    }
    reworded: reviews(last: 50) { totalCount nodes { lastEditedAt } }
    threads: reviewThreads { totalCount }
    asked: reviewRequests(first: 100) { nodes { id } }
    refused: reviews(last: 100, states: [CHANGES_REQUESTED]) { nodes { id } }
    comments(last: 100) @include(if: $remarks) { totalCount pageInfo { startCursor } nodes { ...Said } }
    reviews(last: 100) @include(if: $remarks) { totalCount nodes {
      ...Said url state
      comments(first: 100) { totalCount nodes { ...Said url path line replyTo { id } } }
    } }
  } }
}";
const RAN: &str = "
fragment Ran on StatusCheckRollupContext {
  ... on CheckRun {
    name status conclusion detailsUrl startedAt completedAt
    checkSuite { workflowRun { workflow { name } } }
  }
  ... on StatusContext { context state targetUrl createdAt }
}
fragment Run on StatusCheckRollupContext {
  ...Ran
  ... on CheckRun { isRequired(pullRequestNumber: $number) }
  ... on StatusContext { isRequired(pullRequestNumber: $number) }
}";
const SAID: &str = "
fragment Said on Comment {
  id body createdAt publishedAt lastEditedAt author { __typename login } ... on IssueComment { url }
}";
/// The checks between the first hundred and the last.
const CHECKS: &str = "commits(last: 1) { nodes { commit { oid statusCheckRollup {
  contexts(first: 100, after: $cursor) { pageInfo { endCursor } nodes { ...Run } }
} } } }";
const EARLIER: &str = "comments(last: 100, before: $cursor) { totalCount nodes { ...Said } }";

/// All there is to know of it, for a watch.
pub async fn read(address: &Address, remarks: bool) -> Answer<Reading> {
    let at = Time::now();
    let given = [("number", address.number.to_string()), ("remarks", remarks.to_string())];
    let query = [&ALL.replace("@LINK", LINK), RAN, SAID].concat();
    let found = ask(&address.repository, &query, &[], &given).await?;
    let node = &found["repository"]["pullRequest"];
    let Some(mut reading) = reading(node, text(&found["viewer"]["login"]), at, remarks) else {
        return Err(missing(address));
    };
    let first = &rollup(node)["first"];
    let middle = first["totalCount"].as_u64().unwrap_or(0).saturating_sub(2 * LIST);
    if middle > 0 && reading.link.state == PullState::Open {
        others(address, &mut reading, text(&first["pageInfo"]["endCursor"]), middle).await?;
    }
    Ok(reading)
}

/// The same for a person, who also reads what was said before the last hundred comments.
pub async fn review(address: &Address) -> Answer<Reading> {
    let mut reading = read(address, true).await?;
    if let Some(before) = &reading.earlier {
        let page = more(address, EARLIER, SAID, before).await?;
        let mut before = said(&page);
        reading.more |= page["comments"]["totalCount"].as_u64() > Some(2 * LIST);
        before.append(reading.remarks.get_or_insert_default());
        reading.remarks = Some(before);
    }
    Ok(reading)
}

/// Reads the checks in the middle, unless the branch moved meanwhile.
async fn others(address: &Address, reading: &mut Reading, mut cursor: String, mut left: u64) -> Answer<()> {
    let mut found = std::mem::take(&mut reading.runs);
    for _ in 0..PAGES {
        let page = more(address, CHECKS, RAN, &cursor).await?;
        let contexts = &rollup(&page)["contexts"];
        let (tip, count) = (text(&commit(&page)["oid"]), nodes(contexts).count() as u64);
        if tip != reading.head || count == 0 {
            break;
        }
        found.extend(nodes(contexts).map(run));
        cursor = text(&contexts["pageInfo"]["endCursor"]);
        left = left.saturating_sub(count);
        if left == 0 || cursor.is_empty() {
            break;
        }
    }
    reading.runs = runs(found);
    Ok(())
}

/// One more page of a list of a pull request.
async fn more(address: &Address, list: &str, fragments: &str, cursor: &str) -> Answer<Value> {
    let query = format!(
        "query($owner: String!, $name: String!, $number: Int!, $cursor: String!) \
         {{ repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ {list} }} }} }}{fragments}"
    );
    let given = [("number", address.number.to_string())];
    let mut found = ask(&address.repository, &query, &[("cursor", cursor)], &given).await?;
    Ok(found["repository"]["pullRequest"].take())
}

fn commit(node: &Value) -> &Value {
    nodes(&node["commits"]).next().map_or(&Value::Null, |node| &node["commit"])
}

fn rollup(node: &Value) -> &Value {
    &commit(node)["statusCheckRollup"]
}

fn reading(node: &Value, viewer: String, at: Time, remarks: bool) -> Option<Reading> {
    let Pull { link, tip, .. } = pull(node, at)?;
    let (rollup, base, state) = (rollup(node), &node["baseRef"], text(&node["mergeStateStatus"]));
    let closer = nodes(&node["timelineItems"]).next().map(|event| text(&event["actor"]["login"]));
    let by = [text(&node["mergedBy"]["login"]), closer.unwrap_or_default()].into_iter().find(|by| !by.is_empty());
    let ids = |list: &str| nodes(&node[list]).map(|node| text(&node["id"])).collect();
    Some(Reading {
        head: tip,
        runs: runs(both(rollup)),
        required: required(base),
        base: base_failure(&base["target"]),
        base_head: text(&base["target"]["oid"]),
        asked: ids("asked"),
        refused: ids("refused"),
        conflicting: match node["mergeable"].as_str() {
            Some("CONFLICTING") => Some(true),
            Some("MERGEABLE") => Some(false),
            _ => None,
        },
        behind: (state != "UNKNOWN").then_some(state == "BEHIND"),
        queue: Some(&node["mergeQueueEntry"])
            .filter(|entry| entry.is_object())
            .map(|entry| Queue { position: entry["position"].as_u64().map_or(1, |at| at.max(1) as u32) }),
        closed_by: by.filter(|_| link.state != PullState::Open),
        closed_at: node["closedAt"].as_str().map(str::to_string),
        stamp: stamp(node),
        remarks: remarks.then(|| said(node)),
        more: remarks
            && (cut(&node["reviews"])
                || nodes(&node["reviews"]).any(|review| cut(&review["comments"]))
                || rollup["first"]["totalCount"].as_u64() > Some((2 + PAGES as u64) * LIST)),
        earlier: node["comments"]["pageInfo"]["startCursor"]
            .as_str()
            .filter(|_| cut(&node["comments"]))
            .map(str::to_string),
        body: text(&node["body"]),
        viewer,
        link,
    })
}

/// What a base asks for, by its rules and by those that were there before them.
fn required(base: &Value) -> Vec<String> {
    let rules = nodes(&base["rules"]).filter_map(|rule| rule["parameters"]["requiredStatusChecks"].as_array());
    let older = base["refUpdateRule"]["requiredStatusCheckContexts"].as_array();
    let named = rules.flatten().map(|check| text(&check["context"])).chain(older.into_iter().flatten().map(text));
    let mut required: Vec<_> = named.filter(|name| !name.is_empty()).collect();
    required.sort();
    required.dedup();
    required
}

/// Moves with whatever people write, change or take back.
fn stamp(node: &Value) -> String {
    let count = |list: &str| node[list]["totalCount"].as_u64().unwrap_or(0).to_string();
    let edited = |list: &str| nodes(&node[list]).map(|node| text(&node["lastEditedAt"])).max().unwrap_or_default();
    let updated = text(&node["updatedAt"]);
    [updated, count("count"), edited("moved"), count("reworded"), edited("reworded"), count("threads")].join(" ")
}

/// Whether GitHub has more of a list than it gave.
fn cut(list: &Value) -> bool {
    list["totalCount"].as_u64().unwrap_or(0) > nodes(list).count() as u64
}

/// The first and the last hundred of a list of checks.
fn both(rollup: &Value) -> impl Iterator<Item = Run> {
    nodes(&rollup["first"]).chain(nodes(&rollup["last"])).map(run)
}

/// One run a check. A commit has several of one name when a workflow listens to more than one event: one that still
/// goes on outranks those that ended, and else the last has the word.
fn runs(all: impl IntoIterator<Item = Run>) -> Vec<Run> {
    let mut runs: Vec<Run> = vec![];
    for mut run in all {
        match runs.iter_mut().find(|known| known.name == run.name) {
            Some(known) => {
                run.required |= known.required;
                known.required = run.required;
                if known.rank() < run.rank() {
                    *known = run;
                }
            }
            None => runs.push(run),
        }
    }
    runs
}

fn run(node: &Value) -> Run {
    let required = node["isRequired"] == true;
    if node["context"].is_string() {
        let conclusion = text(&node["state"]);
        return Run {
            name: text(&node["context"]),
            workflow: None,
            state: match conclusion.as_str() {
                "PENDING" | "EXPECTED" => RunState::Running,
                "SUCCESS" => RunState::Passed,
                _ => RunState::Failed,
            },
            conclusion,
            url: text(&node["targetUrl"]),
            started: text(&node["createdAt"]),
            finished: String::new(),
            required,
        };
    }
    let (name, workflow) = (text(&node["name"]), text(&node["checkSuite"]["workflowRun"]["workflow"]["name"]));
    let (status, conclusion) = (text(&node["status"]), text(&node["conclusion"]));
    let state = match status.as_str() {
        "COMPLETED" if FAILED.contains(&conclusion.as_str()) => RunState::Failed,
        "COMPLETED" => RunState::Passed,
        _ => RunState::Running,
    };
    Run {
        name: if workflow.is_empty() { name } else { format!("{workflow} / {name}") },
        workflow: Some(workflow),
        conclusion: if state == RunState::Running { status } else { conclusion },
        state,
        url: text(&node["detailsUrl"]),
        started: text(&node["startedAt"]),
        finished: text(&node["completedAt"]),
        required,
    }
}

/// The first check that failed on the base.
fn base_failure(target: &Value) -> Option<BaseRun> {
    let failed = runs(both(&target["statusCheckRollup"])).into_iter().filter(|run| run.state == RunState::Failed);
    let first = failed.min_by_key(|run| run.at().to_string())?;
    Some(BaseRun { sha: text(&target["oid"]), run: first })
}

/// The oldest first, each once: an old comment that was changed is in two lists.
fn said(node: &Value) -> Vec<Remark> {
    let mut remarks: Vec<Remark> = vec![];
    for node in nodes(&node["comments"]).chain(nodes(&node["moved"]).filter(|node| node["id"].is_string())) {
        let remark = remark(node, RemarkKind::Comment);
        if !remarks.iter().any(|known| known.id == remark.id) {
            remarks.push(remark);
        }
    }
    for review in nodes(&node["reviews"]) {
        remarks.push(remark(review, RemarkKind::Review));
        remarks.extend(nodes(&review["comments"]).map(|node| Remark {
            path: node["path"].as_str().map(str::to_string),
            line: node["line"].as_u64().map(|line| line as u32),
            ..remark(node, RemarkKind::Line { reply: node["replyTo"].is_object() })
        }));
    }
    order::by(&mut remarks, |a, b| a.at.cmp(&b.at));
    remarks
}

fn remark(node: &Value, kind: RemarkKind) -> Remark {
    let bot = node["author"]["__typename"] == "Bot";
    // A line is written before the review it belongs to is sent.
    let at = text(if node["publishedAt"].is_string() { &node["publishedAt"] } else { &node["createdAt"] });
    Remark {
        id: text(&node["id"]),
        author: text(&node["author"]["login"]),
        bot,
        body: text(&node["body"]),
        url: text(&node["url"]),
        edited: node["lastEditedAt"].as_str().filter(|edited| bot && **edited > *at).map(str::to_string),
        at,
        path: None,
        line: None,
        state: node["state"].as_str().map(str::to_string),
        kind,
    }
}
