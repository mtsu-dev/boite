//! All the servers behind two tools, for an agent that would send the description of every tool with each request. It
//! finds a tool by words, then has it run: `search` and `call`.

use super::{
    door::{fault, version},
    link::{Answer, Heard, Trouble},
    links,
};
use crate::{App, update};
use api::{ThreadId, mcp::Server};
use futures_util::future::join_all;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The most tools in one answer.
const MOST: usize = 10;
/// The longest schema of a tool, in bytes of JSON. A longer one is [shortened](shorten).
const SCHEMA: usize = 4000;
const DESCRIPTION: usize = 1000;
/// What a server says to whoever uses it.
const INSTRUCTIONS: usize = 2000;
/// All the names that come when the words found nothing.
const NAMES: usize = 4000;

/// Answers for all the servers of a conversation.
pub async fn answer(
    app: &'static App,
    (thread, servers, folder): (ThreadId, &[Server], &str),
    method: &str,
    params: Value,
    heard: Heard,
) -> Answer {
    let names = servers.iter().map(|server| server.id.as_str()).collect::<Vec<_>>().join(", ");
    match method {
        "initialize" => {
            app.mcp.told.lock().retain(|(told, _)| *told != thread);
            let advice = "Find them by words with search, then run one with call.";
            Ok(json!({
                "protocolVersion": version(&params),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "boite-mcp-search", "version": *update::VERSION },
                "instructions": format!("The tools of the MCP servers {names}. {advice}"),
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools(&names) })),
        "tools/call" => {
            let asked = &params["arguments"];
            match params["name"].as_str() {
                Some("search") => search(app, (thread, servers, folder), asked).await,
                Some("call") => {
                    let Some(server) = servers.iter().find(|server| asked["server"] == server.id.as_str()) else {
                        let why = format!("There is no MCP server {} here, only {names}.", asked["server"]);
                        return Ok(refusal(&why));
                    };
                    let mut call = json!({ "name": asked["tool"], "arguments": asked["arguments"] });
                    if !call["arguments"].is_object() {
                        call["arguments"] = json!({});
                    }
                    if params["_meta"].is_object() {
                        call["_meta"] = params["_meta"].clone();
                    }
                    match links::ask(app, server, folder, method, call, heard).await {
                        Err(Trouble::Failed { text, .. }) => Ok(refusal(&text)),
                        answer => answer,
                    }
                }
                _ => Err(fault(-32602, "There are only search and call.")),
            }
        }
        _ => Err(fault(-32601, &format!("There is no {method}."))),
    }
}

async fn search(app: &'static App, (thread, servers, folder): (ThreadId, &[Server], &str), asked: &Value) -> Answer {
    let words = asked["query"].as_str().unwrap_or_default();
    if words.trim().is_empty() {
        return Ok(refusal("search needs words in `query`, such as \"create issue\" or \"navigate\"."));
    }
    let lists = join_all(servers.iter().map(|server| links::list(app, server, folder, "tools/list"))).await;
    let (mut catalog, mut unavailable) = (vec![], Map::new());
    for (server, list) in servers.iter().zip(lists) {
        match list {
            Ok(tools) => catalog.extend(tools.into_iter().map(|tool| (server.id.clone(), tool))),
            Err(trouble) => drop(unavailable.insert(server.id.clone(), trouble.text().into())),
        }
    }
    let limit = asked["limit"].as_u64().map_or(MOST, |limit| limit.clamp(1, MOST as u64) as usize);
    let found = rank(&catalog, words, limit);
    let mut said = json!({ "tools": found.iter().map(|(server, tool)| show(server, tool)).collect::<Vec<_>>() });
    if found.is_empty() {
        said["servers"] = json!(names(&catalog));
    }
    let mut instructions = Map::new();
    for server in found.iter().map(|(server, _)| server).collect::<BTreeSet<_>>() {
        // Once is enough: it stays in what the agent remembers.
        let about = links::kept(app, server)?.about.unwrap_or_default();
        if let Some(words) = about["instructions"].as_str().filter(|words| !words.trim().is_empty())
            && app.mcp.told.lock().insert((thread, server.clone()))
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

fn cut(text: &str, most: usize) -> String {
    if text.len() <= most { text.into() } else { format!("{}...", &text[..text.floor_char_boundary(most - 3)]) }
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
    found.sort_by(|(_, one), (_, other)| other.total_cmp(one));
    found.into_iter().take(limit).map(|(tool, _)| tool).collect()
}

/// A schema that fits: as it is if it can be, else with less and less of what describes it, and at last only the
/// arguments there is room for, those that are required first.
fn shorten(schema: &Value) -> Value {
    let fits = |schema: &Value| schema.to_string().len() <= SCHEMA;
    let Some(fields) = schema.as_object().filter(|_| !fits(schema)) else { return schema.clone() };
    let empty = Map::new();
    let arguments = fields.get("properties").and_then(Value::as_object).unwrap_or(&empty);
    let flat = |described: usize| {
        let arguments = arguments.iter().map(|(name, argument)| (name.clone(), kind(argument, described)));
        let mut flat = json!({ "type": "object", "properties": arguments.collect::<Map<_, _>>() });
        if let Some(required) = fields.get("required") {
            flat["required"] = required.clone();
        }
        flat
    };
    let steps: [&dyn Fn() -> Value; 4] =
        [&|| describe(schema, 0, [300, 120]), &|| describe(schema, 0, [200, 0]), &|| flat(100), &|| flat(0)];
    if let Some(shorter) = steps.iter().map(|step| step()).find(fits) {
        return shorter;
    }
    let required = fields.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let required = required.collect::<Vec<_>>();
    let others = arguments.keys().map(String::as_str).filter(|name| !required.contains(name));
    let mut shorter = json!({ "type": "object", "properties": {}, "required": [] });
    for name in required.iter().copied().chain(others) {
        let mut more = shorter.clone();
        more["properties"][name] = arguments.get(name).map_or(json!({}), |argument| kind(argument, 0));
        if let Some(needed) = more["required"].as_array_mut().filter(|_| required.contains(&name)) {
            needed.push(name.into());
        }
        if !fits(&more) {
            break;
        }
        shorter = more;
    }
    shorter
}

/// A schema whose descriptions are cut: those of its arguments to the first length, those within them to the second,
/// and none is left where that is zero.
fn describe(schema: &Value, depth: usize, lengths: [usize; 2]) -> Value {
    let Some(fields) = schema.as_object() else {
        let Some(all) = schema.as_array() else { return schema.clone() };
        return all.iter().map(|one| describe(one, depth, lengths)).collect();
    };
    let most = lengths[usize::from(depth > 1)];
    let field = |(name, value): (&String, &Value)| {
        let value = match (name.as_str(), value) {
            ("examples", _) => return None,
            ("description", Value::String(_)) if most == 0 => return None,
            ("description", Value::String(text)) => cut(text, most).into(),
            ("properties", Value::Object(all)) => {
                let all = all.iter().map(|(name, one)| (name.clone(), describe(one, depth + 1, lengths)));
                Value::Object(all.collect())
            }
            _ => describe(value, depth + 1, lengths),
        };
        Some((name.clone(), value))
    };
    Value::Object(fields.iter().filter_map(field).collect())
}

/// What kind of thing an argument is, and nothing more but the beginning of its description.
fn kind(argument: &Value, described: usize) -> Value {
    let mut kind = Map::new();
    if let Some(of) = argument.get("type") {
        kind.insert("type".into(), of.clone());
    }
    if let Some(choices) = argument.get("enum").filter(|choices| choices.to_string().len() <= 200) {
        kind.insert("enum".into(), choices.clone());
    }
    if let Some(text) = argument["description"].as_str().filter(|_| described > 0) {
        kind.insert("description".into(), cut(text, described).into());
    }
    kind.into()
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

    #[test]
    fn a_schema_gets_as_short_as_it_must() {
        let argument = |text: usize| json!({ "type": "string", "description": "x".repeat(text), "examples": ["one"] });
        let schema = |count: usize, text: usize, deep: usize| {
            let mut all = (0..count).map(|at| (format!("a{at:03}"), argument(text))).collect::<Map<_, _>>();
            all.insert("deep".into(), json!({ "type": "object", "properties": { "in": argument(deep) } }));
            json!({ "type": "object", "properties": all, "required": ["deep"] })
        };
        let length = |schema: &Value, at: &str| schema.pointer(at).map(|text| text.as_str().unwrap().len());
        let (own, inner) = ("/properties/a000/description", "/properties/deep/properties/in/description");
        for (count, text, deep, wanted) in [
            (2, 50, 50, (Some(50), Some(50))),
            (5, 2000, 2000, (Some(300), Some(120))),
            (15, 2000, 2000, (Some(200), None)),
            (25, 2000, 2000, (Some(100), None)),
            (90, 2000, 2000, (None, None)),
        ] {
            let short = shorten(&schema(count, text, deep));
            assert!(short.to_string().len() <= SCHEMA, "{count}");
            assert_eq!((length(&short, own), length(&short, inner)), wanted, "{count}");
            assert_eq!(short["properties"].as_object().unwrap().len(), count + 1);
        }
        let short = shorten(&schema(900, 10, 10));
        assert!(short["properties"]["deep"].is_object() && short.to_string().len() <= SCHEMA);
        assert_eq!(short["required"], json!(["deep"]));
    }
}
