//! What GitHub says of a pull request, read through the `gh` of the person and under their login. Nothing here writes to
//! GitHub.

mod whole;

pub use whole::{read, review};

use super::address::{Address, Repository};
use crate::{error::Error, outside, policy, words};
use api::{
    Time,
    policy::Rule,
    pulls::{LinkedPullRequest, PauseReason, PullState},
};
use serde_json::Value;
use std::time::Duration;
use tokio::{process::Command, sync::Semaphore};

const PATIENCE: Duration = Duration::from_secs(10);
/// However many conversations ask.
static AT_ONCE: Semaphore = Semaphore::const_new(2);
/// What GitHub gives of a list at once.
const LIST: u64 = 100;

const LINK: &str = "number url title state isDraft headRefName baseRefName isCrossRepository headRefOid \
                    headRepository { nameWithOwner }";
const LAST: &str = "pullRequests(first: 100, orderBy: { field: UPDATED_AT, direction: DESC })";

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
    /// The last commit of its branch.
    pub tip: String,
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

pub async fn one(address: &Address) -> Answer<Pull> {
    let at = Time::now();
    let query = format!(
        "query($owner: String!, $name: String!, $number: Int!) \
         {{ repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ {LINK} }} }} }}"
    );
    let found = ask(&address.repository, &query, &[], &[("number", address.number.to_string())]).await?;
    pull(&found["repository"]["pullRequest"], at).ok_or_else(|| missing(address))
}

/// What there is to know of it for what its merge puts an end to.
#[derive(Clone, Debug)]
pub struct Merge {
    pub url: String,
    pub state: PullState,
    pub base: String,
    /// The branch that the repository goes by.
    pub default: String,
    pub at: Time,
}

pub async fn merge(address: &Address) -> Answer<Merge> {
    let query = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { \
                 defaultBranchRef { name } pullRequest(number: $number) { url state baseRefName mergedAt } } }";
    let found = ask(&address.repository, query, &[], &[("number", address.number.to_string())]).await?;
    let (repository, pull) = (&found["repository"], &found["repository"]["pullRequest"]);
    let read = || {
        Some(Merge {
            url: pull["url"].as_str()?.into(),
            state: api::from_value(&pull["state"]).ok()?,
            base: pull["baseRefName"].as_str()?.into(),
            default: repository["defaultBranchRef"]["name"].as_str()?.into(),
            at: outside::moment(pull["mergedAt"].as_str().unwrap_or_default()),
        })
    };
    read().ok_or_else(|| missing(address))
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
    let message = words.map_or("GitHub refused without a word.".into(), |words| words::start(words, 500));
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
        state: api::from_value(&node["state"]).ok()?,
        draft: node["isDraft"] == true,
        head: text(&node["headRefName"]),
        base: text(&node["baseRefName"]),
        head_repository: text(&node["headRepository"]["nameWithOwner"]),
        checked_at: at,
        error: None,
    };
    Some(Pull { link, foreign: node["isCrossRepository"] == true, tip: text(&node["headRefOid"]) })
}
