//! The machines of one owner: which ones make a group, the devices they all let in, and how a client gets from one to
//! another.

use crate::{
    Audience::Everyone,
    ById, DEVICE, Done, Empty, OWNER, SessionId, Time,
    call::{events, methods},
    devices::Role,
    none,
};
use serde::{Deserialize, Serialize};

methods! {
    /// The group of this machine, if it has one. A device sees no other device.
    Get = "group.get" (Empty) -> Option<Group>, DEVICE;
    Create = "group.create" (NameParams) -> Group, OWNER;
    Rename = "group.rename" (NameParams) -> Group, OWNER;
    /// A text that lets one other machine in, within ten minutes.
    Invite = "group.invite" (Empty) -> Invitation, OWNER;
    /// Enters the group that such a text comes from.
    Join = "group.join" (JoinParams) -> Group, OWNER;
    Leave = "group.leave" (Empty) -> Done, OWNER;
    /// Sends another machine away.
    Remove = "group.remove" (MachineParams) -> Group, OWNER;
    /// Says whose settings the others follow. The app of a person takes them there (`settings.follow`), not the machines.
    SetSettingsHome = "group.settingsHome" (HomeParams) -> Group, OWNER;
    /// Says which machine new mochis are made on.
    SetBotsHome = "group.botsHome" (HomeParams) -> Group, OWNER;
    /// What lets this client in at another machine, once, for one that has a token here and no key of its own.
    GetTicket = "group.ticket" (TicketParams) -> Ticket, DEVICE;
    /// A link that lets one device in at every machine. A computer that opens it joins the group instead.
    AddDevice = "group.addDevice" (Empty) -> DeviceLink, OWNER;
    /// The link is worth nothing any more.
    CancelDevice = "group.cancelDevice" (CancelParams) -> Done, OWNER;
    RevokeDevice = "group.revokeDevice" (ById) -> Group, OWNER;
    /// A device that has a token here gives the key it made since, and every machine lets it in.
    EnrollDevice = "group.enrollDevice" (EnrollParams) -> Enrolled, DEVICE;
}

events! {
    /// Which machines and devices there are changed, or what is known of one.
    Updated = "group.updated", |_| Everyone, DEVICE;
    /// Somebody was seen, or went.
    Presence = "group.presence", |_| Everyone, DEVICE;
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Updated {}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Presence {}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub name: String,
    /// This machine.
    #[serde(rename = "self")]
    pub own: String,
    pub cores: Vec<Machine>,
    pub devices: Vec<Device>,
    /// The device that asks.
    #[serde(default, skip_serializing_if = "none")]
    pub device: Option<String>,
    /// The machine whose settings the others follow.
    #[serde(default, skip_serializing_if = "none")]
    pub settings_home: Option<String>,
    /// The machine that has the mochis.
    #[serde(default, skip_serializing_if = "none")]
    pub bots_home: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub core_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "none")]
    pub os: Option<String>,
    /// Where it answers, the best way first.
    pub addresses: Vec<String>,
    /// How many times it was let in.
    pub epoch: u64,
    #[serde(default, skip_serializing_if = "none")]
    pub last_seen_at: Option<Time>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub role: Role,
    /// The machine that let it in.
    #[serde(default, skip_serializing_if = "none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub added_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub last_seen_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub online: Option<bool>,
    /// It has a token, and no key of its own yet.
    #[serde(default, skip_serializing_if = "none")]
    pub legacy: Option<bool>,
    /// What it is among the devices that this machine let in, [`List`](crate::devices::List).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<SessionId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NameParams {
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub invite: String,
    pub expires_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JoinParams {
    /// The text itself, or a link that holds it.
    pub invite: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineParams {
    pub core_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeParams {
    /// None of them, if null.
    pub core_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketParams {
    pub core_id: String,
    /// The address it is for, one of those the machine gives. The best one if nothing is said.
    #[serde(default, skip_serializing_if = "none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ticket {
    pub ticket: String,
    pub core_id: String,
    pub addresses: Vec<String>,
    pub url: String,
    pub expires_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceLink {
    pub url: String,
    pub expires_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CancelParams {
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrollParams {
    pub public_key: String,
    #[serde(default, skip_serializing_if = "none")]
    pub name: Option<String>,
    pub at: Time,
    pub sig: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Enrolled {
    pub id: String,
    pub group: Group,
}
