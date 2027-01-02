//! dsh on a BoiteOS that has a box for it: its shim stands first on `PATH`, and a small `os` of ours is the launcher.

use super::{PROGRAM, Set, is_fenced, why};
use crate::{core::Core, stage::Say};
use api::{threads::Thread, turns::TurnStatus};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

/// It comes with the system, and it is by its place that a core knows it.
const SHIM: &str = "/usr/lib/boiteos/agents/shim";
/// What it does is in the file `lands`: it refuses, it runs the line on the machine, or in a box. That one passes on a
/// few variables only, names the account and the folder itself, and lacks a program that the machine has.
const OS: &str = r#"#!/bin/sh
at=${0%/*}
printf '%s\n' "$@" > "$at/launched"
env > "$at/given"
[ "$1 $2 $3 $5 $7" = "agent exec --home --scratch --" ] || { echo "error: os agent exec: usage" >&2; exit 125; }
home=$4 scratch=$6
shift 7
case $(cat "$at/lands") in
    nowhere) echo "error: os agent exec: no room for a thread; next: os sitrep" >&2; exit 125 ;;
    machine) exec "$@" ;;
esac
rm "$at/tools/cargo"
for name in $(env | sed -n 's/^\([A-Za-z_]*\)=.*/\1/p'); do
    case $name in BOITE_* | DSH_* | OPENSSL_CONF | PATH) ;; *) unset "$name" ;; esac
done
export HOME="$home" TMPDIR="$scratch" BOITEOS_THREAD=mine
exec "$@"
"#;

fn program(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, PermissionsExt::from_mode(0o755)).unwrap();
}

/// A conversation with dsh, and the folder of its launcher. Nothing where no BoiteOS has its shim.
async fn open(lands: &str) -> Option<(Set, Core, Thread, PathBuf)> {
    if !Path::new(SHIM).exists() {
        eprintln!("skipped: this machine is no BoiteOS");
        return None;
    }
    if !is_fenced() {
        return None;
    }
    let mut set = Set::open([vec![Say::Text("From the model.")]]).await;
    let folder = set.folder.path().to_path_buf();
    let at = folder.join("system");
    program(&at.join("os"), OS);
    program(&at.join("tools/cargo"), "#!/bin/sh\n");
    program(&folder.join("programs/dsh"), &format!("#!/bin/sh\n{PROGRAM}\n"));
    fs::write(at.join("lands"), lands).unwrap();
    symlink(SHIM, folder.join("bin/dsh")).unwrap();
    // Its own `bin` stays the first, and is there once: what a shim starts comes after the last folder that has it.
    let (bin, machine) = set.folder.programs().split_once(':').map(|(bin, rest)| (bin.into(), rest.into())).unwrap();
    let path: [String; 4] =
        [bin, at.join("tools").display().to_string(), folder.join("programs").display().to_string(), machine];
    set.env.push(("PATH", path.join(":")));
    set.env.push(("BOITEOS_OS", at.join("os").to_string_lossy().into_owned()));
    fs::write(folder.join("project/here"), "mine").unwrap();
    let (core, thread) = set.begin().await;
    fs::write(set.folder.data().join("secret"), "of the others").unwrap();
    Some((set, core, thread, at))
}

#[tokio::test]
async fn dsh_works_in_the_box_of_its_conversation_behind_its_own_fence() {
    let Some((set, mut core, thread, at)) = open("box").await else { return };
    let home = set.home(&core).await;
    assert_eq!(core.answer(thread.id, "do-look").await, "secret: denied. project: mine. boite: 1");
    assert_eq!(core.answer(thread.id, "do-ask").await, "From the model.");
    let launched = fs::read_to_string(at.join("launched")).unwrap();
    let scratch = set.folder.data().join("dsh").join(thread.id.to_string());
    let expected = format!("agent\nexec\n--home\n{home}\n--scratch\n{}\n--\n", scratch.display());
    assert!(launched.starts_with(&expected), "{launched}");
    let own = set.folder.path().join("programs/dsh");
    assert!(launched.contains(&format!("\n--\n{}\n--profile\nsdk\n", own.display())), "not the shim: {launched}");
    assert!(!at.join("tools/cargo").exists(), "the box lacks one that a rule names: {launched}");
    assert!(launched.contains("tools/cargo"), "{launched}");
    let env = fs::read_to_string(Path::new(&home).join("env")).unwrap();
    assert!(env.contains("BOITEOS_THREAD=mine") && !env.contains("a key of the person"), "{env}");
    core.stop().await;
}

/// As in a project whose agents the owner keeps out of the boxes: the launcher runs the same line there.
#[tokio::test]
async fn dsh_keeps_its_fence_where_the_launcher_leaves_it_on_the_machine() {
    let Some((set, mut core, thread, at)) = open("machine").await else { return };
    assert_eq!(core.answer(thread.id, "do-look").await, "secret: denied. project: mine. boite: 1");
    let env = fs::read_to_string(Path::new(&set.home(&core).await).join("env")).unwrap();
    assert!(!env.contains("BOITEOS_THREAD") && !env.contains("a key of the person"), "{env}");
    let given = fs::read_to_string(at.join("given")).unwrap();
    assert!(!given.contains("a key of the person"), "{given}");
    core.stop().await;
}

#[tokio::test]
async fn dsh_does_not_start_where_its_box_is_refused() {
    let Some((set, mut core, thread, _)) = open("nowhere").await else { return };
    let turn = core.turn(thread.id, "do-look").await;
    assert_eq!(turn.status, TurnStatus::Error);
    assert!(why(&turn).contains("no room for a thread; next: os sitrep"), "{turn:?}");
    assert!(!Path::new(&set.home(&core).await).join("started").exists(), "it ran on the machine");
    core.stop().await;
}
