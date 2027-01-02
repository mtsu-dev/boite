//! Plans that were kept for a project, to be run again by their name.

use super::{asked::root_of, plan};
use crate::{
    error::{Error, Result, refuse},
    order,
    store::{Db, Tx, View},
    token,
};
use api::{
    ProjectId, Removed, ThreadId,
    threads::{Thread, ThreadParams},
    workflows::{Plan, RemoveTemplateParams, SaveTemplateParams, Template, TemplatesChanged},
};

/// The project whose plans a conversation sees. That of a step sees those of the one it works for.
fn project(db: &Db, thread: ThreadId) -> Result<Option<ProjectId>> {
    Ok(db.get::<Thread>(root_of(db, thread)?)?.project_id)
}

fn document(project: Option<ProjectId>) -> String {
    format!("templates/{}", project.map(|id| id.to_string()).unwrap_or_default())
}

pub fn is_kept(db: &Db, id: &str) -> Result<bool> {
    let kept = "SELECT 1 FROM documents, json_each(documents.data) AS kept
                 WHERE documents.id GLOB 'templates/*' AND kept.value ->> 'id' = ?1 LIMIT 1";
    Ok(db.one::<i64>(kept, [id])?.is_some())
}

/// Takes over the plans that were kept in the core before this one, whatever project each is of, in the place of those
/// that `moved` there.
pub fn take_over<'a>(tx: &mut Tx, templates: Vec<Template>, moved: impl Iterator<Item = &'a str>) -> Result<()> {
    for id in moved {
        let kept = "SELECT documents.id FROM documents, json_each(documents.data) AS kept
                    WHERE documents.id GLOB 'templates/*' AND kept.value ->> 'id' = ?1";
        for name in tx.all(kept, [id], |row| row.get::<_, String>(0))? {
            let mut all = tx.document::<Vec<Template>>(&name)?;
            all.retain(|one| one.id != id);
            tx.put_document(&name, &all)?;
        }
    }
    for template in templates {
        let name = document(template.project_id);
        let mut all = tx.document::<Vec<Template>>(&name)?;
        all.push(template);
        order::by(&mut all, |a, b| a.name.cmp(&b.name));
        tx.put_document(&name, &all)?;
    }
    Ok(())
}

pub fn list(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<Vec<Template>> {
    view.document(&document(project(view, thread_id)?))
}

/// Keeps a plan under a name, in the place of the one that had it.
pub fn save(tx: &mut Tx, asked: SaveTemplateParams) -> Result<Template> {
    let SaveTemplateParams { thread_id, name, plan, template_id } = asked;
    let name = name.trim().to_string();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::Invalid("name: expected 1 to 80 characters".into()));
    }
    // It outlives the profiles of today, which are looked at when it runs.
    let steps = plan["steps"].as_array().into_iter().flatten();
    let profiles: Vec<_> = steps.filter_map(|step| Some(step["profile"].as_str()?.to_string())).collect();
    let (plan, ..) = plan::check(&plan, &profiles).map_err(Error::Invalid)?;

    let project_id = project(tx, thread_id)?;
    let mut all: Vec<Template> = tx.document(&document(project_id))?;
    let before = all.iter().position(|one| template_id.as_ref().map_or(one.name == name, |id| one.id == *id));
    match (before, &template_id) {
        (None, Some(id)) => {
            return Err(Error::Invalid(format!("templateId: no template {id} in this project")));
        }
        // A person runs one by its name, and has seen the plan it had.
        (Some(_), _) if tx.caller.is_agent() => {
            refuse!("a template named {name:?} already exists in this project; save the plan under a new name")
        }
        _ => {}
    }
    let before = before.map(|at| all.remove(at));
    let template = Template {
        id: before.as_ref().map_or_else(new_id, |before| before.id.clone()),
        project_id,
        plan: Plan { name: name.clone(), ..plan },
        name,
        created_at: before.map_or(tx.now, |before| before.created_at),
        updated_at: tx.now,
    };
    all.push(template.clone());
    order::by(&mut all, |a, b| a.name.cmp(&b.name));
    put(tx, thread_id, project_id, &all)?;
    Ok(template)
}

fn new_id() -> String {
    token::id::<24>("wft_")
}

pub fn remove(tx: &mut Tx, asked: RemoveTemplateParams) -> Result<Removed> {
    let project = project(tx, asked.thread_id)?;
    let mut all: Vec<Template> = tx.document(&document(project))?;
    let count = all.len();
    all.retain(|one| one.id != asked.template_id);
    let removed = all.len() < count;
    if removed {
        put(tx, asked.thread_id, project, &all)?;
    }
    Ok(Removed { removed })
}

fn put(tx: &mut Tx, thread_id: ThreadId, project: Option<ProjectId>, all: &[Template]) -> Result<()> {
    tx.put_document(&document(project), &all)?;
    let changed = TemplatesChanged { thread_id, run_id: String::new(), templates_project_id: project };
    // Which conversation changed them is nothing to those who read them, and there may be none for a device.
    tx.emit_without(changed, |told, hidden| {
        let thread_id = if hidden.contains(&told.thread_id) { ThreadId::new() } else { told.thread_id };
        TemplatesChanged { thread_id, ..told.clone() }
    });
    Ok(())
}
