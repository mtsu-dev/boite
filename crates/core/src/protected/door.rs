//! The one way out of a bound conversation: two tools, which its agent finds as an MCP server.

use super::{Bound, LONGEST, Taken, at_work, commit, enter, may_use_tools};
use crate::{
    App, asks, contacts,
    error::{Result, log, refuse},
    mcp::door::{fault, version},
    mcp::link::Answer,
};
use agents::protected::{COMMIT, RUN, SERVER, tools};
use api::{
    ThreadId, Time, code,
    threads::{PermissionMode, Thread},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

/// What the first tool takes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    command: String,
    args: Vec<String>,
    cwd: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    message: String,
}

pub async fn answer(app: &'static App, thread: ThreadId, method: &str, params: Value) -> Answer {
    let may = || app.read(|view| Ok(super::is_bound(view, thread)? && may_use_tools(&view.get::<Thread>(thread)?)));
    Ok(match method {
        "initialize" => json!({ "protocolVersion": version(&params), "capabilities": { "tools": {} },
            "serverInfo": { "name": SERVER, "version": "1.0.0" } }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": if may()? { tools() } else { json!([]) } }),
        "tools/call" => {
            let given = params["arguments"].clone();
            let done = match params["name"].as_str() {
                _ if !may()? => refuse_all("the host context disables tools"),
                Some(RUN) => run(app, thread, given).await,
                Some(COMMIT) => keep(app, thread, given).await.map(|commit| (commit, false)),
                _ => refuse_all("execution.bridge: unprotected tool refused"),
            };
            let (text, is_error) = done.unwrap_or_else(|error| (error.problem().message, true));
            json!({ "isError": is_error, "content": [{ "type": "text", "text": text }] })
        }
        _ => return Err(fault(code::UNKNOWN_METHOD, "Protected MCP method unavailable")),
    })
}

fn refuse_all(why: &str) -> Result<(String, bool)> {
    refuse!("{why}")
}

/// Runs a command in the room, and brings what it made into the project. Says how it ended, and whether that is an
/// error.
async fn run(app: &'static App, thread: ThreadId, given: Value) -> Result<(String, bool)> {
    let Some(asked) = serde_json::from_value::<Asked>(given.clone()).ok().filter(|asked| !asked.command.is_empty())
    else {
        refuse!(
            "execution.tool: expected command, string args and optional checkout cwd; no environment, elevation or \
             descriptors"
        );
    };
    let at = app.read(|view| at_work(view, thread))?;
    if !may(app, thread, RUN, given).await? {
        refuse!("execution.tool: host permission mode or approval refused this command");
    }
    let Taken { seat, mut room } = enter(app, thread, &at.0).await?;
    still(app, thread, &at)?;
    let mut over = seat.over.subscribe();
    let ended = {
        let Some(room) = room.as_ref() else { refuse!("execution.platform: native protection is not ready") };
        let until = at.0.reads.iter().map(|read| read.until).min();
        let limit = until.map_or(LONGEST, |until| until - Time::now());
        tokio::select! {
            ended = room.run(&asked.command, &asked.args, asked.cwd.as_deref(), limit) => ended?,
            _ = over.wait_for(|over| *over) => refuse!("execution.scope: protection capability was revoked"),
        }
    };
    still(app, thread, &at)?;
    // Whoever hangs up now does not leave half of it in the project.
    tokio::task::spawn_blocking(move || {
        let Some(room) = room.as_mut() else { return Ok(()) };
        let brought = room.copy.publish().inspect_err(|_| {
            if let Some((kind, by_name)) = room.copy.caught.take()
                && let Err(error) = contacts::caught(app, thread, kind, by_name)
            {
                log!("{thread}: what was to leave its room is not said: {error:?}");
            }
        })?;
        commit::note(app, thread, &room.copy.from, &brought)
    })
    .await??;
    Ok((serde_json::to_string(&ended)?, ended.code != 0))
}

async fn keep(app: &'static App, thread: ThreadId, given: Value) -> Result<String> {
    let at = app.read(|view| at_work(view, thread))?;
    let Some(branch) = &at.0.branch else { refuse!("execution.commit: requires a captured shared job branch") };
    let message = serde_json::from_value::<Message>(given.clone()).map(|given| given.message).unwrap_or_default();
    if message.trim().is_empty() || message.encode_utf16().count() > 500 {
        refuse!("execution.commit.message: expected a nonempty commit message up to 500 characters");
    }
    if !may(app, thread, COMMIT, given).await? {
        refuse!("execution.commit: host permission refused");
    }
    let _alone = enter(app, thread, &at.0).await?;
    still(app, thread, &at)?;
    commit::commit(app, thread, &at.0.checkout, branch, &message, || still(app, thread, &at)).await
}

/// Nothing changed of what the turn may do since it asked.
fn still(app: &'static App, thread: ThreadId, before: &(Bound, api::TurnId)) -> Result<()> {
    if app.read(|view| at_work(view, thread))? != *before {
        refuse!("execution.scope: captured host selection, claim, grant or read exception changed");
    }
    Ok(())
}

/// Whether the person lets it happen: by the mode of the conversation, or because they say so now.
async fn may(app: &'static App, thread: ThreadId, tool: &str, input: Value) -> Result<bool> {
    let mode = app.read(|view| Ok(view.get::<Thread>(thread)?.permission_mode))?;
    match mode {
        PermissionMode::Plan | PermissionMode::DontAsk => Ok(false),
        PermissionMode::Yolo | PermissionMode::BypassPermissions => Ok(true),
        PermissionMode::Default | PermissionMode::AcceptEdits => {
            asks::allowed(app, thread, tool, input, "Run in the captured protected project").await
        }
    }
}

/// Whether a request to the [MCP door](crate::mcp::door) is for this one.
pub fn is_here(entry: &str) -> bool {
    Path::new(entry) == Path::new(SERVER)
}
