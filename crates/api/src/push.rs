//! Notifications of a phone or a browser: where they go, which ones, and what one says.

mod excerpt;
mod said;

pub use excerpt::excerpt;
pub use said::{limit, permission, question};

use crate::{DEVICE, Done, Empty, ThreadId, call::methods, none};
use serde::{Deserialize, Serialize};

methods! {
    /// Whether the device that asks has them, and the key its browser needs to subscribe.
    Status = "push.status" (Empty) -> Subscribed, DEVICE;
    Subscribe = "push.subscribe" (Subscription) -> Done, DEVICE;
    Kinds = "push.kinds" (Wanted) -> Done, DEVICE;
    Unsubscribe = "push.unsubscribe" (Empty) -> Done, DEVICE;
    Test = "push.test" (Empty) -> Done, DEVICE;
}

/// What a notification is about: what a device turns on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Approvals,
    Questions,
    Direct,
    Updates,
    /// A question that keeps nobody waiting.
    Optional,
    Finished,
    Errors,
    Limits,
}

impl Kind {
    /// What a computer has a switch for, where it has none of its own.
    pub fn wide(self) -> Self {
        match self {
            Self::Direct => Self::Finished,
            Self::Optional => Self::Questions,
            kind => kind,
        }
    }

    pub const ALL: [Self; 8] = [
        Self::Approvals,
        Self::Questions,
        Self::Direct,
        Self::Updates,
        Self::Optional,
        Self::Finished,
        Self::Errors,
        Self::Limits,
    ];
}

/// The kinds a device takes. A computer has fewer switches than a phone, which says its own in `phone_kinds`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    #[serde(default, skip_serializing_if = "none")]
    pub kinds: Option<Vec<Kind>>,
    #[serde(default, skip_serializing_if = "none")]
    pub phone_kinds: Option<Vec<Kind>>,
}

/// Where the notifications of a device go: an address at the push service of its browser, and the keys to seal them.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    pub keys: Keys,
    #[serde(flatten)]
    pub wanted: Wanted,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Keys {
    pub p256dh: String,
    pub auth: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subscribed {
    pub public_key: String,
    pub subscribed: bool,
    #[serde(flatten)]
    pub wanted: Wanted,
}

/// The few sentences the page of a device has in its own language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Label {
    Done,
    Failed,
    NeedsYou,
    Connected,
    LimitWeekly,
    LimitFiveHour,
}

/// The numbers in one of these sentences.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Values {
    pub percent: String,
}

/// What a device receives.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notification {
    pub title: String,
    pub body: String,
    pub thread_id: Option<ThreadId>,
    /// One takes the place of an older one with the same tag.
    pub tag: String,
    #[serde(default, skip_serializing_if = "none")]
    pub label: Option<Label>,
    #[serde(default, skip_serializing_if = "none")]
    pub values: Option<Values>,
    #[serde(default, skip_serializing_if = "none")]
    pub kind: Option<Kind>,
    /// How many conversations wait for the person.
    #[serde(default, skip_serializing_if = "none")]
    pub badge: Option<u32>,
    /// Which core it comes from, for a device whose page belongs to none.
    #[serde(default, skip_serializing_if = "none")]
    pub core: Option<String>,
}
