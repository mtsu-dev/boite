//! What plugins bring to agents and to the composer. It is read from their manifests each time, so an install, a removal
//! and an edit of their author show in the next instructions and the next message.

use super::{
    choices,
    disk::{self, Installed},
    shown,
};
use crate::{
    App,
    disk::write_whole,
    error::{Result, log},
    store::Db,
    threads,
};
use api::{ThreadId, plugins::Skill, threads::Command};
use serde_json::json;
use std::{fs, path::Path};

/// Every plugin that is installed and on, as the settings list them.
pub fn active(app: &'static App, db: &Db) -> Result<Vec<Installed>> {
    let mut all = vec![];
    for id in shown::ids(app) {
        if !shown::is_installing(app, &id) && !choices::is_off(db, &id)? {
            all.extend(disk::look(app, &id).installed());
        }
    }
    Ok(all)
}

/// The lines for the instructions of an agent: the commands, the skills and what else they want said.
pub fn guide(app: &'static App, db: &Db) -> Result<String> {
    let all = active(app, db)?;
    let commands: Vec<_> = all.iter().flat_map(|plugin| plugin.manifest.provides.commands.iter().flatten()).collect();
    let mut lines = vec![];
    if !commands.is_empty() {
        lines.push("Plugin commands, run in your directory like any boite command:".into());
    }
    lines.extend(commands.into_iter().map(|command| {
        let usage = command.usage.as_ref().map(|usage| format!(" {usage}")).unwrap_or_default();
        format!("`boite {}{usage}`: {}", command.name, command.description)
    }));
    let skills: Vec<_> = all.iter().flat_map(skills).collect();
    if !skills.is_empty() {
        lines.push("Plugin skills. Read the named SKILL.md before using one.".into());
    }
    lines.extend(skills);
    lines.extend(all.iter().filter_map(|plugin| {
        let prompt = plugin.manifest.provides.prompt.as_ref()?;
        Some(format!("From the {} plugin: {prompt}", plugin.manifest.name))
    }));
    Ok(lines.into_iter().map(|line| line + "\n").collect())
}

/// Writes its skills where an agent can read them. They are written again each time: an agent runs as the same user, and
/// what one changed there would reach the next.
fn skills(plugin: &Installed) -> Vec<String> {
    let skills = plugin.manifest.provides.skills.iter().flatten();
    let written = skills.filter_map(|skill| {
        let file = plugin.folder.join("skills").join(&skill.name).join("SKILL.md");
        match write(&file, skill) {
            Ok(()) => Some(format!("{}: {}\nFile: {}", skill.name, skill.description, file.display())),
            Err(error) => {
                log!("plugin {}: its skill {} was not written: {error}", plugin.manifest.id, skill.name);
                None
            }
        }
    });
    written.collect()
}

fn write(file: &Path, Skill { name, description, body }: &Skill) -> std::io::Result<()> {
    let text = format!("---\nname: {name}\ndescription: {}\n---\n\n{body}", json!(description));
    let folder = file.parent().unwrap_or(file);
    let is = |path: &Path, wanted: fn(&fs::Metadata) -> bool| path.symlink_metadata().is_ok_and(|found| wanted(&found));
    if folder.exists() && !is(folder, fs::Metadata::is_dir) {
        fs::remove_file(folder)?;
    }
    if !is(file, fs::Metadata::is_file) || fs::read_to_string(file).ok().as_ref() != Some(&text) {
        if is(file, fs::Metadata::is_dir) {
            fs::remove_dir_all(file)?;
        }
        write_whole(file, text)?;
    }
    Ok(())
}

/// What they add to the menu of the composer.
pub fn slash_commands(app: &'static App, db: &Db) -> Result<Vec<Command>> {
    let all =
        active(app, db)?.into_iter().flat_map(|plugin| plugin.manifest.provides.slash_commands.unwrap_or_default());
    Ok(all.map(|own| Command { name: own.name, description: Some(own.description), hint: own.hint }).collect())
}

/// `/name rest`, for a name that a plugin has and the agent has not: its prompt, then the rest.
pub fn expand(app: &'static App, db: &Db, thread: ThreadId, prompt: String) -> Result<String> {
    let Some(rest) = prompt.strip_prefix('/') else { return Ok(prompt) };
    let name = rest.split(char::is_whitespace).next().unwrap_or_default();
    if threads::commands(db, thread)?.iter().any(|command| command.name == name) {
        return Ok(prompt);
    }
    let all =
        active(app, db)?.into_iter().flat_map(|plugin| plugin.manifest.provides.slash_commands.unwrap_or_default());
    let own = all.into_iter().find(|own| own.name == name);
    Ok(own.map(|own| own.prompt + &rest[name.len()..]).unwrap_or(prompt))
}
