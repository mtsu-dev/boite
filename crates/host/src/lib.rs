//! Every process Boite starts, and the operating system behind them.
//!
//! Agents and terminals belong to a small process of their own, `boite host`, which outlives the core: a core
//! that updates, crashes or restarts finds them still running and misses none of what they wrote. The host
//! understands nothing of what passes through it. It keeps output until the core says it is safe.
//!
//! - [`Host`] is the core's side of it: [`Host::connect`], then [`Host::spawn`] or [`Host::adopt`] a [`Child`].
//! - [`server::run`] is the process itself.
//! - [`machine`] is what the whole machine is and uses, [`network`] where its addresses lead, and [`outbound`] the
//!   local source addresses of its default route.
//! - [`desktop`] is a screen nobody sees, for the programs of an agent.
//! - [`windows`] are what the programs of this machine show, and pictures of them.
//! - [`sandbox`] is a closed room for the commands of somebody who is not at this machine.
//! - [`speech`] is what listens to a dictation, a process that lives as long as its model is wanted.
//! - [`command`] runs a short command such as `git status`, directly, with no host involved.
//! - [`task`] starts what runs beside the rest, in this process.
//! - [`hand`] gives a secret to a program where the system keeps each conversation in a box.
//! - `os` is the only place that differs from one system to another.

mod client;
mod command;
pub mod computer;
pub mod desktop;
mod frame;
mod hand;
pub mod machine;
pub mod network;
#[expect(unsafe_code, reason = "what only the system has is behind its C interface; each block says why it is sound")]
mod os;
pub mod outbound;
mod removal;
pub mod sandbox;
pub mod server;
pub mod speech;
pub mod task;
pub mod windows;

pub use client::{Child, Host, Output};
pub use command::{Captured, Finished, capture, command, locate, locate_on, locate_program, places, run, settle};
pub use frame::{
    Bounds, ChildId, Ended, Exit, Left, Load, Measure, News, Process, Size, Spec, Status, Traffic, VERSION as PROTOCOL,
};
pub use hand::{Handed, Recipient, hand};
/// What `BROWSER` is set to for an agent whose links Boite shows itself: it takes one, and opens nothing.
pub use os::NO_BROWSER;
pub use os::subvolume;
pub use os::{
    Awake, Changes, Driven, FOLLOWS, Fence, Fenced, Firewall, Kind, Look, METERS, SIMULATORS, Stream, Tree, Wish,
    android_sdk, begin, browsers, can_write, certificates, chat_apps, compared, conpty, dial, documents, drive, fence,
    git, give_back_memory, graphics, has_tools, hold, hostname, hush_tools, hushed, identity, identity_of, is_at,
    is_only_name, is_private_file, is_script, is_told, is_worked_in, keepers, launcher, link_file, link_folder, look,
    look_at, make_file, make_program, name_locale, new_file, open_file, open_itself, path_of, place, private_file,
    private_folder, read_once, real, room, sandbox_path, share_memory, shell, stamp, start_key, take_output,
    told_to_end, trade, turn_into,
};
pub use outbound::{Outbound, outbound};
pub use removal::remove_folder;
pub use server::AHEAD;

/// This system by the name that the file of an agent, a client and another machine know. A phone is a small Linux.
pub const OS: &str = if cfg!(target_os = "android") { "linux" } else { std::env::consts::OS };
