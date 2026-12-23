//! A whole file, checked field by field: the first that is wrong is said with its place, and nothing else is read.

use super::{
    field::{Checked, Field, climbs, is_rooted},
    is_slug, profile, share,
};
use serde_json::{Value, json};

/// Every protocol a file may name. This build may not speak all of them yet.
const PROTOCOLS: [&str; 7] = ["claude-sdk", "codex-appserver", "muse", "pi", "dsh", "acp", "echo"];
const SYSTEMS: [&str; 3] = ["windows", "linux", "macos"];
/// What a file has to say its agent does or does not, and then what it may say.
const CAPABILITIES: [&str; 7] = ["approvals", "hooks", "checkpoint", "images", "planMode", "resume", "toolSearch"];
const FIELDS: [&str; 21] = [
    "id",
    "schemaVersion",
    "name",
    "shortName",
    "protocol",
    "roots",
    "profiles",
    "env",
    "auth",
    "login",
    "isolation",
    "seedFiles",
    "shared",
    "sharedKeys",
    "hookSources",
    "modelSources",
    "quirks",
    "experimental",
    "deprecated",
    "models",
    "capabilities",
];

pub fn check(value: &Value) -> Checked {
    let file = Field::new("", value);
    if !value.is_object() {
        return Field::new("descriptor", value).must_be("an object");
    }
    check_roots(&file.at("roots"))?;
    file.holds(&FIELDS)?;
    let id = file.at("id");
    if !is_slug(id.text()?) {
        let said = format!("id {} is not a valid provider id", id.text()?);
        return id.wrong("lowercase letters, digits and dashes", said);
    }
    if !file.at("schemaVersion").is(&json!(1)) {
        return file.at("schemaVersion").wrong("the number 1", "schemaVersion must be 1");
    }
    let protocol = file.at("protocol").word("protocol", &PROTOCOLS)?;
    let systems = file.at("profiles");
    systems.holds(&SYSTEMS)?;
    let systems = systems.fields()?;
    if systems.is_empty() {
        return file
            .at("profiles")
            .wrong("at least one of: windows, linux, macos", "profiles must describe at least one OS");
    }
    systems.iter().try_for_each(|(_, system)| profile::check(system, protocol))?;
    file.given("env").map_or(Ok(()), |env| env.is_map_of_texts())?;
    check_auth(&file.at("auth"))?;
    file.given("login").map_or(Ok(()), |login| check_login(&login))?;
    file.given("seedFiles").map_or(Ok(()), |seeds| check_seeds(&seeds))?;
    ["name", "shortName"].iter().try_for_each(|name| file.at(name).text().map(drop))?;
    check_capabilities(&file.at("capabilities"))?;
    check_shares(&file, &systems)?;
    check_rest(&file)?;
    check_models(&file.at("models"), protocol)
}

fn check_roots(roots: &Field) -> Checked {
    for root in roots.list()? {
        let path = root.text()?;
        if climbs(path) {
            return root.wrong("a path with no \"..\" segment", format!("{} escapes its root: {path}", root.name));
        }
    }
    Ok(())
}

fn check_auth(auth: &Field) -> Checked {
    auth.holds(&["kind", "session", "sqlite", "optional", "identity"])?;
    auth.at("kind").word("auth kind", &["oauth-cli", "api-key", "none"])?;
    auth.given("session").map_or(Ok(vec![]), |field| field.texts())?;
    if let Some(sqlite) = auth.given("sqlite") {
        sqlite.holds(&["file", "tables"])?;
        let tables = sqlite.at("tables");
        for table in tables.list()? {
            let name = table.text()?;
            // It goes into a statement as it is.
            let is_name = !name.starts_with(|first: char| first.is_ascii_digit())
                && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
            if !is_name {
                return table.wrong("a table name of letters, digits and _", format!("{name} is not a table name"));
            }
        }
        if tables.list()?.is_empty() {
            return tables.wrong("at least one table name", format!("{} is empty", tables.name));
        }
        share::inside(&sqlite.at("file"), "the isolation directory")?;
    }
    auth.given("optional").map_or(Ok(false), |field| field.flag())?;
    let Some(identity) = auth.given("identity") else { return Ok(()) };
    identity.holds(&["source", "format"])?;
    let source = identity.at("source");
    match source.given("command") {
        Some(command) => {
            source.holds(&["command"])?;
            command.texts()?;
        }
        None => {
            source.holds(&["file", "field"])?;
            source.at("file").text()?;
            source.at("field").text()?;
        }
    }
    identity.at("format").text().map(drop)
}

fn check_login(login: &Field) -> Checked {
    login.holds(&["command", "env", "acp", "terminal"])?;
    let (command, acp) = (login.given("command"), login.given("acp"));
    let said = match (&command, &acp) {
        (Some(_), Some(_)) => "login names both a command and an acp method",
        (None, None) => "login names neither a command nor an acp method",
        (Some(_), None) | (None, Some(_)) => "",
    };
    if !said.is_empty() {
        return login.wrong("exactly one of: command, acp", said);
    }
    if let Some(command) = &command
        && command.texts()?.is_empty()
    {
        return command.wrong("at least one argument", "login.command must name an executable");
    }
    if let Some(acp) = acp {
        acp.holds(&["methodId"])?;
        acp.at("methodId").text()?;
    }
    login.given("env").map_or(Ok(()), |env| env.is_map_of_texts())?;
    match login.given("terminal") {
        Some(terminal) if command.is_none() => {
            terminal.wrong("a login with a command", "login.terminal types a command, and this login has none")
        }
        terminal => terminal.map_or(Ok(false), |terminal| terminal.flag()).map(drop),
    }
}

/// Files that Boite writes in the folder of an account before its agent runs, so none may lead out of it.
fn check_seeds(seeds: &Field) -> Checked {
    for (path, content) in seeds.fields()? {
        if path.is_empty() {
            return seeds.wrong("a non-empty relative path", "a seed file has no path");
        }
        if is_rooted(path) {
            return content.wrong(
                "a relative path inside the isolation directory",
                format!("{} must be relative: {path}", content.name),
            );
        }
        if climbs(path) {
            return content.wrong(
                "a path with no \"..\" segment",
                format!("{} escapes the isolation directory: {path}", content.name),
            );
        }
        if !content.is_text() {
            return content.wrong("a string of file content", format!("{} must be a string", content.name));
        }
    }
    Ok(())
}

fn check_capabilities(capabilities: &Field) -> Checked {
    capabilities.holds(&CAPABILITIES)?;
    let (may, must) = CAPABILITIES.split_last().expect("there are some");
    must.iter().try_for_each(|name| capabilities.at(name).flag().map(drop))?;
    capabilities.given(may).map_or(Ok(()), |field| field.flag().map(drop))
}

/// What an account shares with the person's own folder, and the files of that folder that Boite reads.
fn check_shares(file: &Field, systems: &share::Systems) -> Checked {
    let auth = file.at("auth");
    let sessions = systems.iter().map(|(_, system)| system.at("session")).chain([auth.at("session")]);
    let logins = sessions.filter_map(|session| session.texts().ok()).flatten().map(String::from);
    let database = auth.at("sqlite").at("file");
    let seeds = file.at("seedFiles").fields().unwrap_or_default().into_iter().map(|(path, _)| path.to_string());
    let guarded = logins.chain(database.text().ok().map(String::from)).chain(seeds);
    let guarded: Vec<String> = guarded.map(|path| path.replace('\\', "/")).collect();
    file.given("shared").map_or(Ok(()), |shared| share::check_shared(&shared, systems, &guarded))?;
    file.given("sharedKeys").map_or(Ok(()), |shared| share::check_keys(&shared, systems, &guarded))?;
    if let Some(sources) = file.given("hookSources") {
        if !file.at("capabilities").at("hooks").flag()? {
            return sources.wrong(
                "capabilities.hooks set to true",
                "hookSources needs capabilities.hooks: an agent that runs no hooks has none to count",
            );
        }
        share::check_sources(&sources, systems, &["format"])?;
    }
    file.given("modelSources").map_or(Ok(()), |sources| share::check_sources(&sources, systems, &[]))
}

fn check_rest(file: &Field) -> Checked {
    if let Some(isolation) = file.given("isolation") {
        isolation.holds(&["alwaysIsolated"])?;
        isolation.at("alwaysIsolated").flag()?;
    }
    for quirk in file.given("quirks").map_or(Ok(vec![]), |quirks| quirks.list())? {
        quirk.word("quirk", &["antigravity", "grok", "hermes"])?;
    }
    file.given("experimental").map_or(Ok(false), |field| field.flag())?;
    let Some(deprecated) = file.given("deprecated") else { return Ok(()) };
    deprecated.holds(&["replacedBy"])?;
    deprecated.given("replacedBy").map_or(Ok(()), |field| field.text().map(drop))
}

fn check_models(models: &Field, protocol: &str) -> Checked {
    let all = models.list()?;
    // Any other agent says itself which there are.
    if all.is_empty() && protocol == "echo" {
        return models.wrong("at least one model for echo", "echo models must list at least one model");
    }
    for model in all {
        model.holds(&["id", "name", "default", "legacy", "badge", "effort", "speeds", "aliases"])?;
        ["id", "name"].iter().try_for_each(|name| model.at(name).text().map(drop))?;
        for flag in ["default", "legacy"] {
            model.given(flag).map_or(Ok(false), |field| field.flag())?;
        }
        if let Some(badge) = model.given("badge")
            && badge.text()? != "new"
        {
            return badge.wrong("\"new\"", format!("unknown badge {}", badge.text()?));
        }
        let levels = model.given("effort").map_or(Ok(vec![]), |effort| check_effort(&effort))?;
        let speeds = model.given("speeds").map_or(Ok(vec![]), |speeds| speeds.list())?;
        speeds.iter().try_for_each(|speed| check_choice(speed).map(drop))?;
        model.given("aliases").map_or(Ok(()), |aliases| check_aliases(&aliases, &model, &levels))?;
    }
    Ok(())
}

/// The ids of its levels.
fn check_effort<'a>(effort: &Field<'a>) -> Checked<Vec<&'a str>> {
    effort.holds(&["levels", "default"])?;
    let (levels, mut seen) = (effort.at("levels"), vec![]);
    for level in levels.list()? {
        let id = check_choice(&level)?;
        if seen.contains(&id.text()?) {
            let twice = format!("the effort level {} is listed twice", id.text()?);
            return id.wrong("an id no other level uses", twice);
        }
        seen.push(id.text()?);
    }
    if seen.is_empty() {
        return levels.wrong("at least one level", format!("{} must list at least one level", levels.name));
    }
    let usual = effort.at("default");
    if !seen.contains(&usual.text()?) {
        let other = format!("{} names {}, which is not one of the levels", usual.name, usual.text()?);
        return usual.wrong(format!("one of: {}", seen.join(", ")), other);
    }
    Ok(seen)
}

/// The id of a level or of a speed.
fn check_choice<'a>(choice: &Field<'a>) -> Checked<Field<'a>> {
    choice.holds(&["id", "label", "description"])?;
    let id = choice.at("id");
    id.text()?;
    choice.at("label").text()?;
    choice.given("description").map_or(Ok(""), |field| field.text())?;
    Ok(id)
}

fn check_aliases(aliases: &Field, model: &Field, levels: &[&str]) -> Checked {
    let mut seen = vec![model.at("id").text()?];
    for alias in aliases.list()? {
        alias.holds(&["id", "effort"])?;
        let id = alias.at("id");
        if seen.contains(&id.text()?) {
            let used = format!("the model already uses {}", id.text()?);
            return id.wrong("a distinct alias", used);
        }
        seen.push(id.text()?);
        let Some(effort) = alias.given("effort") else { continue };
        if !levels.contains(&effort.text()?) {
            let unknown = format!("the model does not offer {}", effort.text()?);
            return effort.wrong("a reasoning level offered by the model", unknown);
        }
    }
    Ok(())
}
