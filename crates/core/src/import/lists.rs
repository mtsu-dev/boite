//! The accounts and the projects of the old Boite, and the names they have here.

use super::{Old, marks::is_new, rows, since::Kind};
use crate::{accounts, error::Result, incidents, projects, store::Tx, todos};
use api::{
    AccountId, ProjectId, ThreadId, Time,
    accounts::{Account, AccountStatus},
    incidents::Incident,
    projects::{Category, Project, ProjectKind, ProjectParams},
    todos::Todo,
};
use std::collections::HashMap;

impl Old {
    /// An account is the login its folder holds. Both Boites share it.
    pub(super) fn accounts(&self) -> Result<HashMap<AccountId, AccountId>> {
        let accounts = self.beside::<Account>("an account", rows::ACCOUNTS, [])?;
        self.app.write(|tx| {
            let mut names = HashMap::new();
            for account in accounts {
                let there = account.id;
                let same = "SELECT id FROM accounts WHERE provider = ?1 AND data ->> 'isolationDir' IS ?2";
                let known = tx.one(same, (&account.provider_id, &account.isolation_dir))?;
                let id = known.unwrap_or(there);
                // One that was removed here has no login any more, unless somebody signed in there since.
                let has_login = known.is_some() || account.status == AccountStatus::Ok;
                if is_new(tx, there)? && known.is_none() || self.since.has(Kind::Account, there) && has_login {
                    accounts::follow(tx, &Account { id, ..account })?;
                }
                names.insert(there, id);
            }
            let gone = self.since.gone(Kind::Account).filter_map(|id| id.parse().ok());
            gone.into_iter().try_for_each(|id| accounts::gone(tx, id))?;
            Ok(names)
        })
    }

    pub(super) fn projects(&self) -> Result<HashMap<ProjectId, ProjectId>> {
        let projects = self.beside::<Project>("a project", rows::PROJECTS, [])?;
        let groups = self.beside::<Category>("a group of projects", rows::CATEGORIES, [])?;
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
            self.groups(tx, groups)?;
            let mut names = HashMap::new();
            for ((project, todos), incidents) in projects.into_iter().zip(todos).zip(incidents) {
                let there = project.id;
                // One that a person removed here takes its conversations with it.
                if let Some(here) = self.project(tx, project, todos, incidents)? {
                    names.insert(there, here);
                }
            }
            Ok(names)
        })
    }

    /// Brings in a project with its cards and its incidents, and says what it is called here if it is on the list.
    fn project(
        &self,
        tx: &mut Tx,
        project: Project,
        mut todos: Vec<Todo>,
        mut incidents: Vec<Incident>,
    ) -> Result<Option<ProjectId>> {
        let (there, is_first) = (project.id, is_new(tx, project.id)?);
        let known = tx.one("SELECT id FROM projects WHERE data ->> 'path' = ?1", [&project.path])?;
        let here = if self.since.has(Kind::Project, there) {
            projects::follow(tx, project)?
        } else if let Some(known) = known {
            known
        } else if is_first {
            // A conversation that is over here may be at work there, in the same worktree.
            let auto_remove_worktrees = if self.lives_on() { Some(false) } else { project.auto_remove_worktrees };
            tx.put(&Project { kind: projects::kind(&project.path), auto_remove_worktrees, ..project })?;
            there
        } else {
            return Ok(None);
        };
        let cards = format!("{there}/");
        let moved: Vec<_> = self.since.of(Kind::Todo, &cards).collect();
        todos.retain(|todo| is_first || moved.contains(&&*todo.id));
        incidents.retain(|incident| is_first || self.since.has(Kind::Incident, format!("{there}/{}", incident.id)));
        if !(todos.is_empty() && moved.is_empty()) {
            todos::take_over(tx, here, todos, &moved)?;
        }
        incidents::take_over(tx, here, incidents)?;
        Ok(Some(here))
    }

    /// The groups that a person put their projects in.
    fn groups(&self, tx: &mut Tx, mut groups: Vec<Category>) -> Result<()> {
        if is_new(tx, "categories")? {
            let is_none = tx.document::<Vec<Category>>(projects::CATEGORIES)?.is_empty();
            return if is_none { tx.put_document(projects::CATEGORIES, &groups) } else { Ok(()) };
        }
        let gone: Vec<_> = self.since.gone(Kind::Category).collect();
        groups.retain(|group| self.since.has(Kind::Category, &group.id));
        if groups.is_empty() && gone.is_empty() { Ok(()) } else { projects::follow_categories(tx, groups, &gone) }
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
                } else if self.since.has(Kind::Away, id)
                    && tx.find::<Project>(id)?.is_some_and(|here| here.kind != Some(ProjectKind::Drafts))
                {
                    projects::remove(tx, ProjectParams { project_id: id })?;
                }
                if tx.find::<Project>(id)?.is_none() {
                    self.gone.insert(id, at);
                }
            }
            Ok(())
        })
    }
}
