//! What the fleet runs for a conversation: the builds asked from the checkout it works in. The fleet says it line by line
//! as long as somebody looks, and is not asked otherwise.

use super::fleet;
use crate::{
    App,
    errand::{Errand, Said},
    error::{Result, log},
    router::Ctx,
};
use api::{
    Audience, ThreadId,
    builds::{Ran, Run, RunsParams},
    threads::Thread,
};
use host::Spec;
use serde::Deserialize;
use std::{collections::HashMap, env, path::Path, time::Duration};
use tokio::{sync::watch, time::timeout};

/// How long whoever looks waits for the first line.
const FIRST: Duration = Duration::from_secs(3);
/// How many runs of a conversation are shown.
const MOST: usize = 50;

/// Who looks, and what the fleet said last.
#[derive(Default)]
pub struct Watch {
    /// The conversations somebody looked at, with what was said of each.
    looked: HashMap<ThreadId, Vec<Run>>,
    runs: Vec<Seen>,
    is_on: bool,
    /// Changes with each line.
    news: watch::Sender<()>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(default)]
    runs: Vec<Seen>,
}

#[derive(Clone, Deserialize)]
struct Seen {
    /// The root of the checkout it was asked from.
    path: String,
    #[serde(flatten)]
    run: Run,
}

pub async fn of(Ctx { app, .. }: Ctx, RunsParams { thread_id }: RunsParams) -> Result<Vec<Run>> {
    // A conversation that is not there is said so.
    let cwd = app.read(|view| Ok(view.get::<Thread>(thread_id)?.cwd))?;
    let Some(program) = fleet::eyes() else { return Ok(vec![]) };
    let is_first = {
        let mut watch = app.builds.watch.lock();
        watch.looked.entry(thread_id).or_default();
        let is_first = !std::mem::replace(&mut watch.is_on, true);
        is_first.then(|| watch.news.subscribe())
    };
    if let Some(mut news) = is_first {
        let spec = Spec {
            program: program.to_string_lossy().into_owned(),
            args: vec!["watch".into()],
            cwd: env::home_dir().unwrap_or_else(|| "/".into()).to_string_lossy().into_owned(),
            ..Spec::default()
        };
        tokio::spawn(follow(app, spec));
        let _ = timeout(FIRST, news.changed()).await;
    }
    let mut watch = app.builds.watch.lock();
    let runs = from(&watch.runs, &cwd);
    if let Some(said) = watch.looked.get_mut(&thread_id) {
        said.clone_from(&runs);
    }
    Ok(runs)
}

/// Those asked from the checkout that holds a folder, the last asked first.
fn from(runs: &[Seen], cwd: &str) -> Vec<Run> {
    let real = host::real(Path::new(cwd)).unwrap_or_else(|_| cwd.into());
    let is_its = |seen: &&Seen| Path::new(cwd).starts_with(&seen.path) || real.starts_with(&seen.path);
    let mut own: Vec<_> = runs.iter().filter(is_its).map(|seen| seen.run.clone()).collect();
    own.sort_by_key(|run| std::cmp::Reverse(run.asked));
    own.truncate(MOST);
    own
}

async fn follow(app: &'static App, spec: Spec) {
    if let Err(error) = listen(app, spec).await {
        log!("builds: fleet watch: {error:?}");
    }
    let mut watch = app.builds.watch.lock();
    (watch.is_on, watch.runs) = (false, vec![]);
    watch.looked.clear();
    watch.news.send_replace(());
}

/// Until nobody looks any more, or the fleet ends.
async fn listen(app: &'static App, spec: Spec) -> Result<()> {
    let mut left = app.hub.lock().closed.subscribe();
    let mut errand = Errand::start(app, spec)?;
    loop {
        {
            let hub = app.hub.lock();
            let mut watch = app.builds.watch.lock();
            watch.looked.retain(|thread, _| hub.is_watched(Audience::Watchers(*thread)));
            if watch.looked.is_empty() {
                return Ok(());
            }
        }
        tokio::select! {
            said = errand.next() => match said {
                Said::Line(line) => heard(app, &line)?,
                Said::Complaint(_) => {}
                Said::Ended { .. } => return Ok(()),
            },
            _ = left.changed() => {}
        }
    }
}

fn heard(app: &'static App, line: &str) -> Result<()> {
    let Line { runs } = serde_json::from_str(line)?;
    let looked: Vec<_> = {
        let mut watch = app.builds.watch.lock();
        watch.runs.clone_from(&runs);
        watch.news.send_replace(());
        watch.looked.iter().map(|(thread, said)| (*thread, said.clone())).collect()
    };
    for (thread_id, said) in looked {
        // One that was deleted has nobody to tell.
        let Ok(cwd) = app.read(|view| Ok(view.get::<Thread>(thread_id)?.cwd)) else { continue };
        let now = from(&runs, &cwd);
        if now != said {
            app.builds.watch.lock().looked.insert(thread_id, now.clone());
            app.hub.lock().emit(&Ran { thread_id, runs: now });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_belongs_to_the_conversation_that_works_in_its_checkout() {
        let line = r#"{"runs":[
            {"run":"boite-12","project":"boite","from":"x","path":"/work/boite","state":"waits","box":null,"asked":5,
             "began":null,"secs":null,"cpu":null,"cmd":"cargo test","note":"m3 is busy"},
            {"run":"boite-13","path":"/work/boite","state":"ok","box":"m3","asked":9,"began":9,"secs":4,"cpu":12.5,
             "cmd":"cargo build","note":""},
            {"run":"other-1","path":"/work/boiteos","state":"runs","box":"m3","asked":7,"cmd":"make"}],"boxes":[]}"#;
        let Line { runs } = serde_json::from_str(line).unwrap();
        let of = |cwd: &str| from(&runs, cwd).into_iter().map(|run| run.run).collect::<Vec<_>>();
        assert_eq!(of("/work/boite/crates"), ["boite-13", "boite-12"]);
        assert_eq!(of("/work/boiteos"), ["other-1"]);
        assert!(of("/work").is_empty());
        let ended = &from(&runs, "/work/boite")[0];
        assert_eq!((ended.machine.as_deref(), ended.cpu, ended.secs), (Some("m3"), Some(12.5), Some(4.0)));
    }
}
