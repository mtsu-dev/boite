//! The whole program at work: a core in a folder of its own, its host, the agent that repeats what it is told, and a
//! client. A test here says what a person would see.

mod accounts;
#[cfg(unix)]
mod acp;
mod activity;
mod attachments;
mod claude;
mod codex;
mod commands;
mod conversations;
mod core;
mod devices;
mod import;
mod providers;
mod resources;
mod restarts;
mod search;
mod settings;
mod stage;
mod terminals;
mod threads;
mod turns;
mod workspace;
