//! The accounts and the projects of the old Boite, and the names they have here.

use super::{Old, marks::is_new, rows};
use crate::{error::Result, incidents, projects, todos};
use api::{
    AccountId, ProjectId, ThreadId, Time,
    accounts::Account,
    incidents::Incident,
    projects::{Category, Project},
};
use std::collections::HashMap;

impl Old {
    /// An account is the login its folder holds. Both Boites share it.
    pub(super) fn accounts(&self) -> Result<HashMap<AccountId, AccountId>> {
        let accounts = self.beside::<Account>("an account", rows::ACCOUNTS, [])?;
        self.app.write(|tx| {
            let mut names = HashMap::new();
            for account in accounts {
                let same = "SELECT id FROM accounts WHERE provider = ?1 AND data ->> 'isolationDir' IS ?2";
                let known = tx.one(same, (&account.provider_id, &account.isolation_dir))?;
                if is_new(tx, account.id)? && known.is_none() {
                    tx.put(&account)?;
                }
                names.insert(account.id, known.unwrap_or(account.id));
            }
            Ok(names)
        })
    }

    pub(super) fn projects(&self) -> Result<HashMap<ProjectId, ProjectId>> {
        let projects = self.beside::<Project>("a project", rows::PROJECTS, [])?;
        let groups = "SELECT value -> '$.categories' FROM settings WHERE key = 'project-categories'";
        let groups = self.beside::<Vec<Category>>("the groups", groups, [])?.pop().unwrap_or_default();
        let (mut todos, mut incidents) = (vec![], vec![]);
        for Project { id, .. } in &projects {
            let mut cards = vec![];
            // A version long ago wrote some in another shape, which stay there alone.
            for card in self.kept::<Vec<serde_json::Value>>("todos", id)? {
                match serde_json::from_value(card) {
                    Ok(card) => cards.push(card),
                    Err(error) => self.stays(format!("todos:{id}"), error.into())?,
                }
            }
            todos.push(cards);
            let known = "SELECT value -> '$.incidents' FROM settings WHERE key = ?1";
            let known = self.beside::<Vec<Incident>>(format!("incidents:{id}"), known, [format!("incidents:{id}")])?;
            incidents.push(known.into_iter().flatten().collect());
        }
        self.app.write(|tx| {
            if tx.document::<Vec<Category>>(projects::CATEGORIES)?.is_empty() {
                tx.put_document(projects::CATEGORIES, &groups)?;
            }
            let mut names = HashMap::new();
            for ((project, todos), incidents) in projects.into_iter().zip(todos).zip(incidents) {
                let mut known = tx.one("SELECT id FROM projects WHERE data ->> 'path' = ?1", [&project.path])?;
                if is_new(tx, project.id)? && known.is_none() {
                    // A conversation that is over here may be at work there, in the same worktree.
                    let auto_remove_worktrees =
                        if self.lives_on() { Some(false) } else { project.auto_remove_worktrees };
                    let kind = projects::kind(&project.path);
                    tx.put(&Project { kind, auto_remove_worktrees, ..project.clone() })?;
                    todos::take_over(tx, project.id, todos)?;
                    incidents::take_over(tx, project.id, incidents)?;
                    known = Some(project.id);
                }
                // One that a person removed here takes its conversations with it.
                names.extend(known.map(|known| (project.id, known)));
            }
            Ok(names)
        })
    }

    /// The projects that a person took off the list there. Each comes back with its conversations when its folder is
    /// added, and until then those are put away.
    pub(super) fn gone(&mut self) -> Result<()> {
        let found = self.beside::<(Project, Time, Vec<ThreadId>)>("a project that is gone", rows::GONE, [])?;
        self.app.write(|tx| {
            for (project, at, open) in found {
                let id = project.id;
                self.projects.insert(id, id);
                if is_new(tx, id)? {
                    projects::take_over(tx, project, open)?;
                }
                if tx.find::<Project>(id)?.is_none() {
                    self.gone.insert(id, at);
                }
            }
            Ok(())
        })
    }
}
