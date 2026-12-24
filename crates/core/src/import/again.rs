//! What that Boite did by itself while a person went back to it. The conversations and mochis that are here too know of
//! it from here on, so that none of it happens a second time.

use super::{
    Old,
    marks::{OUTLINE, came},
    since::Kind,
};
use crate::{
    error::Result,
    group,
    mochis::{self, Mochi},
    timers::{self, Timer},
    turns,
};
use api::{MochiId, MochiSessionId, ThreadId, threads::Thread};

const SESSIONS: &str = "SELECT json_quote(id) FROM agent_entities WHERE kind = 'session'";

/// The news of pull requests and the webhooks that woke somebody, by the names that both versions give them.
const RECEIPTS: &str = "
    SELECT json_quote(iif(actor = 'trigger-pr-transition', 'pull:', 'webhook:') || request_id) FROM agent_requests
    WHERE actor IN ('trigger-pr-transition', 'trigger-webhook-delivery')";

/// The machines that the mochis went to, the last first.
const DEPARTED: &str = "
    SELECT json_array(value ->> 'agentId', value ->> 'machine') FROM settings
    WHERE key GLOB 'agents:moved-out:*' ORDER BY rowid DESC";

impl Old {
    pub(super) fn mochis(&self) -> Result<()> {
        if !self.since.ran {
            return Ok(());
        }
        self.wakes()?;
        let receipts = self.beside::<String>("what woke a mochi", RECEIPTS, [])?;
        self.app.write(|tx| {
            for receipt in receipts {
                if turns::made::<String>(tx, Some(&receipt))?.is_none() {
                    turns::remember(tx, Some(&receipt), "")?;
                }
            }
            Ok(())
        })?;
        for session in self.beside::<MochiSessionId>("a mochi", SESSIONS, [])? {
            if let Err(error) = self.mochi_again(session) {
                self.stays(format!("what became of the mochi of {session}"), error.into_anyhow())?;
            }
        }
        self.departed()
    }

    fn mochi_again(&self, session: MochiSessionId) -> Result<()> {
        let Some(former) = self.mochi(session)? else { return Ok(()) };
        self.app.write(|tx| {
            // Nothing was said here that the other one did not know.
            let is_whole = came(tx, former.session.thread_id)? == Some(OUTLINE);
            mochis::again(tx, former, &self.since, is_whole)
        })?;
        // Whatever comes of that, what already happened does not happen again.
        let Some(former) = self.mochi(session)? else { return Ok(()) };
        self.app.write(|tx| mochis::changed_there(tx, former, &self.since))
    }

    /// Those that went to another machine from there live here no more.
    fn departed(&self) -> Result<()> {
        for (id, machine) in self.beside::<(MochiId, String)>("a mochi that left", DEPARTED, [])? {
            if !self.since.lost(Kind::Profile, id) {
                continue;
            }
            self.follows(&format!("the way of {id} to another machine"), |tx| {
                let Some(mochi) = tx.find::<Mochi>(id)? else { return Ok(()) };
                // Its conversation says so already if it came from there.
                let is_told = came(tx, mochi.thread())? == Some(OUTLINE);
                let name = group::member(tx, &machine).map_or(machine, |member| member.card.name);
                mochis::away::leave(tx, id, (!is_told).then_some(name.as_str()))
            })?;
        }
        Ok(())
    }

    /// An agent that woke there, or was told not to, does not wake here for the same moment.
    fn wakes(&self) -> Result<()> {
        self.app.write(|tx| {
            for name in self.since.of(Kind::Wake, "") {
                let Ok(id) = name.parse::<ThreadId>() else { continue };
                let wake = tx.find::<Thread>(id)?.and_then(|thread| thread.wake);
                if wake.is_some_and(|wake| self.since.was(Kind::Wake, name, &wake.at.0.to_string())) {
                    timers::unset(tx, &Timer::Wake(id))?;
                    tx.edit(id, |thread: &mut Thread| thread.wake = None)?;
                }
            }
            Ok(())
        })
    }
}
