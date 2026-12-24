//! The other machines of that Boite's person: those linked by hand, the group that this one is in, and what each has yet to
//! hear.

use super::{
    Old,
    marks::{came, is_new},
    since::Kind,
};
use crate::{
    error::{Result, log},
    group::{
        self, Roster, links,
        readers::{self, Granted},
    },
    moves,
    store::Tx,
    team::far::former::{self, Stop},
};
use api::{MochiId, Time, talk::Peer};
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

/// What was answered to other machines, by the name of its row.
const ANSWERS: &str = "
    SELECT json_array(key, json(value)) FROM settings WHERE key GLOB 'thread-machine-receipt:*'
    UNION ALL SELECT json_array(key, json(value)) FROM settings WHERE key GLOB 'agents:moved-in:*'";

/// All of it.
struct Others {
    links: Vec<Peer>,
    roster: Option<Roster>,
    seen: BTreeMap<String, Time>,
    readers: BTreeMap<String, Granted>,
    stops: Vec<(String, Stop)>,
    answers: Vec<(String, Value)>,
}

impl Old {
    /// The machines that are linked to this one by hand, and the group that it is in: both go on with this core in its
    /// place.
    pub(super) fn group(&self) -> Result<()> {
        let is_first = self.app.read(|view| came(view, "links"))?.is_none();
        if !is_first && !self.since.ran {
            return Ok(());
        }
        let others = Others {
            links: self.setting("coordination:peers")?,
            roster: self.setting("group")?,
            seen: self.setting("group:member-last-seen")?,
            readers: self.setting("coordination:group-reads")?,
            stops: self.beside("the stop of a subagent on another machine", STOPS, [])?,
            answers: self.beside("an answer to a machine", ANSWERS, [])?,
        };
        if !is_first {
            return self.follows("what changed of the other machines", |tx| self.others_since(tx, others));
        }
        let sent = self.beside::<(MochiId, String)>("a mochi that was sent", SENT, [])?;
        self.app.write(|tx| {
            is_new(tx, "links")?;
            links::take_over(tx, others.links)?;
            let Some(roster) = &others.roster else { return Ok(()) };
            is_new(tx, "group")?;
            group::take_over(tx, roster, &others.seen)?;
            readers::take_over(tx, others.readers)?;
            // They go before the conversations come in that asked for them.
            others.stops.into_iter().try_for_each(|(machine, stop)| former::stopped(tx, &machine, stop))?;
            for (mochi, machine) in sent {
                let name = group::member(tx, &machine).map_or(machine, |member| member.card.name);
                log!("import: {name} never said whether {mochi} lives there now: it goes on here, look there too");
            }
            others.answers.into_iter().try_for_each(|(name, answer)| moves::answered(tx, &name, answer))
        })
    }

    /// Those that were linked or left there since, and what each of them has yet to hear since.
    fn others_since(&self, tx: &mut Tx, others: Others) -> Result<()> {
        let is_first = others.roster.is_some() && is_new(tx, "group")?;
        let moved = |row: &str| is_first || self.since.has(Kind::Row, row);
        links::follow(tx, others.links, &self.since)?;
        // Without a roster, it is gone or cannot be read.
        if moved("group") && (others.roster.is_some() || self.since.gone(Kind::Row).any(|row| row == "group")) {
            group::follow(tx, others.roster, &others.seen)?;
        }
        if moved("coordination:group-reads") {
            readers::take_over(tx, others.readers)?;
        }
        for (machine, stop) in others.stops {
            if moved(&format!("remote-delegation-stops:{machine}")) {
                former::stopped(tx, &machine, stop)?;
            }
        }
        for (name, answer) in others.answers.into_iter().filter(|(name, _)| moved(name)) {
            if let Err(error) = moves::answered(tx, &name, answer) {
                self.stays("an answer to a machine", error.into_anyhow())?;
            }
        }
        links::settled(tx)
    }
}
