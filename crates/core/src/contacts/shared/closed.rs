//! Conversations that work for the other side: that of a job, and any that read a letter of an association. Their agent
//! works in a [closed room](crate::protected), for one side or several, and calls nothing that does not hold to it.

use super::{Kept, deeds, deeds::What, get, lent};
use crate::{
    App, attachments,
    contacts::held,
    error::{Result, refuse},
    protected::{self, Bound, Read},
    store::{Db, Tx},
};
use api::{
    ThreadId,
    letters::{Letter, Origin},
    messages::Attachment,
    shared::{Action, Actor, Secret, ThreadRef},
    threads::Thread,
};
use serde::{Deserialize, Serialize};

/// For whom a conversation works.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Side {
    pub shared: String,
    pub contact: String,
    who: Actor,
    /// The job, if it does one.
    job: Option<String>,
}

/// What an agent in a closed room may call. The rest acts on this machine outside of it.
const CALLS: [&str; 17] = [
    "sharedProjects.list",
    "sharedProjects.get",
    "sharedProjects.threads",
    "sharedProjects.search",
    "sharedProjects.read",
    "sharedProjects.subscribe",
    "sharedCompute.models",
    "sharedCompute.start",
    "sharedCompute.list",
    "sharedCompute.get",
    "sharedCompute.send",
    "sharedCompute.cancel",
    "sharedAccess.get",
    "workflows.output",
    "threads.capabilities",
    "collaboration.get",
    "collaboration.wait",
];

impl Side {
    /// The writer of a letter that came by an association.
    pub fn of(letter: &Letter) -> Option<Self> {
        let (shared, contact) = (letter.shared_project_id.clone()?, letter.from.core_id.clone());
        let from = letter.from.shared_thread.as_deref()?.clone();
        let who = match letter.origin {
            Origin::ContactHuman => Actor::Human { project: from.project },
            _ => {
                let agent = letter.from.agent.clone().unwrap_or_default();
                Actor::Agent { project: from.project, thread_id: from.thread_id, address: from.address, agent }
            }
        };
        Some(Self { shared, contact, who, job: None })
    }

    /// The writer of a letter that the conversation read in the Boite before this one.
    pub fn of_former(shared: String, from: ThreadRef, who: Option<Actor>) -> Self {
        let (contact, ThreadRef { project, thread_id, address }) = (from.project.owner_core_id.clone(), from);
        let agent = String::new();
        let who = who.unwrap_or(Actor::Agent { project, thread_id, address, agent });
        Self { shared, contact, who, job: None }
    }

    pub fn of_job(shared: String, contact: String, who: Actor, job: String) -> Self {
        Self { shared, contact, who, job: Some(job) }
    }
}

/// Whether an agent calls something that a closed room allows.
pub fn may_call(method: &str) -> bool {
    CALLS.contains(&method) || method == "collaboration.send" || method.starts_with("threads.tasks.")
}

/// What a conversation is held to for whoever it works for. The files that are lent there come with it.
pub fn bound(db: &Db, thread: ThreadId, own: Option<Bound>) -> Result<Option<Bound>> {
    let sides = held::sides(db, thread)?;
    if sides.is_empty() {
        return Ok(own);
    }
    let mut bound = match own {
        Some(bound) => bound,
        None => {
            let cwd = db.get::<Thread>(thread)?.cwd;
            let checkout = protected::plain(cwd.as_ref()).unwrap_or_else(|| cwd.into());
            Bound { checkout, branch: None, reads: vec![] }
        }
    };
    let all = sides.iter().map(|side| lent::reads(db, &get(db, &side.shared)?, side.job.as_deref(), &bound.checkout));
    // With several sides, all of them must be lent a file.
    let reads = all.collect::<Result<Vec<_>>>()?.into_iter().reduce(|one, other| {
        let both = |read: Read| {
            let same = other.iter().find(|also| (&also.path, &also.identity) == (&read.path, &read.identity))?;
            Some(Read { until: read.until.min(same.until), ..read })
        };
        one.into_iter().filter_map(both).collect()
    });
    bound.reads = reads.unwrap_or_default();
    Ok(Some(bound))
}

/// Says to every side what the agent of a conversation did for it.
fn record(tx: &mut Tx, thread: ThreadId, action: Action, what: What) -> Result<()> {
    for Side { shared, who, job, .. } in held::sides(tx, thread)? {
        let kept: Kept = get(tx, &shared)?;
        deeds::record(tx, &kept, &who, action, what, job.as_deref())?;
    }
    Ok(())
}

/// The owner gives files to an agent that works for the other side. What it reads it may tell, so a secret is not given
/// that way: it is [lent](lent), or not at all.
pub fn check_files(app: &'static App, thread: ThreadId, files: &[Attachment]) -> Result<()> {
    if files.is_empty() || app.read(|view| held::sides(view, thread))?.is_empty() {
        return Ok(());
    }
    for file in files {
        let name = file.name.as_deref().unwrap_or_default();
        let is_foreign =
            name.contains(['/', '\\', ':']) || name.contains(char::is_control) || name.ends_with(['.', ' ']);
        let what = if is_foreign {
            What::WrongPlace
        } else if let Some(kind) = protected::secret_named(name) {
            What::SecretWords(kind)
        } else if let Some(kind) = protected::secret_in(&attachments::bytes(app, file)?) {
            What::SecretWords(kind)
        } else {
            continue;
        };
        app.write(|tx| {
            for Side { shared, job, .. } in held::sides(tx, thread)? {
                let kept = get(tx, &shared)?;
                let owner = Actor::Human { project: kept.local().clone() };
                deeds::record(tx, &kept, &owner, Action::Attachment, what, job.as_deref())?;
            }
            Ok(())
        })?;
        refuse!("shared file policy: secret uploads require publication from an exact authorized host source");
    }
    Ok(())
}

/// A file that would come in pieces is not looked at as a whole: such an agent, like one that keeps nothing, gets those
/// that fit in a prompt.
pub fn refuse_pieces(app: &'static App, thread: ThreadId) -> Result<()> {
    let (is_private, sides) = app.read(|view| {
        let own = view.get::<Thread>(thread)?;
        let parent = own.parent_thread_id.map(|parent| view.find::<Thread>(parent)).transpose()?.flatten();
        Ok((own.is_private() || parent.is_some_and(|parent| parent.is_private()), held::sides(view, thread)?))
    })?;
    if is_private {
        refuse!({ "inlineOnly": "incognito" }, "incognito conversations require inline files");
    }
    if !sides.is_empty() {
        refuse!({ "inlineOnly": "shared" }, "shared file policy requires inline files for inspection");
    }
    Ok(())
}

/// The agent of a conversation called something that it may not.
pub fn strayed(app: &'static App, thread: ThreadId) -> Result<()> {
    app.write(|tx| record(tx, thread, Action::Tool, What::WrongTool))
}

/// Something that looks like a secret was to leave the closed room of a conversation.
pub fn caught(app: &'static App, thread: ThreadId, kind: Secret, by_name: bool) -> Result<()> {
    let what = if by_name { What::SecretFile(kind) } else { What::SecretWords(kind) };
    app.write(|tx| record(tx, thread, Action::File, what))
}
