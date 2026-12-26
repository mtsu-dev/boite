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
use std::{
    collections::HashMap,
    env, mem,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    sync::watch,
    time::{sleep, timeout},
};

/// How long whoever looks waits for the first line.
const FIRST: Duration = Duration::from_secs(3);
/// How long until it is looked at again after it ended, as it does when it is updated, and while it goes on failing.
const SOON: Duration = Duration::from_secs(2);
const LATER: Duration = Duration::from_secs(30);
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
        let is_first = !mem::replace(&mut watch.is_on, true);
        is_first.then(|| watch.news.subscribe())
    };
    if let Some(mut news) = is_first {
        let spec = Spec {
            program: program.to_string_lossy().into_owned(),
            args: vec!["watch".into()],
            cwd: env::home_dir().unwrap_or_else(|| "/".into()).to_string_lossy().into_owned(),
            ..Spec::default()
        };
        host::task::spawn(follow(app, spec));
        let _ = timeout(FIRST, news.changed()).await;
    }
    // The disk may take its time, and whoever holds the lock has everybody wait.
    let place = Place::of(&cwd);
    let mut watch = app.builds.watch.lock();
    let runs = place.runs(&watch.runs);
    if let Some(said) = watch.looked.get_mut(&thread_id) {
        said.clone_from(&runs);
    }
    Ok(runs)
}

/// A folder under both its names, as it is given and as it really is, each with the checkout that holds it. A worktree may
/// lie in the checkout it is of, so the nearest one counts.
struct Place([(PathBuf, Option<PathBuf>); 2]);

impl Place {
    fn of(cwd: &str) -> Self {
        let real = host::real(Path::new(cwd)).unwrap_or_else(|_| cwd.into());
        Self([cwd.into(), real].map(|folder| {
            let checkout = folder.ancestors().find(|folder| folder.join(".git").exists()).map(Path::to_path_buf);
            (folder, checkout)
        }))
    }

    /// Those asked from its checkout, the last asked first. Where Git knows none, from each folder above.
    fn runs(&self, all: &[Seen]) -> Vec<Run> {
        let is_its = |seen: &&Seen| {
            // One whose fleet no longer knows where it came from is of nobody.
            !seen.path.is_empty()
                && self.0.iter().any(|(folder, checkout)| match checkout {
                    Some(checkout) => checkout == Path::new(&seen.path),
                    None => folder.starts_with(&seen.path),
                })
        };
        let mut own: Vec<_> = all.iter().filter(is_its).map(|seen| seen.run.clone()).collect();
        own.sort_by_key(|run| std::cmp::Reverse(run.asked));
        own.truncate(MOST);
        own
    }
}

/// As long as somebody looks. A fleet that ends meanwhile runs nothing, and is asked again.
async fn follow(app: &'static App, spec: Spec) {
    let mut left = app.hub.lock().closed.subscribe();
    let (mut errand, mut wait) = (Errand::start(app, spec.clone()), SOON);
    while is_looked_at(app) {
        let next = async {
            match &mut errand {
                Ok(errand) => errand.next().await,
                Err(error) => {
                    log!("builds: fleet watch: {error:?}");
                    Said::Ended { code: None }
                }
            }
        };
        let said = tokio::select! {
            said = next => said,
            _ = left.changed() => continue,
        };
        match said {
            Said::Line(line) => match serde_json::from_str(&line) {
                Ok(Line { runs }) => {
                    heard(app, runs);
                    wait = SOON;
                }
                Err(error) => log!("builds: a line of fleet watch: {error}"),
            },
            Said::Complaint(line) => log!("builds: fleet watch: {line}"),
            Said::Ended { .. } => {
                heard(app, vec![]);
                sleep(mem::replace(&mut wait, LATER)).await;
                errand = Errand::start(app, spec.clone());
            }
        }
    }
}

/// Whether somebody still does. Whoever begins to right after this says no has the fleet asked anew.
fn is_looked_at(app: &App) -> bool {
    let hub = app.hub.lock();
    let mut watch = app.builds.watch.lock();
    watch.looked.retain(|thread, _| hub.is_watched(Audience::Watchers(*thread)));
    watch.is_on = !watch.looked.is_empty();
    if !watch.is_on {
        watch.runs.clear();
        watch.news.send_replace(());
    }
    watch.is_on
}

/// The fleet says what it runs, all of it each time.
fn heard(app: &'static App, runs: Vec<Seen>) {
    let looked: Vec<_> = {
        let mut watch = app.builds.watch.lock();
        watch.runs.clone_from(&runs);
        watch.news.send_replace(());
        watch.looked.iter().map(|(thread, said)| (*thread, said.clone())).collect()
    };
    for (thread_id, said) in looked {
        // One that was deleted has nobody to tell.
        let Ok(cwd) = app.read(|view| Ok(view.get::<Thread>(thread_id)?.cwd)) else { continue };
        let now = Place::of(&cwd).runs(&runs);
        if now != said {
            app.builds.watch.lock().looked.insert(thread_id, now.clone());
            app.hub.lock().emit(&Ran { thread_id, runs: now });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn a_run_belongs_to_the_conversation_that_works_in_its_checkout() {
        let line = r#"{"runs":[
            {"run":"boite-12","project":"boite","from":"x","path":"/work/boite","state":"waits","box":null,"asked":5,
             "began":null,"secs":null,"cpu":null,"cmd":"cargo test","note":"m3 is busy"},
            {"run":"boite-13","path":"/work/boite","state":"ok","box":"m3","asked":9,"began":9,"secs":4,"cpu":12.5,
             "cmd":"cargo build","note":""},
            {"run":"other-1","path":"/work/boiteos","state":"runs","box":"m3","asked":7,"cmd":"make"},
            {"run":"lost-1","path":"","state":"ok","box":"m3","asked":8,"cmd":"make"}],"boxes":[]}"#;
        let Line { runs } = serde_json::from_str(line).unwrap();
        let of = |cwd: &str| Place::of(cwd).runs(&runs).into_iter().map(|run| run.run).collect::<Vec<_>>();
        assert_eq!(of("/work/boite/crates"), ["boite-13", "boite-12"]);
        assert_eq!(of("/work/boiteos"), ["other-1"]);
        assert!(of("/work").is_empty());
        let ended = &Place::of("/work/boite").runs(&runs)[0];
        assert_eq!((ended.machine.as_deref(), ended.cpu, ended.secs), (Some("m3"), Some(12.5), Some(4.0)));
    }

    #[test]
    fn a_worktree_and_the_project_it_lies_in_have_runs_of_their_own() {
        let root = env::temp_dir().join(format!("boite-runs-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let root = host::real(&root).unwrap();
        let (project, worktree) = (root.join("project"), root.join("project/.boite/worktrees/one"));
        fs::create_dir_all(project.join(".git")).unwrap();
        fs::create_dir_all(worktree.join("src")).unwrap();
        fs::write(worktree.join(".git"), "gitdir: elsewhere").unwrap();
        let run = |name: &str, path: &Path| json!({ "run": name, "path": path, "state": "ok", "asked": 1, "cmd": "x" });
        let line = json!({ "runs": [run("project-1", &project), run("project-2", &worktree)] }).to_string();
        let Line { runs } = serde_json::from_str(&line).unwrap();
        let of = |cwd: &Path| {
            let own = Place::of(&cwd.to_string_lossy()).runs(&runs);
            own.into_iter().map(|run| run.run).collect::<Vec<_>>()
        };
        assert_eq!(of(&worktree.join("src")), ["project-2"]);
        assert_eq!((of(&worktree), of(&project)), (vec!["project-2".into()], vec!["project-1".into()]));
        fs::remove_dir_all(&root).unwrap();
    }
}
