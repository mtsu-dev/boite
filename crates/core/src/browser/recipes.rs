//! Scripts that an agent wrote for a site and that the next one runs. Each is a file of the machine, not of a
//! conversation.

use crate::{
    App,
    disk::write_private,
    error::{Error, Result, refuse},
};
use api::{
    Time,
    browser::{Action, LastRun, Recipe},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::ErrorKind,
    path::PathBuf,
};

const MOST: usize = 200;

/// Does what one action asks of them.
pub fn run(app: &App, action: Action) -> Result<Value> {
    Ok(match action {
        Action::RecipeGet { name } => json!(app.recipe(&name)?),
        Action::RecipeSave { name, about, usage, source, sites } => {
            let before = app.recipe(&name).ok();
            if before.is_none() && app.recipes().len() >= MOST {
                refuse!("this machine keeps at most {MOST} recipes; delete one first");
            }
            let mut hosts: Vec<_> = sites.iter().map(|site| site.to_lowercase()).collect();
            let mut seen = HashSet::new();
            hosts.retain(|site| seen.insert(site.clone()));
            let now = Time::now().0;
            let recipe = Recipe {
                name,
                about: about.trim().into(),
                usage: usage.map(|usage| usage.trim().to_string()).filter(|usage| !usage.is_empty()),
                sites: hosts,
                saved_at: now,
                runs: before.map_or(0, |before| before.runs) + 1,
                last_run: Some(LastRun { at: now, ok: true, error: None }),
                source: Some(source),
            };
            app.keep_recipe(&recipe)?;
            told(recipe)
        }
        Action::RecipeResult { name, ok, error } => {
            let mut recipe = app.recipe(&name)?;
            recipe.runs += 1;
            recipe.last_run = Some(LastRun { at: Time::now().0, ok, error });
            app.keep_recipe(&recipe)?;
            told(recipe)
        }
        Action::RecipeDelete { name } => {
            app.recipe(&name)?;
            fs::remove_file(app.recipe_file(&name))?;
            json!({ "ok": true })
        }
        _ => json!({ "recipes": app.recipes().into_iter().map(told).collect::<Vec<_>>() }),
    })
}

/// A recipe without its script, which can be long.
fn told(recipe: Recipe) -> Value {
    json!(Recipe { source: None, ..recipe })
}

impl App {
    fn recipe_file(&self, name: &str) -> PathBuf {
        self.dir.join("browser-recipes").join(format!("{name}.json"))
    }

    fn recipe(&self, name: &str) -> Result<Recipe> {
        let missing = || Error::NotFound(format!("no recipe {name} on this machine; browser recipe list shows them"));
        let text = fs::read(self.recipe_file(name)).map_err(|error| match error.kind() {
            ErrorKind::NotFound => missing(),
            _ => Error::from(error),
        })?;
        // One that somebody broke, or renamed, is none.
        let read = serde_json::from_slice::<Recipe>(&text).ok();
        read.filter(|recipe| recipe.name == name && recipe.source.is_some()).ok_or_else(missing)
    }

    /// All of them by name.
    fn recipes(&self) -> Vec<Recipe> {
        let files = fs::read_dir(self.dir.join("browser-recipes")).into_iter().flatten().flatten();
        let names = files.filter_map(|file| Some(file.file_name().to_str()?.strip_suffix(".json")?.to_string()));
        let names: BTreeSet<_> = names.collect();
        names.iter().filter_map(|name| self.recipe(name).ok()).collect()
    }

    fn keep_recipe(&self, recipe: &Recipe) -> Result<()> {
        let file = self.recipe_file(&recipe.name);
        host::private_folder(&self.dir.join("browser-recipes"))?;
        Ok(write_private(&file, &serde_json::to_vec_pretty(recipe)?)?)
    }
}
