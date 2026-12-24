//! The other machines of that Boite's person: those linked by hand, the group that this one is in, and what each has yet to
//! hear.

use super::{Old, marks::is_new};
use crate::{
    error::{Result, log},
    group::{
        self, links,
        readers::{self, Granted},
    },
    moves,
    team::far::former::{self, Stop},
};
use api::{MochiId, talk::Peer};
use serde_json::Value;
use std::collections::BTreeMap;

/// The stops of subagents that a machine has yet to hear of.
const STOPS: &str = "
    SELECT json_array(substr(settings.key, 25), json(one.value)) FROM settings, json_each(settings.value) AS one
    WHERE settings.key GLOB 'remote-delegation-stops:*' AND one.type = 'object' ORDER BY settings.key, one.key";

/// The mochis that were sent to a machine which never said what became of them, and that do not wait to be sent again.
const SENT: &str = "
    SELECT json_array(value ->> 'agentId', value ->> 'machine') FROM settings AS sent
    WHERE key GLOB 'agents:moving-out:*' AND NOT EXISTS (SELECT 1 FROM settings
      WHERE key = 'agents:move-queued:' || (sent.value ->> 'agentId') AND value ->> 'requestId' = substr(sent.key, 19))";

impl Old {
    /// The machines that are linked to this one by hand, and the group that it is in: both go on with this core in its
    /// place.
    pub(super) fn group(&self) -> Result<()> {
        let links = self.setting::<Vec<Peer>>("coordination:peers")?;
        self.app.write(|tx| if is_new(tx, "links")? { links::take_over(tx, links) } else { Ok(()) })?;
        let Some(roster) = self.setting::<Option<group::Roster>>("group")? else { return Ok(()) };
        let seen = self.setting("group:member-last-seen")?;
        let readers = self.setting::<BTreeMap<String, Granted>>("coordination:group-reads")?;
        let answers = "SELECT json_array(key, json(value)) FROM settings WHERE key GLOB 'thread-machine-receipt:*'
            UNION ALL SELECT json_array(key, json(value)) FROM settings WHERE key GLOB 'agents:moved-in:*'";
        let answers = self.beside::<(String, Value)>("an answer to a machine", answers, [])?;
        let stops = self.beside::<(String, Stop)>("the stop of a subagent on another machine", STOPS, [])?;
        let sent = self.beside::<(MochiId, String)>("a mochi that was sent", SENT, [])?;
        self.app.write(|tx| {
            if !is_new(tx, "group")? {
                return Ok(());
            }
            group::take_over(tx, &roster, &seen)?;
            readers::take_over(tx, readers)?;
            // They go before the conversations come in that asked for them.
            stops.into_iter().try_for_each(|(machine, stop)| former::stopped(tx, &machine, stop))?;
            for (mochi, machine) in sent {
                let name = group::member(tx, &machine).map_or(machine, |member| member.card.name);
                log!("import: {name} never said whether {mochi} lives there now: it goes on here, look there too");
            }
            answers.into_iter().try_for_each(|(name, answer)| moves::answered(tx, &name, answer))
        })
    }
}
