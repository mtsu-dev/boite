//! What GitHub says of a pull request, read through the `gh` of the person and under their login. Nothing else starts
//! `gh`, and nothing here writes to GitHub.

use super::{
    news::{BaseRun, Reading, Run, RunState},
    remarks::{Remark, RemarkKind},
};
use crate::{error::Error, policy};
use api::{
    Time,
    policy::Rule,
    pulls::{LinkedPullRequest, PauseReason, PullState, Queue},
};
use serde_json::Value;
use std::{env, time::Duration};
use tokio::{process::Command, sync::Semaphore};

const PATIENCE: Duration = Duration::from_secs(10);
/// However many conversations ask.
static AT_ONCE: Semaphore = Semaphore::const_new(2);
const FAILED: [&str; 6] = ["FAILURE", "CANCELLED", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE", "ERROR"];
const GITHUB: &str = "github.com";

const LINK: &str = "number url title state isDraft headRefName baseRefName isCrossRepository \
                    headRepository { nameWithOwner }";
const LAST: &str = "pullRequests(first: 100, orderBy: { field: UPDATED_AT, direction: DESC })";
/// Everything a watch and a review need, in one answer. What people wrote is the bulk of it, and only asked for when
/// there is something new.
const ALL: &str = "
query($owner: String!, $name: String!, $number: Int!, $remarks: Boolean!) {
  viewer { login }
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    @LINK body mergeable mergeStateStatus headRefOid updatedAt closedAt
    mergedBy { login } mergeQueueEntry { position }
    timelineItems(last: 1, itemTypes: CLOSED_EVENT) { nodes { ... on ClosedEvent { actor { login } } } }
    commits(last: 1) { nodes { commit { statusCheckRollup {
      first: contexts(first: 100) { totalCount nodes { ...Run } } last: contexts(last: 100) { nodes { ...Run } }
    } } } }
    baseRef {
      refUpdateRule { requiredStatusCheckContexts }
      rules(first: 100) { nodes { parameters {
        ... on RequiredStatusChecksParameters { requiredStatusChecks { context } }
      } } }
      target { ... on Commit { oid statusCheckRollup { contexts(first: 100) { nodes { ...Ran } } } } }
    }
    count: comments { totalCount }
    comments(last: 100) @include(if: $remarks) { totalCount nodes { ...Said url } }
    reviews(last: 100) @include(if: $remarks) { totalCount nodes { ...Said url state } }
    reviewThreads(last: 50) @include(if: $remarks) { totalCount nodes {
      path line comments(last: 50) { totalCount nodes { ...Said url replyTo { id } } }
    } }
  } }
}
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
}
fragment Said on Comment { id body createdAt publishedAt author { __typename login } }";

/// Why GitHub gave no answer, in words for the person.
#[derive(Clone, Debug)]
pub struct Silence {
    pub reason: PauseReason,
    pub message: String,
}

pub type Answer<T> = Result<T, Silence>;

impl From<Silence> for Error {
    fn from(Silence { message, .. }: Silence) -> Self {
        Self::Refused(message)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Repository {
    pub host: String,
    /// `owner/name`.
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub repository: Repository,
    pub number: u64,
}

/// The one `gh` speaks to.
pub fn host() -> String {
    env::var("GH_HOST").ok().filter(|host| !host.is_empty()).unwrap_or(GITHUB.into()).to_lowercase()
}

impl Address {
    /// Of `https://host/owner/name/pull/1`, and whatever a browser adds after it.
    pub fn of(url: &str) -> Option<Self> {
        let rest = url.trim().strip_prefix("https://")?;
        let rest = rest.split(['?', '#']).next().unwrap_or_default();
        let [host, owner, name, "pull", number] = rest.trim_end_matches('/').split('/').collect::<Vec<_>>()[..] else {
            return None;
        };
        let number = number.parse().ok().filter(|_| number.bytes().all(|byte| byte.is_ascii_digit()))?;
        Some(Self { repository: Repository::new(host, owner, name)?, number }).filter(|address| address.number > 0)
    }

    pub fn url(&self) -> String {
        format!("https://{}/{}/pull/{}", self.repository.host, self.repository.path, self.number)
    }
}

impl Repository {
    fn new(host: &str, owner: &str, name: &str) -> Option<Self> {
        let plain = |text: &str| {
            let part = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
            (1..=100).contains(&text.len()) && text.bytes().all(part) && !text.starts_with('.')
        };
        let found = [host, owner, name].into_iter().all(plain);
        found.then(|| Self { host: host.to_lowercase(), path: format!("{owner}/{name}") })
    }

    /// Of the address of a remote, in any of the forms git takes.
    pub fn of_remote(url: &str) -> Option<Self> {
        let rest = match url.split_once("://") {
            Some(("https" | "http" | "ssh" | "git", rest)) => rest.into(),
            Some(_) => return None,
            None => url.replacen(':', "/", 1),
        };
        let rest = rest.split_once('@').map_or(rest.as_str(), |(_, rest)| rest);
        let mut parts = rest.trim_end_matches('/').split('/');
        let (host, owner, name) = (parts.next()?, parts.next()?, parts.next()?);
        let host = host.split(':').next().unwrap_or_default();
        Self::new(host, owner, name.strip_suffix(".git").unwrap_or(name)).filter(|_| parts.next().is_none())
    }
}

/// The pull requests of a repository that moved last.
#[derive(Clone, Debug)]
pub struct Page {
    pub pulls: Vec<Pull>,
    pub whole: bool,
}

#[derive(Clone, Debug)]
pub struct Pull {
    pub link: LinkedPullRequest,
    /// From a fork, where a branch may have any name.
    pub foreign: bool,
}

pub async fn page(repository: &Repository) -> Answer<Page> {
    let more = "pageInfo { hasNextPage }";
    let found = list(repository, &format!("{LAST} {{ {more} nodes {{ {LINK} }} }}"), &[]).await?;
    Ok(Page { whole: found.0["pageInfo"]["hasNextPage"] == false, pulls: found.1 })
}

/// Those of one branch.
pub async fn of_branch(repository: &Repository, branch: &str) -> Answer<Vec<Pull>> {
    let which = "pullRequests(last: 20, headRefName: $branch)";
    Ok(list(repository, &format!("{which} {{ nodes {{ {LINK} }} }}"), &[("branch", branch)]).await?.1)
}

async fn list(repository: &Repository, what: &str, more: &[(&str, &str)]) -> Answer<(Value, Vec<Pull>)> {
    let at = Time::now();
    let given: String = more.iter().map(|(name, _)| format!(", ${name}: String!")).collect();
    let query = format!(
        "query($owner: String!, $name: String!{given}) {{ repository(owner: $owner, name: $name) {{ {what} }} }}"
    );
    let mut found = ask(repository, &query, more, &[]).await?;
    let found = found["repository"]["pullRequests"].take();
    let pulls = nodes(&found).filter_map(|node| pull(node, at)).collect();
    Ok((found, pulls))
}

pub async fn one(address: &Address) -> Answer<LinkedPullRequest> {
    let at = Time::now();
    let query = format!(
        "query($owner: String!, $name: String!, $number: Int!) \
         {{ repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ {LINK} }} }} }}"
    );
    let found = ask(&address.repository, &query, &[], &[("number", address.number.to_string())]).await?;
    pull(&found["repository"]["pullRequest"], at).map(|pull| pull.link).ok_or_else(|| missing(address))
}

/// All there is to know of it, for a watch or a review.
pub async fn read(address: &Address, remarks: bool) -> Answer<Reading> {
    let at = Time::now();
    let given = [("number", address.number.to_string()), ("remarks", remarks.to_string())];
    let found = ask(&address.repository, &ALL.replace("@LINK", LINK), &[], &given).await?;
    let pull = &found["repository"]["pullRequest"];
    reading(pull, text(&found["viewer"]["login"]), at, remarks).ok_or_else(|| missing(address))
}

/// One page of its files, as GitHub gives them: their patches are nowhere but there.
pub async fn files(address: &Address, page: u32, count: usize) -> Answer<Vec<Value>> {
    let Address { repository, number } = address;
    let path = format!("repos/{}/pulls/{number}/files?per_page={count}&page={page}", repository.path);
    match gh(&repository.host, &[path]).await? {
        Value::Array(files) => Ok(files),
        _ => Err(unreachable("GitHub gave an answer that Boite does not understand.")),
    }
}

fn missing(address: &Address) -> Silence {
    let Address { repository, number } = address;
    unreachable(format!("GitHub shows no pull request #{number} in {} to this login.", repository.path))
}

fn unreachable(message: impl Into<String>) -> Silence {
    Silence { reason: PauseReason::Unreachable, message: message.into() }
}

async fn ask(repository: &Repository, query: &str, texts: &[(&str, &str)], others: &[(&str, String)]) -> Answer<Value> {
    let (owner, name) = repository.path.split_once('/').unwrap_or_default();
    let texts = [("query", query), ("owner", owner), ("name", name)].into_iter().chain(texts.iter().copied());
    let mut args = vec!["graphql".to_string()];
    args.extend(texts.flat_map(|(name, value)| ["-f".into(), format!("{name}={value}")]));
    args.extend(others.iter().flat_map(|(name, value)| ["-F".into(), format!("{name}={value}")]));
    Ok(gh(&repository.host, &args).await?["data"].take())
}

async fn gh(host: &str, args: &[String]) -> Answer<Value> {
    policy::check(Rule::PullRequests).map_err(|error| unreachable(error.problem().message))?;
    let Some(program) = host::locate("gh") else {
        return Err(unreachable("The GitHub CLI is not installed. Install `gh`, then run `gh auth login`."));
    };
    let _turn = AT_ONCE.acquire().await;
    let mut command = Command::new(program);
    command.args(["api", "--hostname", host]).args(args).env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
    let output = host::run(command, &[], PATIENCE).await.map_err(|error| {
        crate::error::log!("gh: {error:#}");
        unreachable(format!("GitHub did not answer within {} seconds.", PATIENCE.as_secs()))
    })?;
    let found = serde_json::from_slice::<Value>(&output.stdout).ok();
    // An answer can lack what this login may not see, and still have the rest.
    let has_some = |found: &Value| match &found["data"]["repository"] {
        Value::Object(fields) => fields.values().any(|field| !field.is_null()),
        _ => false,
    };
    match found {
        Some(found) if output.status.success() || has_some(&found) => Ok(found),
        _ => Err(complaint(host, &String::from_utf8_lossy(&output.stderr))),
    }
}

fn complaint(host: &str, said: &str) -> Silence {
    let small = said.to_lowercase();
    if small.contains("gh auth login") || small.contains("http 401") {
        return unreachable(format!("`gh` is not signed in to {host}. Run `gh auth login`."));
    }
    let limits = ["rate limit", "abuse detection", "http 429", "retry-after"];
    let reason =
        if limits.iter().any(|sign| small.contains(sign)) { PauseReason::RateLimit } else { PauseReason::Unreachable };
    let words = said.lines().map(|line| line.trim().trim_start_matches("gh: ")).find(|line| !line.is_empty());
    let message = words.map_or("GitHub refused without a word.".into(), |words| words.chars().take(500).collect());
    Silence { reason, message }
}

fn nodes(list: &Value) -> impl Iterator<Item = &Value> {
    list["nodes"].as_array().into_iter().flatten().filter(|node| !node.is_null())
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}

fn pull(node: &Value, at: Time) -> Option<Pull> {
    let url = node["url"].as_str()?;
    let link = LinkedPullRequest {
        repository: Address::of(url)?.repository.path,
        url: url.into(),
        number: node["number"].as_u64()?,
        title: text(&node["title"]),
        state: serde_json::from_value(node["state"].clone()).ok()?,
        draft: node["isDraft"] == true,
        head: text(&node["headRefName"]),
        base: text(&node["baseRefName"]),
        head_repository: text(&node["headRepository"]["nameWithOwner"]),
        checked_at: at,
        error: None,
    };
    Some(Pull { link, foreign: node["isCrossRepository"] == true })
}

fn reading(node: &Value, viewer: String, at: Time, remarks: bool) -> Option<Reading> {
    let link = pull(node, at)?.link;
    let rollup = &nodes(&node["commits"]).next().unwrap_or(&Value::Null)["commit"]["statusCheckRollup"];
    let (base, state) = (&node["baseRef"], text(&node["mergeStateStatus"]));
    let closer = nodes(&node["timelineItems"]).next().map(|event| text(&event["actor"]["login"]));
    let by = [text(&node["mergedBy"]["login"]), closer.unwrap_or_default()].into_iter().find(|by| !by.is_empty());
    let required = nodes(&base["rules"]).filter_map(|rule| rule["parameters"]["requiredStatusChecks"].as_array());
    let required = required.flatten().map(|check| text(&check["context"]));
    let older = base["refUpdateRule"]["requiredStatusCheckContexts"].as_array();
    let mut required: Vec<_> = required.chain(older.into_iter().flatten().map(text)).collect();
    required.sort();
    required.dedup();
    Some(Reading {
        head: text(&node["headRefOid"]),
        runs: runs(nodes(&rollup["first"]).chain(nodes(&rollup["last"]))),
        required,
        base: base_failure(&base["target"]),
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
        stamp: format!("{} {}", text(&node["updatedAt"]), node["count"]["totalCount"]),
        remarks: remarks.then(|| said(node)),
        more: remarks
            && (["comments", "reviews", "reviewThreads"].iter().any(|list| cut(&node[list]))
                || nodes(&node["reviewThreads"]).any(|thread| cut(&thread["comments"]))
                || rollup["first"]["totalCount"].as_u64() > Some(200)),
        body: text(&node["body"]),
        viewer,
        link,
    })
}

/// Whether GitHub has more of a list than it gave.
fn cut(list: &Value) -> bool {
    list["totalCount"].as_u64().unwrap_or(0) > nodes(list).count() as u64
}

/// One run a check. A commit has several of one name when a workflow listens to more than one event: one that still
/// goes on outranks those that ended, and else the last has the word.
fn runs<'a>(nodes: impl Iterator<Item = &'a Value>) -> Vec<Run> {
    let mut runs: Vec<Run> = vec![];
    for run in nodes.map(run) {
        match runs.iter_mut().find(|known| known.name == run.name) {
            Some(known) if known.rank() < run.rank() => *known = run,
            Some(_) => {}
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
    let failed = runs(nodes(&target["statusCheckRollup"]["contexts"])).into_iter();
    let first = failed.filter(|run| run.state == RunState::Failed).min_by_key(|run| run.at().to_string())?;
    Some(BaseRun { sha: text(&target["oid"]), run: first })
}

fn said(node: &Value) -> Vec<Remark> {
    let mut remarks: Vec<_> = nodes(&node["comments"]).map(|node| remark(node, RemarkKind::Comment)).collect();
    remarks.extend(nodes(&node["reviews"]).map(|node| remark(node, RemarkKind::Review)));
    for thread in nodes(&node["reviewThreads"]) {
        remarks.extend(nodes(&thread["comments"]).map(|node| Remark {
            path: thread["path"].as_str().map(str::to_string),
            line: thread["line"].as_u64().map(|line| line as u32),
            ..remark(node, RemarkKind::Line { reply: node["replyTo"].is_object() })
        }));
    }
    remarks.sort_by(|a, b| a.at.cmp(&b.at));
    remarks
}

fn remark(node: &Value, kind: RemarkKind) -> Remark {
    Remark {
        id: text(&node["id"]),
        author: text(&node["author"]["login"]),
        bot: node["author"]["__typename"] == "Bot",
        body: text(&node["body"]),
        url: text(&node["url"]),
        // A line is written before the review it belongs to is sent.
        at: text(if node["publishedAt"].is_string() { &node["publishedAt"] } else { &node["createdAt"] }),
        path: None,
        line: None,
        state: node["state"].as_str().map(str::to_string),
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_that_of_a_pull_request() {
        let of = |url: &str| Address::of(url).map(|address| address.url());
        let plain = Some("https://github.com/o/r.js/pull/7".to_string());
        for same in ["/pull/7", "/pull/7/", "/pull/7?a=b#c", "/pull/7#issuecomment-1"] {
            assert_eq!(of(&format!(" https://GitHub.com/o/r.js{same}")), plain, "{same}");
        }
        for other in
            ["http://h/o/r/pull/7", "https://u:p@h/o/r/pull/7", "https://h:8/o/r/pull/7", "https://h/o/r/pull/0"]
        {
            assert_eq!(of(other), None, "{other}");
        }
        for other in
            ["https://h/o/r/pull/+7", "https://h/o/r/issues/7", "https://h/o/../pull/7", "https://h/o/r/pull/7/files"]
        {
            assert_eq!(of(other), None, "{other}");
        }
    }

    #[test]
    fn a_remote_names_its_repository() {
        let of = |url| Repository::of_remote(url).map(|found| format!("{} {}", found.host, found.path));
        for url in [
            "git@github.com:o/r.git",
            "https://github.com/o/r",
            "https://token@github.com/o/r.git/",
            "http://github.com:8080/o/r",
            "ssh://git@github.com:22/o/r.git",
            "ssh://git@github.com/o/r",
        ] {
            assert_eq!(of(url).as_deref(), Some("github.com o/r"), "{url}");
        }
        for url in ["/srv/git/r.git", "file:///srv/o/r", "../r", "C:\\r", "https://h/group/sub/r"] {
            assert_eq!(of(url), None, "{url}");
        }
    }
}
