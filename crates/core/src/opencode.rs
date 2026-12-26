//! OpenCode 2, which Boite leads through the server it starts for it.
//!
//! The host runs this program in the place of OpenCode. [`Bridge`] decides what is said and what is done; here it is
//! done. The server goes with this program, and this one with the server.

mod apart;
mod context;
mod server;

use crate::{disk, error::log};
use agents::{
    Env, Session,
    opencode::{Bridge, Do, Steps, To, config},
    rpc::Fault,
};
use anyhow::{Context, Result, bail};
pub use apart::{forget, set_apart};
pub use context::{leave_out, own_folder};
use host::task::Task;
use serde_json::{Map, Value};
use server::{Plan, Server};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{Write, stdin, stdout},
    mem::take,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};
use tokio::{
    runtime::Builder,
    sync::{
        mpsc::{UnboundedSender, unbounded_channel},
        oneshot,
    },
};

/// The program that BoiteOS has in the place of every agent. It runs the real one where no other program reaches the
/// server that it opens.
const SHIM: &str = "/usr/lib/boiteos/agents/shim";
/// How many conversations and folders are remembered. Past that, all of it is learned again.
const REMEMBERED: usize = 2000;

/// Changes what OpenCode is configured with above every file of the person. What is there and cannot be read stays, for
/// OpenCode to refuse.
pub fn configure(env: &mut Env, change: impl FnOnce(&mut Map<String, Value>)) {
    let own = env.iter().rev().find(|(name, _)| name == config::INLINE).map(|(_, own)| own.clone());
    let own = own.unwrap_or_else(|| env::var(config::INLINE).ok());
    if let Some(mut config) = config::read(own.as_deref()) {
        change(&mut config);
        env.push((config::INLINE.into(), Some(Value::Object(config).to_string())));
    }
}

/// Has this program stand between Boite and OpenCode, unless nobody could reach its server.
pub fn lead(session: &mut Session, env: &mut Env, known: &Path) {
    let is_beside = session.compaction.as_ref().is_some_and(|rules| rules.background);
    configure(env, |config| config::compacts_beside(config, is_beside));
    if is_shut_in(Path::new(&session.program), Path::new(SHIM)) {
        log!(
            Info,
            "acp: {} runs OpenCode 2 in a sandbox the core cannot connect to; it speaks ACP on its stdio",
            session.program
        );
        return;
    }
    let limit = session.limit().map_or("-".into(), |limit| limit.to_string());
    let own = ["opencode".into(), limit, known.to_string_lossy().into(), take(&mut session.program)];
    session.args = own.into_iter().chain(session.args.drain(..).filter(|arg| arg != "acp")).collect();
}

fn is_shut_in(program: &Path, shim: &Path) -> bool {
    host::real(shim).is_ok_and(|shim| host::real(program).is_ok_and(|program| program == shim))
}

/// What happened, in the order it is dealt with. A number is that of a server.
enum News {
    /// A line of Boite, or that it wants no more.
    Line(Option<String>),
    Started(u64, Result<Arc<Server>, String>),
    Told(To, Result<Value, Fault>),
    Event(u64, Value),
    /// The server went by itself, with this code.
    Gone(u64, i32),
}

struct Runner {
    bridge: Bridge,
    news: UnboundedSender<News>,
    plan: Plan,
    /// Where it is kept how many tokens fit in the window of a model.
    known: PathBuf,
    number: u64,
    server: Option<Arc<Server>>,
    /// What tells the last server to stop, and what follows it until it did.
    running: Option<(oneshot::Sender<()>, Task<()>)>,
}

/// Runs until Boite wants no more or OpenCode is gone, and tells the code to leave with.
pub fn run(args: &[&str]) -> Result<i32> {
    let [limit, known, program, args @ ..] = args else { bail!("opencode takes a limit, a file and a program") };
    let own = args.iter().copied().chain(["serve", "--stdio", "--port", "0"]);
    let plan = Plan { program: (*program).into(), args: own.map(String::from).collect() };
    let cwd = env::current_dir().context("no folder to work in")?.to_string_lossy().into_owned();
    let bridge = Bridge::new(cwd, limit.parse().ok(), windows(Path::new(known)), read);
    Builder::new_current_thread().enable_all().build()?.block_on(async {
        let (news, mut heard) = unbounded_channel();
        let lines = news.clone();
        thread::spawn(move || {
            for line in stdin().lines().map_while(Result::ok) {
                if lines.send(News::Line(Some(line))).is_err() {
                    return;
                }
            }
            let _ = lines.send(News::Line(None));
        });
        let mut runner = Runner { bridge, news, plan, known: (*known).into(), number: 0, server: None, running: None };
        while let Some(news) = heard.recv().await {
            if let Some(code) = runner.hear(news)? {
                runner.stop().await;
                return Ok(code);
            }
        }
        Ok(0)
    })
}

impl Runner {
    /// Deals with what happened. Tells the code to leave with when it was the last thing.
    fn hear(&mut self, news: News) -> Result<Option<i32>> {
        let mut steps = Steps::default();
        match news {
            News::Line(Some(line)) => self.bridge.line(&line, &mut steps),
            News::Line(None) => return Ok(Some(0)),
            News::Started(number, result) if number == self.number => {
                let result = result.map(|server| self.server = Some(server));
                self.bridge.started(result, &mut steps);
            }
            News::Event(number, event) if number == self.number => self.bridge.event(event, &mut steps),
            News::Gone(number, code) if number == self.number => return Ok(Some(code)),
            News::Told(to, result) => self.bridge.told(to, result, &mut steps),
            News::Started(..) | News::Event(..) | News::Gone(..) => {}
        }
        let mut out = stdout().lock();
        out.write_all(steps.out.stdin.as_bytes())?;
        out.flush()?;
        steps.todo.into_iter().for_each(|step| self.act(step));
        Ok(None)
    }

    fn act(&mut self, step: Do) {
        match step {
            Do::Start(start) => {
                self.number += 1;
                self.server = None;
                let own = env::var(config::INLINE).ok();
                let plan = self.plan.clone();
                let config = start.config(own.as_deref());
                let (stop, stopped) = oneshot::channel();
                let (number, news, last) = (self.number, self.news.clone(), self.running.take());
                let follow = async move {
                    if let Some((stop, last)) = last {
                        let _ = stop.send(());
                        let _ = last.await;
                    }
                    server::follow(&plan, config, number, &news, stopped).await;
                };
                self.running = Some((stop, host::task::spawn(follow)));
            }
            Do::Call(call) => {
                let (server, news) = (self.server.clone(), self.news.clone());
                host::task::spawn(async move {
                    tokio::time::sleep(call.after).await;
                    let result = match server {
                        Some(server) => server.answer(&call).await,
                        None => Err(server::fault("OpenCode connection closed".into())),
                    };
                    let _ = news.send(News::Told(call.to, result));
                });
            }
            Do::Remember(place, window) => {
                // Another process may have written there since.
                let mut windows = windows(&self.known);
                if windows.len() >= REMEMBERED {
                    windows.clear();
                }
                windows.insert(place, window);
                let text = serde_json::to_vec(&windows).unwrap_or_default();
                if let Err(error) = disk::write_whole(&self.known, text) {
                    eprintln!("what fits in the window could not be kept: {error}");
                }
            }
        }
    }

    async fn stop(&mut self) {
        if let Some((stop, last)) = self.running.take() {
            let _ = stop.send(());
            let _ = last.await;
        }
    }
}

fn windows(known: &Path) -> BTreeMap<String, u64> {
    fs::read(known).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// A file of the project, if it is text and no longer than that.
fn read(path: &Path, longest: usize) -> Option<String> {
    let is_short = fs::metadata(path).ok()?.len() <= longest as u64;
    is_short.then(|| fs::read_to_string(path).ok())?
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_program_that_leads_to_the_shim_is_shut_in() {
        let folder = env::temp_dir().join(format!("boite-shim-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let [shim, linked, other] = ["shim", "opencode2", "real"].map(|name| folder.join(name));
        fs::write(&shim, "").unwrap();
        fs::write(&other, "").unwrap();
        symlink(&shim, &linked).unwrap();
        assert!(is_shut_in(&linked, &shim));
        assert!(!is_shut_in(&other, &shim));
        assert!(!is_shut_in(&linked, &folder.join("nowhere")));
        fs::remove_dir_all(&folder).unwrap();
    }
}
