//! The whole program at work: a core in a folder of its own, its host, the agent that repeats what it is told, and a
//! client. A test here says what a person would see.
#![cfg_attr(
    not(target_os = "linux"),
    allow(unused_imports, dead_code, reason = "a test that only runs on Linux leaves the names it uses behind")
)]

mod absence;
mod accounts;
mod acp;
mod activity;
mod afar;
mod ahead;
mod artifacts;
mod asks;
mod attachments;
#[cfg(not(target_os = "macos"))]
mod behind;
mod bounds;
mod brain;
mod browser;
#[cfg(target_os = "linux")]
mod builds;
#[cfg(unix)]
mod builtins;
mod capabilities;
mod children;
mod children_cards;
mod choices;
mod claude;
mod codex;
mod commands;
mod computer;
mod contacts;
mod conversations;
mod core;
mod council;
mod designs;
mod desktop;
mod desktop_real;
mod desktop_shared;
mod devices;
mod drafts;
#[cfg(target_os = "linux")]
mod dsh;
mod echo;
mod far;
mod gateway;
#[cfg(unix)]
mod given;
mod goals;
mod gone;
mod group;
mod guide;
mod import;
mod incidents;
mod incidents_fixes;
mod installs;
mod internet;
mod journal;
mod letters;
mod limits;
mod links;
mod live;
mod logs;
#[cfg(unix)]
mod mail;
mod mcp;
#[cfg(unix)]
mod merges;
mod mobiles;
mod mochis;
mod mochis_bounds;
mod mochis_cards;
mod mochis_desk;
mod mochis_held;
mod mochis_kept;
mod mochis_mail;
mod mochis_passes;
mod mochis_triggers;
mod moves;
mod moves_mochis;
mod muse;
mod outbound;
mod outside;
mod panel_apps;
#[cfg(unix)]
mod permissions;
mod pi;
mod plugins;
mod pointer;
mod policy;
mod presence;
mod problems;
mod projects;
mod providers;
mod proxy;
mod pulls;
mod reading;
mod references;
mod refusals;
mod resources;
mod restarts;
#[cfg(target_os = "linux")]
mod root;
#[cfg(target_os = "linux")]
mod screens;
mod scripts;
mod search;
mod secrets;
mod settings;
mod shell;
mod ship;
mod small;
mod speech;
mod stage;
mod state;
mod steps;
mod stops;
mod talk;
mod team;
mod telemetry;
mod terminals;
mod threads;
mod titles;
mod todos;
mod transcripts;
mod turns;
#[cfg(unix)]
mod update;
/// Only a service of Linux takes the place of itself. The desktop app is on every system.
#[cfg(not(unix))]
mod update {
    mod window;
}
mod updates;
mod usage;
mod wakes;
mod windows;
mod workflows;
mod workspace;
