//! All the servers behind two tools, for an agent that would send the description of every tool with each request. It
//! finds a tool by words, then has it run: `search` and `call`.

use super::{
    door::fault,
    gmail,
    kept::kept,
    link::{Answer, Trouble, VERSIONS},
    schema::{cut, shorten},
    session::Session,
};
use crate::{order, update};
use api::{code, mcp::Server};
use futures_util::future::join_all;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// The most tools in one answer.
const MOST: usize = 10;
/// What is told of a tool, and what a server says to whoever uses it, in bytes.
const DESCRIPTION: usize = 1000;
const INSTRUCTIONS: usize = 2000;
/// All the names that come when the words found nothing.
const NAMES: usize = 4000;

fn names_of(servers: &[Server]) -> String {
    servers.iter().map(|server| server.id.as_str()).collect::<Vec<_>>().join(", ")
}

/// What is answered at once. `None` for a tool, which can take its time.
pub fn known(servers: &[Server], method: &str, params: &Value) -> Option<Answer> {
    let names = names_of(servers);
    Some(match method {
        "initialize" => {
            let advice = "Find them by words with search, then run one with call.";
            Ok(json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or(VERSIONS[0]),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "boite-mcp-search", "version": *update::VERSION },
                "instructions": format!("The tools of the MCP servers {names}. {advice}"),
            }))
        }
        "ping" | "logging/setLevel" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools(&names) })),
        "tools/call" => return None,
        _ => Err(fault(code::UNKNOWN_METHOD, "Method not found")),
    })
}

/// Has one of the two tools run.
pub async fn call(session: &Arc<Session>, servers: &[Server], params: Value) -> Answer {
    let asked = &params["arguments"];
    match params["name"].as_str() {
        Some("search") => search(session, servers, asked).await,
        Some("call") => {
            let name = asked["server"].as_str().unwrap_or_default();
            let Some(server) = servers.iter().find(|server| server.id == name) else {
                let names = names_of(servers);
                return Ok(refusal(&format!(
                    "No MCP server named \"{name}\" in this session; servers: {names}. Find a tool and its server with \
                     search."
                )));
            };
            let Some(tool) = asked["tool"].as_str().filter(|tool| !tool.is_empty()) else {
                return Ok(refusal("call needs the tool name in `tool`, as search gave it."));
            };
            let arguments = Some(&asked["arguments"]).filter(|arguments| arguments.is_object());
            let mut call = json!({ "name": tool, "arguments": arguments.unwrap_or(&json!({})) });
            if params["_meta"].is_object() {
                call["_meta"] = params["_meta"].clone();
            }
            match session.ask(server, "tools/call", call).await {
                Err(Trouble::Failed { status: Some(403), text, .. }) => {
                    Ok(refusal(&gmail::only_reads(server).unwrap_or(text)))
                }
                Err(trouble @ (Trouble::Failed { .. } | Trouble::Gone { .. })) => Ok(refusal(&trouble.text())),
                answer => answer,
            }
        }
        name => Err(fault(code::INVALID_PARAMS, &format!("Unknown tool: {}", name.unwrap_or_default()))),
    }
}

async fn search(session: &Arc<Session>, servers: &[Server], asked: &Value) -> Answer {
    let words = asked["query"].as_str().unwrap_or_default();
    if words.trim().is_empty() {
        return Ok(refusal("search needs words in `query`, such as \"create issue\" or \"navigate\"."));
    }
    let lists = join_all(servers.iter().map(|server| session.tools(server))).await;
    let (mut catalog, mut unavailable) = (vec![], Map::new());
    for (server, list) in servers.iter().zip(lists) {
        match list {
            Ok(tools) => {
                let tools = tools.into_iter().filter(|tool| tool["name"].is_string());
                catalog.extend(tools.map(|tool| (server.id.clone(), tool)));
            }
            Err(trouble) => drop(unavailable.insert(server.id.clone(), trouble.text().into())),
        }
    }
    let limit = asked["limit"].as_f64().filter(|limit| *limit >= 1.0).map_or(MOST, |limit| MOST.min(limit as usize));
    let found = rank(&catalog, words, limit);
    let mut said = json!({ "tools": found.iter().map(|(server, tool)| show(server, tool)).collect::<Vec<_>>() });
    if found.is_empty() {
        said["servers"] = json!(names(&catalog));
    }
    let mut instructions = Map::new();
    for server in found.iter().map(|(server, _)| server).collect::<BTreeSet<_>>() {
        let about = kept(session.app, server)?.about.unwrap_or_default();
        // Once is enough: it stays in what the agent remembers.
        if let Some(words) = about["instructions"].as_str().filter(|words| !words.trim().is_empty())
            && session.is_new(server)
        {
            instructions.insert(server.clone(), cut(words, INSTRUCTIONS).into());
        }
    }
    for (name, all) in [("instructions", instructions), ("unavailable", unavailable)] {
        if !all.is_empty() {
            said[name] = all.into();
        }
    }
    Ok(json!({ "content": [{ "type": "text", "text": said.to_string() }] }))
}

fn tools(servers: &str) -> Value {
    json!([
        {
            "name": "search",
            "title": "Search MCP tools",
            "description": format!("Find tools of the MCP servers {servers} by words, such as \"create issue\" or \"take \
                screenshot\". Answers at most {MOST} tools, each with its server, name, description and argument schema. \
                Run one with call."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Words about what the tool does, or its name." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MOST,
                        "description": format!("How many tools at most, {MOST} by default.") },
                },
                "required": ["query"],
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "call",
            "title": "Call an MCP tool",
            "description": format!("Run a tool that search found, on its MCP server ({servers}), with arguments that \
                follow its schema. Answers what the tool answers."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "server": { "type": "string", "description": "The server search gave for the tool." },
                    "tool": { "type": "string", "description": "The tool name search gave." },
                    "arguments": { "type": "object", "description": "The tool arguments, following its schema." },
                },
                "required": ["server", "tool"],
            },
        },
    ])
}

/// What a tool answers when it could not do it, for the model to read.
pub fn refusal(why: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": why }], "isError": true })
}

fn show(server: &str, tool: &Value) -> Value {
    let mut shown = json!({ "server": server, "tool": tool["name"] });
    if let Some(title) = tool["title"].as_str() {
        shown["title"] = title.into();
    }
    if let Some(description) = tool["description"].as_str() {
        shown["description"] = cut(description, DESCRIPTION).into();
    }
    let whole = tool.get("inputSchema").cloned().unwrap_or(json!({ "type": "object" }));
    shown["inputSchema"] = shorten(&whole);
    if shown["inputSchema"] != whole {
        shown["schemaShortened"] = true.into();
    }
    shown
}

/// The names of all tools by server, as many as there is room for.
fn names(catalog: &[(String, Value)]) -> BTreeMap<&str, Vec<&str>> {
    let (mut names, mut size) = (BTreeMap::<_, Vec<_>>::new(), 0);
    for (server, tool) in catalog {
        let name = tool["name"].as_str().unwrap_or_default();
        size += name.len() + 3;
        if size > NAMES {
            break;
        }
        names.entry(server.as_str()).or_default().push(name);
    }
    names
}

/// The words of a name or a text, in lowercase: `listOpenIssues` and `list_open_issues` are `list`, `open`, `issue`.
fn words(text: &str) -> BTreeSet<String> {
    let mut spaced = String::with_capacity(text.len() + 8);
    let mut last = ' ';
    for letter in text.chars() {
        if letter.is_uppercase() && (last.is_lowercase() || last.is_numeric()) {
            spaced.push(' ');
        }
        spaced.push(letter);
        last = letter;
    }
    let words = spaced.to_lowercase();
    let words = words.split(|letter: char| !letter.is_alphanumeric()).filter(|word| !word.is_empty());
    let singular = |word: &str| match word.strip_suffix('s') {
        Some(one) if word.chars().count() > 3 && !one.ends_with('s') => one.to_string(),
        _ => word.to_string(),
    };
    words.map(singular).collect()
}

/// The tools that fit some words best, the best first. A word counts most in the name of a tool, less in its server or
/// title, least in its description, half when it only begins a longer one, and less the more tools have it.
fn rank<'a>(catalog: &'a [(String, Value)], query: &str, limit: usize) -> Vec<&'a (String, Value)> {
    let asked = words(query);
    let fields = |(server, tool): &(String, Value)| {
        let field = |name: &str| words(tool[name].as_str().unwrap_or_default());
        [(3.0, field("name")), (2.0, words(server)), (2.0, field("title")), (1.0, field("description"))]
    };
    let fields = catalog.iter().map(fields).collect::<Vec<_>>();
    let mut scores = vec![(0.0, 0); catalog.len()];
    for word in &asked {
        let worth = |known: &BTreeSet<String>| match known.contains(word) {
            true => 1.0,
            false if word.chars().count() > 2 && known.iter().any(|other| other.starts_with(word)) => 0.5,
            false => 0.0,
        };
        let best = |tool: &[(f64, BTreeSet<String>); 4]| {
            tool.iter().map(|(weight, known)| weight * worth(known)).fold(0.0, f64::max)
        };
        let best = fields.iter().map(best).collect::<Vec<_>>();
        let shared = best.iter().filter(|value| **value > 0.0).count();
        for ((score, matched), value) in scores.iter_mut().zip(best).filter(|(_, value)| *value > 0.0) {
            *score += value * (1.0 + catalog.len() as f64 / shared as f64).ln();
            *matched += 1;
        }
    }
    let scores =
        scores.into_iter().map(|(score, matched)| score * (0.5 + 0.5 * f64::from(matched) / asked.len() as f64));
    let mut found = catalog.iter().zip(scores).filter(|(_, score)| *score > 0.0).collect::<Vec<_>>();
    order::by(&mut found, |(_, one), (_, other)| other.total_cmp(one));
    found.into_iter().take(limit).map(|(tool, _)| tool).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_tool_comes_first() {
        let tool = |server: &str, name: &str, description: &str| {
            (server.to_string(), json!({ "name": name, "description": description }))
        };
        let catalog = [
            tool("github", "create_issue", "Open a new issue in a repository"),
            tool("github", "listIssues", "List the issues of a repository"),
            tool("linear", "create_document", "Write a document"),
            tool("browser", "browser_navigate", "Go to an address"),
            tool("browser", "browser_take_screenshot", "Take a picture of the page"),
        ];
        let cases = [
            ("create issue", 10, "create_issue listIssues create_document"),
            ("issues list", 1, "listIssues"),
            ("linear", 10, "create_document"),
            ("screen", 10, "browser_take_screenshot"),
            ("ISSUE", 10, "create_issue listIssues"),
            ("go", 10, "browser_navigate"),
            ("br", 10, ""),
            ("weather", 10, ""),
        ];
        for (query, limit, wanted) in cases {
            let found = rank(&catalog, query, limit);
            let found = found.iter().map(|(_, tool)| tool["name"].as_str().unwrap()).collect::<Vec<_>>();
            assert_eq!(found.join(" "), wanted, "{query}");
        }
    }
}
