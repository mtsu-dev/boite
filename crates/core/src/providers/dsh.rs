//! What DeepSeek Harness starts with: the rules of the person, a folder for the time of one process, and a fence around
//! it. It holds no key, and is to find none.

use super::Provider;
use crate::{
    App,
    error::{Result, refuse},
    gateway::dsh::{door, gateway},
    projects,
    settings::{compaction, settings},
    store::Db,
    turns::Run,
};
use agents::{
    Bridge, Compaction, Env, Protocol, Session,
    dsh::{EFFORTS, ROUTE, address},
};
use api::{ThreadId, threads::Thread};
use host::{Fence, Fenced, Spec, fence};
use serde::Deserialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// What it has of the variables of this core. The others can hold a key.
const KEPT: [&str; 9] = ["PATH", "Path", "SystemRoot", "WINDIR", "PATHEXT", "ComSpec", "LANG", "LC_ALL", "TZ"];
/// The agents whose hooks it can run: the name of their file, and what its own module for them ends with.
const HOOKS: [(&str, &str); 2] = [("claude", "claude-code"), ("codex", "codex")];

/// What a conversation of dsh starts with, besides what each agent does.
pub fn complete(app: &App, db: &Db, provider: &Provider, thread: &Thread, session: &mut Session) -> Result<()> {
    gateway(db, provider)?;
    if session.asked_model().is_some_and(|model| model != ROUTE) {
        refuse!("dsh only runs DeepSeek Flash on OpenCode Go");
    }
    if session.effort.as_ref().is_some_and(|effort| !EFFORTS.contains(&&**effort)) {
        refuse!("Unsupported dsh effort");
    }
    let settings = settings(db)?;
    let rules = compaction(&settings, thread);
    session.compaction = Some(Compaction {
        tokens: rules.auto_compact.and_then(|rule| rule.tokens).map(|tokens| tokens.0.into()),
        background: rules.background_compaction,
        summary: rules.compaction_summary,
        starts_at: None,
    });
    session.summaries = settings.tool_summaries;
    session.relay = Some(door(app));
    session.additions = scratch(app, thread.id).to_string_lossy().into_owned();
    session.bridges = bridges(session)?;
    Ok(())
}

fn scratch(app: &App, thread: ThreadId) -> PathBuf {
    app.dir.join("dsh").join(thread.to_string())
}

/// What runs the hooks of the person: the modules that came with this very dsh.
fn bridges(session: &Session) -> Result<Vec<Bridge>> {
    let has_none = session.mochi || session.context.as_ref().is_some_and(|context| !context.hooks);
    let Some(home) = session.home.as_ref().filter(|_| !has_none) else { return Ok(vec![]) };
    let mut bridges = vec![];
    for (agent, name) in HOOKS {
        let rules = Path::new(home).join("hooks").join(format!("{agent}.json"));
        if !rules.exists() {
            continue;
        }
        let name = format!("dsh-hooks-{name}");
        let package = format!("@deepseek-ai/{name}");
        let Some(module) = beside(Path::new(&session.program), &package) else {
            refuse!("{} needs {package} installed alongside dsh at the same version", rules.display());
        };
        let rules = rules.to_string_lossy().into_owned();
        bridges.push(Bridge { name, module: address(&module.to_string_lossy()), rules });
    }
    Ok(bridges)
}

#[derive(Deserialize)]
struct Package {
    version: String,
    main: Option<String>,
}

/// The module of a package that is installed where a program is, at the same version.
fn beside(program: &Path, package: &str) -> Option<PathBuf> {
    let read = |folder: &Path| -> Option<Package> {
        serde_json::from_slice(&fs::read(folder.join("package.json")).ok()?).ok()
    };
    let program = program.canonicalize().ok()?;
    let version = program.ancestors().skip(1).find_map(read)?.version;
    let folder = program.ancestors().map(|folder| folder.join("node_modules").join(package)).find(|it| it.is_dir())?;
    let found = read(&folder).filter(|found| found.version == version)?;
    folder.join(found.main?).canonicalize().ok()
}

/// Puts a process of dsh behind its fence, in a folder of its own that has nothing of the last one.
pub fn enclose(app: &App, db: &Db, thread: &Thread, session: &Session, spec: Spec) -> Result<Spec> {
    let (scratch, home) = (PathBuf::from(&session.additions), session.home.clone().unwrap_or_default());
    let _ = fs::remove_dir_all(&scratch);
    host::private_folder(&scratch)?;
    fs::create_dir_all(&home)?;
    let around = Fence {
        program: spec.program,
        args: spec.args,
        cwd: spec.cwd.clone().into(),
        project: projects::of(db, thread)?.map(|project| project.path.into()),
        is_ours: thread.is_private(),
        home: home.into(),
        scratch,
        data: app.dir.clone(),
        boite: app.program.clone(),
    };
    let Fenced { program, args, env } = match fence(&around) {
        Ok(fenced) => fenced,
        Err(why) => refuse!("{why}"),
    };
    let kept = KEPT.iter().filter_map(|name| Some((name.to_string(), Some(env::var(name).ok()?))));
    let env: Env = kept.chain(spec.env).chain(env).collect();
    Ok(Spec { program, args, env, alone: true, ..spec })
}

/// Its process is over: so is what it had for that time.
pub fn clear(run: &Run) {
    if run.protocol == Protocol::Dsh {
        let _ = fs::remove_dir_all(&run.session.additions);
    }
}

/// What it said as it ended, for the person.
pub fn explain(complaint: &str) -> &str {
    if complaint.starts_with("setpriv:") { "dsh needs a kernel and setpriv with Landlock support" } else { complaint }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_module_for_hooks_is_the_one_of_the_same_version() {
        let root = env::temp_dir().join(format!("boite-dsh-{}", std::process::id()));
        let package = |name: &str, version: &str| {
            let folder = root.join("node_modules/@deepseek-ai").join(name);
            fs::create_dir_all(folder.join("lib")).unwrap();
            let about = format!(r#"{{"version":"{version}","main":"lib/index.js"}}"#);
            fs::write(folder.join("package.json"), about).unwrap();
            for file in ["index.js", "bin.js"] {
                fs::write(folder.join("lib").join(file), "").unwrap();
            }
            folder.join("lib")
        };
        let program = package("dsh", "0.3.0").join("bin.js");
        let module = package("dsh-hooks-codex", "0.3.0").join("index.js");
        package("dsh-hooks-claude-code", "0.2.9");
        assert_eq!(beside(&program, "@deepseek-ai/dsh-hooks-codex"), module.canonicalize().ok());
        for other in ["@deepseek-ai/dsh-hooks-claude-code", "@deepseek-ai/dsh-hooks-none"] {
            assert_eq!(beside(&program, other), None, "{other}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
