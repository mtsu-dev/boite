//! The projects that belong together with those of contacts, and the machines that are lent for them.

use super::{
    Old,
    marks::{came, is_due, is_new, moved},
    since::Kind,
};
use crate::{contacts, error::Result, store::Tx, talk, team};
use api::{ThreadId, Time, team::Config};
use std::collections::BTreeSet;

const ASSOCIATIONS: &str = "SELECT json_array(json(data), contact_id, project_id) FROM shared_projects ORDER BY rowid";

const HOSTS: &str = "SELECT json_array(substr(key, 21), value ->> '$') FROM settings
    WHERE key GLOB 'shared-compute-host:*' AND json_type(value) = 'text'";

const REVIEWERS: &str = "SELECT json_array(association_id, json(data)) FROM shared_review_config";

const QUEUE: &str = "SELECT json_array(association_id, json(data)) FROM shared_project_outbox ORDER BY id";

const RECEIPTS: &str = "SELECT json_array(actor, request_id, json(data)) FROM shared_project_receipts";

/// The one of the machine that does it knows most, should both be here.
const JOBS: &str = "SELECT json_set(jobs.data, '$.said', json(jobs.data -> '$.job'), '$.branch', branch, '$.cwd', cwd)
    FROM shared_compute_jobs AS jobs LEFT JOIN threads ON threads.id = worker_id
    ORDER BY role = 'host', jobs.rowid";

const LENT: &str = "SELECT data FROM shared_file_overrides ORDER BY rowid";

const DEEDS: &str = "SELECT json_array(json(data), iif(state IN ('pending', 'running'), authority, NULL), verdict_id)
    FROM shared_access_events LEFT JOIN shared_review_work ON event_id = id ORDER BY sequence";

const VERDICTS: &str = "SELECT data FROM shared_review_verdicts ORDER BY rowid";

/// A conversation, and whether it takes letters and has subagents.
type Allowed = (ThreadId, Option<(talk::Config, bool)>, Option<Config>);

impl Old {
    /// The first time all of it comes, and later what moved there since.
    pub(super) fn shared(&self) -> Result<()> {
        if self.app.read(|view| came(view, "shared"))?.is_none() {
            let former = self.associations()?;
            let allowed = self.allowed(&former, |_| Ok(true))?;
            return self.app.write(|tx| {
                is_new(tx, "shared")?;
                allow(tx, allowed)?;
                contacts::take_over_shared(tx, former)
            });
        }
        if !self.since.ran {
            return Ok(());
        }
        let has = |kind| move |name: &str| self.since.has(kind, name);
        let former = self.associations()?.only(has(Kind::Association), has(Kind::Job));
        // One that is here has what a person here allows it, unless it comes anew.
        let allowed = self.allowed(&former, |id| self.is_to_come(id))?;
        self.follows("what changed of the projects shared with contacts", |tx| {
            allow(tx, allowed)?;
            self.since.gone(Kind::Association).try_for_each(|id| contacts::shared_gone(tx, id))?;
            contacts::take_over_shared(tx, former)
        })
    }

    fn is_to_come(&self, id: ThreadId) -> Result<bool> {
        let at = "SELECT CAST(updated_at AS TEXT) FROM threads WHERE id = ?1";
        let Some(there) = self.beside::<Time>("a conversation", at, [id])?.pop() else { return Ok(false) };
        self.app.read(|view| is_due(view, id, moved(view, id)?, there))
    }

    /// Whether they still let that happen is looked at before they are here themselves.
    fn allowed(
        &self,
        former: &contacts::FormerShared,
        is_asked: impl Fn(ThreadId) -> Result<bool>,
    ) -> Result<Vec<Allowed>> {
        let threads = former.jobs.iter().flat_map(contacts::FormerWork::threads);
        let threads = threads.chain(former.hosts.values().copied()).collect::<BTreeSet<ThreadId>>();
        let mut allowed = vec![];
        for id in threads {
            if is_asked(id)? {
                allowed.push((id, self.talk(id)?, self.kept("delegation", id)?));
            }
        }
        Ok(allowed)
    }

    /// A place in an association is what both sides call it, so none gets the name that its project has here.
    fn associations(&self) -> Result<contacts::FormerShared> {
        let as_said = |text| text;
        let mut associations =
            self.read::<(_, _, String)>("an association with a contact", ASSOCIATIONS, [], as_said)?;
        for (_, _, project) in &mut associations {
            let here = project.parse().ok().and_then(|id| self.projects.get(&id));
            *project = here.map_or_else(|| std::mem::take(project), ToString::to_string);
        }
        let jobs = self.read::<contacts::FormerWork>("work with a contact", JOBS, [], as_said)?;
        Ok(contacts::FormerShared {
            associations,
            hosts: self.beside("whose agents a contact may take", HOSTS, [])?.into_iter().collect(),
            reviewers: self.beside("who looks at what a contact does", REVIEWERS, [])?.into_iter().collect(),
            queue: self.read("what a contact is to hear of an association", QUEUE, [], as_said)?,
            receipts: self.beside("what a contact asked before", RECEIPTS, [])?,
            jobs: jobs.into_iter().map(|job| job.on(&self.accounts)).collect(),
            lent: self.read("a file lent to a contact", LENT, [], as_said)?,
            deeds: self.read("what a contact did", DEEDS, [], as_said)?,
            verdicts: self.read("what was found of a contact", VERDICTS, [], as_said)?,
        })
    }
}

fn allow(tx: &mut Tx, allowed: Vec<Allowed>) -> Result<()> {
    for (id, talk, team) in allowed {
        talk.map_or(Ok(()), |(config, is_paused)| talk::take_over(tx, id, config, is_paused))?;
        team::take_over(tx, id, team, None)?;
    }
    Ok(())
}
