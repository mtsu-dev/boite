//! The whole program at work: a core in a folder of its own, its host, the agent that repeats what it is told, and a
//! client. A test here says what a person would see.
#![cfg_attr(
    not(target_os = "linux"),
    allow(unused_imports, dead_code, reason = "a test that only runs on Linux leaves the names it uses behind")
)]

mod accounts;
#[cfg(unix)]
mod acp;
mod activity;
mod artifacts;
mod attachments;
mod brain;
mod browser;
mod choices;
mod claude;
#[cfg(unix)]
mod codex;
mod commands;
#[cfg(unix)]
mod contacts;
mod conversations;
mod core;
mod council;
mod designs;
mod desktop;
mod devices;
mod drafts;
#[cfg(target_os = "linux")]
mod dsh;
mod echo;
mod far;
mod gateway;
mod goals;
mod group;
mod import;
mod incidents;
#[cfg(unix)]
mod installs;
mod internet;
mod letters;
mod limits;
mod links;
mod live;
mod logs;
#[cfg(unix)]
mod mcp;
#[cfg(unix)]
mod mochis;
#[cfg(unix)]
mod mochis_cards;
#[cfg(unix)]
mod mochis_mail;
#[cfg(unix)]
mod mochis_passes;
#[cfg(unix)]
mod mochis_triggers;
#[cfg(unix)]
mod moves;
#[cfg(unix)]
mod moves_mochis;
#[cfg(unix)]
mod muse;
mod outside;
mod panel_apps;
#[cfg(unix)]
mod pi;
#[cfg(unix)]
mod plugins;
#[cfg(unix)]
mod policy;
#[cfg(unix)]
mod presence;
mod projects;
mod providers;
#[cfg(unix)]
mod pulls;
mod reading;
mod refusals;
mod resources;
mod restarts;
mod search;
mod secrets;
mod settings;
mod ship;
mod small;
mod speech;
mod stage;
mod state;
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
