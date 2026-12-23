//! The whole program at work: a core in a folder of its own, its host, the agent that repeats what it is told, and a
//! client. A test here says what a person would see.

mod accounts;
#[cfg(unix)]
mod acp;
mod activity;
mod artifacts;
mod attachments;
mod brain;
mod browser;
#[cfg(unix)]
mod builtins;
mod claude;
mod codex;
mod commands;
mod conversations;
mod core;
mod council;
mod designs;
mod desktop;
mod devices;
mod drafts;
mod echo;
mod far;
mod gateway;
#[cfg(unix)]
mod given;
mod goals;
mod group;
mod import;
mod incidents;
#[cfg(unix)]
mod installs;
mod internet;
mod letters;
mod limits;
mod logs;
#[cfg(unix)]
mod mcp;
#[cfg(unix)]
mod merges;
#[cfg(unix)]
mod mochis;
#[cfg(unix)]
mod mochis_cards;
mod mochis_held;
#[cfg(unix)]
mod mochis_passes;
#[cfg(unix)]
mod moves;
mod moves_mochis;
#[cfg(unix)]
mod muse;
mod outside;
mod policy;
#[cfg(unix)]
mod presence;
mod projects;
mod providers;
#[cfg(unix)]
mod pulls;
mod resources;
mod restarts;
mod search;
mod secrets;
mod settings;
mod small;
mod speech;
mod stage;
mod steps;
mod talk;
mod team;
mod terminals;
mod threads;
mod titles;
mod todos;
mod transcripts;
mod turns;
#[cfg(unix)]
mod update;
#[cfg(unix)]
mod updates;
mod usage;
mod wakes;
mod windows;
mod workflows;
mod workspace;
