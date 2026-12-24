//! Typed ids: a prefix that says what is named, then 20 random letters: `thr_k3v9x2m7q4w8b1n6c5z0`.
//! They are `Copy` and never allocate, so they are passed around like numbers.

use crate::text::texts;
use std::{fmt, str::FromStr};

const LETTERS: usize = 20;
const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// `N` random letters after `prefix`, for ids and tokens alike.
pub fn random<const N: usize>(prefix: &str) -> [u8; N] {
    let mut id = [0; N];
    getrandom::fill(&mut id).expect("the system has randomness");
    // 32 letters: every byte lands on one of them with the same odds.
    id.iter_mut().for_each(|byte| *byte = ALPHABET[usize::from(*byte >> 3)]);
    id[..prefix.len()].copy_from_slice(prefix.as_bytes());
    id
}

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident = $prefix:literal $(| $older:literal)?;)+) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; $prefix.len() + LETTERS]);

        impl $name {
            #[allow(clippy::new_without_default)]
            pub fn new() -> Self {
                Self(random($prefix))
            }

            pub fn as_str(&self) -> &str {
                str::from_utf8(&self.0).expect("an id is ASCII")
            }
        }

        impl FromStr for $name {
            type Err = String;

            fn from_str(text: &str) -> Result<Self, String> {
                match text.as_bytes().try_into() {
                    Ok(id) if (text.starts_with($prefix) $(|| text.starts_with($older))?) && text.is_ascii() => Ok(Self(id)),
                    _ => Err(format!("expected an id such as {}..., got {text:?}", $prefix)),
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        #[cfg(feature = "sql")]
        impl rusqlite::ToSql for $name {
            fn to_sql(&self, to: rusqlite::types::Assign) -> rusqlite::Result<()> {
                self.as_str().to_sql(to)
            }
        }

        #[cfg(feature = "sql")]
        impl rusqlite::types::FromSql for $name {
            fn column_result(value: rusqlite::types::ValueRef) -> rusqlite::types::FromSqlResult<Self> {
                value.as_str()?.parse().map_err(|_| rusqlite::types::FromSqlError::InvalidType)
            }
        }

        texts!($name);
    )+};
}

ids! {
    /// A folder Boite works in.
    ProjectId = "prj_";
    /// A login of a provider.
    AccountId = "acc_";
    /// A conversation.
    ThreadId = "thr_";
    /// One prompt and the work it started.
    TurnId = "trn_";
    MessageId = "msg_";
    /// A call an agent waits for a person to allow.
    RequestId = "req_";
    /// Something an agent asks a person.
    QuestionId = "qst_";
    /// A device that was let in.
    SessionId = "ses_";
    /// A workflow that was started.
    RunId = "wfr_";
    /// Several models that answer one request. They once held debates.
    CouncilId = "cnl_" | "dbt_";
    /// A persistent agent.
    MochiId = "agt_profile_";
    /// What ties it to its conversation.
    MochiSessionId = "agt_session_";
    /// Something it does regularly.
    RoutineId = "agt_routine_";
    /// The way of an outside agent to it.
    RemoteId = "agt_remote_";
    PanelAppId = "app_";
    PanelSourceId = "src_";
    /// Something outside that wakes it.
    TriggerId = "agt_trigger_";
    /// Mail that it reads.
    MailboxId = "agt_mailbox_";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_survives_its_text_and_refuses_another_kind() {
        let id = ThreadId::new();
        assert_eq!(id.to_string().parse(), Ok(id));
        assert_eq!(serde_json::to_string(&id).unwrap(), format!("\"{id}\""));
        assert!(id.to_string().parse::<TurnId>().is_err());
        assert!("thr_short".parse::<ThreadId>().is_err());
    }
}
