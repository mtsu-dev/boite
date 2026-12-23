//! All that a contact may ask of this machine, and this one of it. Nothing that the machines of one owner ask of each
//! other is here: whoever asks is somebody else.

use super::{Known, messages, sync};
use crate::{
    App,
    error::{Error, Result},
    group::ask::{Operation, operations},
};
use serde_json::value::{RawValue, to_raw_value};

operations! {
    Known, unknown;

    /// What a contact calls itself, what it can do and where it answers.
    Sync = "contact.sync", sync::News => sync::Heard, sync::hear;
    /// A message that is between the two owners alone.
    Private = "contact.message", messages::Carried => messages::Receipt, messages::receive;
    /// One that their mochis may read.
    Shared = "contact.chat", messages::Carried => messages::Receipt, messages::receive_shared;
}

fn unknown(operation: &str) -> Error {
    if ["group.", "delegation.", "thread.", "bot.", "setting."].iter().any(|of| operation.starts_with(of)) {
        return Error::Refused("operation: a contact takes no part in this core's group".into());
    }
    Error::Refused(
        "operation: expected directory, deliver, receipt, search, read, contact.sync, contact.message, contact.chat, \
         contact.ask, contact.answer, contact.relation, contact.cancel or contact.move"
            .into(),
    )
}
