//! The mochis of this machine on the others of its group, and those of the others here.

use super::{Old, habits::PACE, marks::is_new};
use crate::{error::Result, mochis::afar::former::Former};
use api::Time;

const LEASES: &str = "SELECT json_array(substr(settings.key, 18), json(one.value))
    FROM settings, json_each(settings.value) AS one WHERE settings.key LIKE 'group-bots:lease:%'";

/// How a conversation stands is said to every machine once this core starts.
const NEWS: &str = "SELECT json_array(substr(settings.key, 19), json(one.value))
    FROM settings, json_each(settings.value) AS one
    WHERE settings.key LIKE 'group-bots:outbox:%' AND one.value ->> 'kind' <> 'row'";

const FOLLOWS: &str = "
    SELECT json_array(substr(settings.key, 19), substr(one.key, 1, instr(one.key, '/') - 1),
      json_set(one.value, '$.quiet', coalesce((
        SELECT step.value ->> 'step' FROM settings AS paces, json_each(paces.value, '$.steps') AS step
        WHERE paces.key = 'agents:pace:' || substr(settings.key, 19) AND step.key = one.key
          AND step.value ->> 'at' > ?1), 0)))
    FROM settings, json_each(settings.value) AS one WHERE settings.key LIKE 'group-bots:follow:%'";

const DROPPED: &str = "
    SELECT json_array(substr(settings.key, 20), substr(one.value, 1, instr(one.value, '/') - 1),
      substr(one.value, instr(one.value, '/') + 1),
      (SELECT version.value FROM settings AS versions, json_each(versions.value) AS version
        WHERE versions.key = 'group-bots:dropped-at:' || substr(settings.key, 20) AND version.key = one.value))
    FROM settings, json_each(settings.value) AS one WHERE settings.key LIKE 'group-bots:dropped:%'";

const PROJECTS: &str = "SELECT json_array(substr(key, 18), json(coalesce(value -> 'projects', '[]')))
    FROM settings WHERE key LIKE 'group-bots:names:%'";

const MOCHIS: &str = "SELECT json_array(substr(settings.key, 19), json(one.value))
    FROM settings, json_each(settings.value, '$.mochis') AS one WHERE settings.key LIKE 'group-bots:mochis:%'";

impl Old {
    /// Once all the conversations are on the list: one that is not would be gone for the mochi that follows it.
    pub(super) fn afar(&self) -> Result<()> {
        let as_said = |text| text;
        let former = Former {
            version: self.setting("group-bots:version")?,
            leases: self.read("a mochi of another machine", LEASES, [], as_said)?,
            news: self.read("what a mochi of another machine is to hear", NEWS, [], as_said)?,
            follows: self.read("what a mochi follows on another machine", FOLLOWS, [Time::now() - PACE], as_said)?,
            dropped: self.read("what a mochi let go on another machine", DROPPED, [], as_said)?,
            projects: self.read("the projects of another machine", PROJECTS, [], as_said)?,
            mochis: self.read("one of the mochis of another machine", MOCHIS, [], as_said)?,
            leased: self.setting("group-bots:leased")?,
        };
        self.app.write(|tx| if is_new(tx, "afar")? { former.take_over(tx) } else { Ok(()) })
    }
}
