//! Codex's computer use, one tool at a time and without a model: OpenAI's signed programs move the screen, an agent of
//! Boite says what to do, and a person allows each app.
//!
//! What is here only reads and writes lines. Who finds the programs, checks their signature, starts them, keeps the time
//! and shows the cards is the core. Ported, as its two brokers are, from codex-computer-use-mcp (MIT, see
//! `THIRD_PARTY_NOTICES.md`).

mod answer;
mod broker;
mod sky;
mod tools;

pub use answer::{Answer, Picture, windows as read_windows};
pub use broker::{Broker, Client, Said, TOOL_SECONDS, Wish, config, environment};
pub use sky::{HOST, Sky};
pub use tools::{System, problem, tools};
