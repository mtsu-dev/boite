//! Boite as a native window: a client of a core that runs, drawn by egui. The look is that of `packages/ui`.

// A page has less to do than a program, whose build is the one that says what nothing needs.
#![cfg_attr(afar, allow(dead_code, unused_imports))]

mod activity;
mod agents;
mod app;
mod aside;
mod ask;
mod asks;
mod back;
mod backdrop;
#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_os = "android")]
#[path = "android/mod.rs"]
mod browser;
mod captured;
mod card;
#[cfg(all(test, not(target_os = "android")))]
#[path = "android/change.rs"]
mod change;
mod chip;
mod choices;
mod chords;
mod commands;
mod composer;
mod context;
mod conversation;
mod crew;
mod cut;
mod decision;
pub mod desk;
#[cfg_attr(target_arch = "wasm32", path = "browser/dialogs.rs")]
#[cfg_attr(target_os = "android", path = "android/dialogs.rs")]
mod dialogs;
mod diff;
#[cfg_attr(target_arch = "wasm32", path = "browser/disk.rs")]
mod disk;
mod docked;
mod drafts;
mod edge;
mod edits;
mod effort;
mod experiments;
mod export;
mod faces;
mod facts;
mod files;
mod find;
mod folders;
mod foot;
mod forked;
mod form;
pub mod glance;
mod habits;
#[cfg(all(test, not(target_os = "android")))]
#[path = "android/handed.rs"]
mod handed;
#[cfg(any(test, target_os = "android"))]
#[path = "android/heard.rs"]
mod heard;
mod home;
mod imports;
mod incidents;
mod kept;
mod kept_words;
mod limit;
mod limits;
mod link;
mod lit;
mod live;
mod logo;
mod mail;
mod markdown;
mod menu;
mod mochis;
mod models;
mod motion;
mod moving;
mod naming;
pub mod notices;
mod numbered;
mod ongoing;
mod order;
#[cfg_attr(afar, path = "browser/outside.rs")]
mod outside;
#[cfg_attr(target_arch = "wasm32", path = "browser/over.rs")]
#[cfg_attr(target_os = "android", path = "android/over.rs")]
mod over;
mod pages;
mod palette;
mod pan;
mod panel;
mod paths;
mod people;
mod phone;
mod phrases;
mod pictures;
mod pinned;
mod plan;
mod popover;
mod portraits;
mod presence;
mod rail;
mod robots;
mod row;
mod runs;
mod said;
#[cfg(all(test, not(target_os = "android")))]
#[path = "android/sealed.rs"]
mod sealed;
mod search;
mod secret;
mod sending;
mod sheet;
mod shown;
mod sidebar;
mod signs;
mod spell;
mod spelling;
mod state;
mod steps;
mod stopped;
mod store;
mod strip;
mod suggest;
mod tabs;
#[cfg_attr(target_arch = "wasm32", path = "browser/tasks.rs")]
mod tasks;
mod team;
mod tech;
mod terminal;
mod texts;
mod theme;
mod tiles;
mod times;
mod tint;
mod tip;
mod titlebar;
mod toasts;
mod tool;
mod undo;
mod updates;
#[cfg_attr(target_arch = "wasm32", path = "browser/vault.rs")]
mod vault;
mod voice;
mod waiting;
mod wave;
#[cfg(all(test, not(target_os = "android")))]
#[path = "android/ways.rs"]
mod ways;
pub mod web;
mod welcome;
mod wheel;
mod whip;
mod words;
mod work;
mod zoom;

pub use app::{App, Shown};
pub use desk::Desk;
pub use link::folder;
pub use panel::apps::HOST;
pub use panel::{design_page, design_state};
pub use shown::live::host;
pub use words::Words;
