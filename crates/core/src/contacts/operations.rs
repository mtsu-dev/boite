//! All that a contact may ask of this machine, and this one of it. Nothing that the machines of one owner ask of each
//! other is here: whoever asks is somebody else.

use super::{Known, answers, follow, mail, messages, relations, remote, shared, sync};
use crate::{
    App,
    error::{Error, Result},
    group::ask::{Operation, operations},
    talk::{
        mail::{Receipt, Sent},
        read::Query,
    },
};
use api::{
    letters::Letter,
    talk::{Contact, Match, Transcript},
};
use serde_json::{
    Value,
    value::{RawValue, to_raw_value},
};

operations! {
    Known, unknown;

    /// What a contact calls itself, what it can do and where it answers.
    Sync = "contact.sync", sync::News => sync::Heard, sync::hear;
    /// A message that is between the two owners alone.
    Private = "contact.message", messages::Carried => messages::Receipt, messages::receive;
    /// One that their mochis may read.
    Shared = "contact.chat", messages::Carried => messages::Receipt, messages::receive_shared;

    /// The conversations of the projects that are open to it.
    Directory = "directory", remote::Asked => remote::Listed<Contact>, remote::listed;
    /// Those of them that have some words.
    Search = "search", remote::Asked => remote::Listed<Match>, remote::searched;
    /// What was said in one.
    Read = "read", Query => Transcript, remote::shown;
    /// A letter for one. Again, for how it stands.
    Deliver = "deliver", Letter => Receipt, mail::receive;
    /// The same for a core that sends each only once.
    Stands = "receipt", Sent => Receipt, mail::stands;

    /// An agent wants a conversation, or a project.
    Ask = "contact.ask", answers::Ask => answers::Named, answers::asked;
    /// What became of that.
    Answer = "contact.answer", answers::Answer => sync::Heard, answers::answered;
    /// It is not wanted any more.
    Cancel = "contact.cancel", answers::Named => answers::Over, answers::cancelled;
    /// Two conversations are not in touch any more.
    Relation = "contact.relation", relations::Told => sync::Heard, relations::ended;
    /// It is reached at another machine of its owner from now on.
    Move = "contact.move", follow::Move => follow::Followed, follow::moved;

    /// About a project here and one there that belong together.
    Project = "contact.project", api::shared::Asked => Value, shared::hear;
}

fn unknown(operation: &str) -> Error {
    if ["group.", "delegation.", "thread.", "bot.", "setting."].iter().any(|of| operation.starts_with(of)) {
        return Error::Refused("operation: a contact takes no part in this core's group".into());
    }
    Error::Refused(
        "operation: expected directory, deliver, receipt, search, read, contact.sync, contact.message, contact.chat, \
         contact.ask, contact.answer, contact.relation, contact.cancel, contact.project or contact.move"
            .into(),
    )
}
