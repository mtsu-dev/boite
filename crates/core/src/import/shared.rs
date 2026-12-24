//! The projects that belong together with those of contacts, and the machines that are lent for them.

use super::{Old, marks::is_new};
use crate::{contacts, error::Result, talk, team};
use api::{ThreadId, team::Config};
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

impl Old {
    /// A place in an association is what both sides call it, so none gets the name that its project has here.
    pub(super) fn shared(&self) -> Result<()> {
        let as_said = |text| text;
        let mut associations =
            self.read::<(_, _, String)>("an association with a contact", ASSOCIATIONS, [], as_said)?;
        for (_, _, project) in &mut associations {
            let here = project.parse().ok().and_then(|id| self.projects.get(&id));
            *project = here.map_or_else(|| std::mem::take(project), ToString::to_string);
        }
        let jobs = self.read::<contacts::FormerWork>("work with a contact", JOBS, [], as_said)?;
        let former = contacts::FormerShared {
            associations,
            hosts: self.beside("whose agents a contact may take", HOSTS, [])?.into_iter().collect(),
            reviewers: self.beside("who looks at what a contact does", REVIEWERS, [])?.into_iter().collect(),
            queue: self.read("what a contact is to hear of an association", QUEUE, [], as_said)?,
            receipts: self.beside("what a contact asked before", RECEIPTS, [])?,
            jobs: jobs.into_iter().map(|job| job.on(&self.accounts)).collect(),
            lent: self.read("a file lent to a contact", LENT, [], as_said)?,
            deeds: self.read("what a contact did", DEEDS, [], as_said)?,
            verdicts: self.read("what was found of a contact", VERDICTS, [], as_said)?,
        };
        // Whether they still let that happen is looked at before they are here themselves.
        let threads = former.jobs.iter().flat_map(contacts::FormerWork::threads);
        let threads = threads.chain(former.hosts.values().copied()).collect::<BTreeSet<ThreadId>>();
        let mut allowed = vec![];
        for id in threads {
            allowed.push((id, self.talk(id)?, self.kept::<Option<Config>>("delegation", id)?));
        }
        self.app.write(|tx| {
            if !is_new(tx, "shared")? {
                return Ok(());
            }
            for (id, talk, team) in allowed {
                talk.map_or(Ok(()), |(config, is_paused)| talk::take_over(tx, id, config, is_paused))?;
                team::take_over(tx, id, team, None)?;
            }
            contacts::take_over_shared(tx, former)
        })
    }
}
