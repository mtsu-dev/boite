//! Every process Boite starts, and the operating system behind them.
//!
//! Agents and terminals belong to a small process of their own, `boite host`, which outlives the core: a core
//! that updates, crashes or restarts finds them still running and misses none of what they wrote. The host
//! understands nothing of what passes through it. It keeps output until the core says it is safe.
//!
//! - [`Host`] is the core's side of it: [`Host::connect`], then [`Host::spawn`] or [`Host::adopt`] a [`Child`].
//! - [`server::run`] is the process itself.
//! - [`command`] runs a short command such as `git status`, directly, with no host involved.
//! - `os` is the only place that differs from one system to another.

mod client;
mod command;
mod frame;
mod os;
pub mod server;

pub use client::{Child, Host, Output};
pub use command::{Finished, command, locate};
pub use frame::{ChildId, Exit, Load, Spec, Status};
pub use os::private_folder;
pub use server::AHEAD;
