//! What DeepSeek Harness starts with: the rules of the person, a folder for the time of one process, and a fence around
//! it. It holds no key, and is to find none.
//!
//! BoiteOS has a box for each conversation. One that can take dsh there has [its shim](SHIM) first under that name, and
//! the fence then goes up inside: around the launcher, it would keep that one from asking for the box.

use super::{
    Provider,
    find::{SHIM, leads_to},
};
use crate::{
    App,
    error::{Result, refuse},
    gateway::dsh::{
        door, gateway,
        sources::{is_auto, is_deepseek},
    },
    projects,
    settings::{compaction, limit, settings},
    store::Db,
    turns::Run,
};
use agents::{
    Bridge, Compaction, Env, Protocol, Session,
    dsh::{EFFORTS, address},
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
/// What starts a program in the box of its conversation, and the variable that names another one, as for the shim.
const LAUNCHER: &str = "/usr/bin/os";
const LAUNCHER_NAMED: &str = "BOITEOS_OS";
/// Where the launcher asks for the box, if not where it always does.
const SOCKET: &str = "BOITEOS_AGENTS_SOCKET";

/// What a conversation of dsh starts with, besides what each agent does.
pub fn complete(app: &App, db: &Db, provider: &Provider, thread: &Thread, session: &mut Session) -> Result<()> {
    gateway(db, provider)?;
    if session.asked_model().is_some_and(|model| !is_deepseek(model) && !is_auto(model)) {
        refuse!("dsh only runs DeepSeek models");
    }
    if session.effort.as_ref().is_some_and(|effort| !EFFORTS.contains(&&**effort)) {
        refuse!("Unsupported dsh effort");
    }
    let settings = settings(db)?;
    let rules = compaction(&settings, thread);
    session.compaction = Some(Compaction {
        tokens: limit(&rules),
        background: rules.background_compaction,
        summary: rules.compaction_summary,
        starts_at: None,
    });
    session.sums_up = settings.tool_summaries;
    session.relay = Some(door(app));
    session.additions = scratch(app, thread.id).to_string_lossy().into_owned();
    session.bridges = bridges(session)?;
    Ok(())
}

fn scratch(app: &App, thread: ThreadId) -> PathBuf {
    app.dir.join("dsh").join(thread.to_string())
}

/// The dsh that a program stands for, and what starts it in the box of its conversation where that is how it starts.
fn started(program: &str) -> Result<(String, Option<String>)> {
    let (own, is_boxed) = behind(program, &host::places("dsh").collect::<Vec<_>>(), Path::new(SHIM))?;
    let named = || env::var(LAUNCHER_NAMED).ok().filter(|named| !named.is_empty());
    Ok((own, is_boxed.then(|| named().unwrap_or_else(|| LAUNCHER.into()))))
}

/// The program itself, and whether the system has a box for it, of all that `PATH` has as dsh. It is for the box even if
/// it was found elsewhere, or it would start on the machine and nobody would know.
fn behind(program: &str, places: &[PathBuf], shim: &Path) -> Result<(String, bool)> {
    let is_shim = |path: &Path| leads_to(path, shim);
    if !is_shim(Path::new(program)) {
        return Ok((program.into(), places.first().is_some_and(|first| is_shim(first))));
    }
    let Some(own) = places.iter().find(|place| !is_shim(place)) else {
        refuse!("dsh is not installed: PATH has no other after {program}")
    };
    Ok((own.to_string_lossy().into_owned(), true))
}

/// What runs the hooks of the person: the modules that came with this very dsh.
fn bridges(session: &Session) -> Result<Vec<Bridge>> {
    let has_none = session.mochi || session.context.as_ref().is_some_and(|context| !context.hooks);
    let Some(home) = session.home.as_ref().filter(|_| !has_none) else { return Ok(vec![]) };
    let (program, _) = started(&session.program)?;
    let mut bridges = vec![];
    for (agent, name) in HOOKS {
        let rules = Path::new(home).join("hooks").join(format!("{agent}.json"));
        if !rules.exists() {
            continue;
        }
        let name = format!("dsh-hooks-{name}");
        let package = format!("@deepseek-ai/{name}");
        let Some(module) = beside(Path::new(&program), &package) else {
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
    let program = host::real(program).ok()?;
    let version = program.ancestors().skip(1).find_map(read)?.version;
    let folder = program.ancestors().map(|folder| folder.join("node_modules").join(package)).find(|it| it.is_dir())?;
    let found = read(&folder).filter(|found| found.version == version)?;
    host::real(folder.join(found.main?)).ok()
}

/// Puts a process of dsh behind its fence, in a folder of its own that has nothing of the last one.
pub fn enclose(app: &App, db: &Db, thread: &Thread, session: &Session, spec: Spec) -> Result<Spec> {
    let (scratch, home) = (PathBuf::from(&session.additions), session.home.clone().unwrap_or_default());
    let _ = fs::remove_dir_all(&scratch);
    host::private_folder(&scratch)?;
    fs::create_dir_all(&home)?;
    let (program, launcher) = started(&spec.program)?;
    let socket = launcher.as_ref().and_then(|_| Some((SOCKET.to_string(), Some(env::var(SOCKET).ok()?))));
    let around = Fence {
        program,
        args: spec.args,
        cwd: spec.cwd.clone().into(),
        project: projects::of(db, thread)?.map(|project| project.path.into()),
        is_ours: thread.is_private(),
        home: home.into(),
        scratch,
        data: app.dir.clone(),
        boite: app.program.clone(),
        launcher,
    };
    let Fenced { program, args, env } = match fence(&around) {
        Ok(fenced) => fenced,
        Err(why) => refuse!("{why}"),
    };
    let kept = KEPT.iter().filter_map(|name| Some((name.to_string(), Some(env::var(name).ok()?))));
    let env: Env = kept.chain(socket).chain(spec.env).chain(env).collect();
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
    // It put the fence up, or could have, and names the file that it did not find.
    let names_a_file = ["could not open file", "failed to execute"].iter().any(|how| complaint.contains(how));
    if complaint.starts_with("setpriv:") && !names_a_file {
        return "dsh needs a kernel and setpriv with Landlock support";
    }
    complaint
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_system_with_a_box_for_dsh_has_its_shim_first() {
        let root = env::temp_dir().join(format!("boite-started-{}", std::process::id()));
        let at = |inside: &str| root.join(inside);
        for folder in ["shims", "programs"] {
            fs::create_dir_all(at(folder)).unwrap();
        }
        let (shim, own) = (at("shims/dsh"), at("programs/dsh"));
        fs::write(at("shim"), "").unwrap();
        fs::write(&own, "").unwrap();
        std::os::unix::fs::symlink(at("shim"), &shim).unwrap();
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let told = |program: &Path, places: &[&Path]| {
            let places: Vec<_> = places.iter().map(|place| place.to_path_buf()).collect();
            behind(&text(program), &places, &at("shim")).ok()
        };
        assert_eq!(told(&shim, &[&shim, &own]), Some((text(&own), true)));
        assert_eq!(told(&shim, &[&shim]), None, "nothing is behind it");
        let node = Path::new("/usr/bin/node");
        assert_eq!(told(node, &[&shim]), Some((text(node), true)), "a package that PATH does not have");
        // An older image, another system, or somebody who put their own before it.
        let kept = Some((text(&own), false));
        assert_eq!([told(&own, &[&own]), told(&own, &[]), told(&own, &[&own, &shim])], [&kept; 3].map(Clone::clone));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_fence_that_cannot_go_up_says_what_it_lacks() {
        let lacks = "dsh needs a kernel and setpriv with Landlock support";
        for said in ["setpriv: landlock_create_ruleset failed", "setpriv: unrecognized option '--landlock-access'"] {
            assert_eq!(explain(said), lacks);
        }
        let others = [
            "setpriv: could not open file for landlock: /gone: No such file or directory",
            "setpriv: failed to execute /gone/dsh: No such file or directory",
            "error: os agent exec: no thread for this folder; next: os thread list",
        ];
        for said in others {
            assert_eq!(explain(said), said);
        }
    }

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
        assert_eq!(beside(&program, "@deepseek-ai/dsh-hooks-codex"), host::real(&module).ok());
        for other in ["@deepseek-ai/dsh-hooks-claude-code", "@deepseek-ai/dsh-hooks-none"] {
            assert_eq!(beside(&program, other), None, "{other}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
