//! What the program of a server is started with, and whether this machine has it.

use super::{check, session::Env};
use api::mcp::Values;
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// What a program finds of the variables of the core, which may hold keys that are none of its business.
const VARIABLES: [&str; 39] = [
    "ALL_PROXY",
    "APPDATA",
    "COMMONPROGRAMFILES",
    "COMSPEC",
    "HOME",
    "HOMEDRIVE",
    "HOMEPATH",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "LOCALAPPDATA",
    "NODE_EXTRA_CA_CERTS",
    "NO_PROXY",
    "NPM_CONFIG_REGISTRY",
    "PATH",
    "PATHEXT",
    "PIP_INDEX_URL",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TMP",
    "TMPDIR",
    "TZ",
    "USER",
    "USERPROFILE",
    "UV_INDEX_URL",
    "WINDIR",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
];

pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    /// `None` for one of the core's that it does not get.
    pub env: Env,
}

/// The command of a server, as this machine starts it in a folder. What is missing, if it cannot. A server that is not
/// started for an agent as the agent would do it finds next to nothing of the variables that are there.
pub fn launch(
    (command, args): (&str, &[String]),
    own: &[&Values],
    folder: &Path,
    agent: Option<&Env>,
) -> Result<Launch, String> {
    let is_kept = |name: &str| VARIABLES.contains(&&*name.to_uppercase());
    let hidden = env::vars_os().filter_map(|(name, _)| name.into_string().ok());
    let hidden = hidden.filter(|name| !is_kept(name)).map(|name| (name, None));
    let others = agent.map_or_else(|| hidden.collect::<Env>(), Env::clone);
    let given = own.iter().copied().flatten().map(|(name, value)| (name.clone(), Some(value.clone())));
    let (program, args) = locate(command, args, own, folder)?;
    Ok(Launch { program: program.to_string_lossy().into(), args, env: others.into_iter().chain(given).collect() })
}

/// Whether the command of a server can be started here.
pub fn is_there(command: &str, own: &[&Values]) -> bool {
    locate(command, &[], own, Path::new("")).is_ok()
}

fn locate(command: &str, args: &[String], own: &[&Values], folder: &Path) -> Result<(PathBuf, Vec<String>), String> {
    let missing = || format!("{command} is not installed on this machine");
    let is_scheme =
        |name: &str| name.starts_with(|c: char| c.is_ascii_alphabetic()) && !name.contains(['/', '\\', ' ']);
    if command.split_once("://").is_some_and(|(name, _)| is_scheme(name)) {
        return Err(format!("{command} is an address, not a command"));
    }
    let path = own.iter().rev().copied().flatten().find(|(name, _)| check::variable(name) == "PATH");
    let path = path.map(|(_, value)| OsString::from(value)).or_else(|| env::var_os("PATH")).unwrap_or_default();
    if cfg!(windows) && ["npx", "npx.cmd"].contains(&&*command.to_lowercase()) {
        // Its launcher is a script of the shell, which would read the arguments again.
        let (node, npx) = (host::locate_on("node.exe", &path), host::locate_on("npx.cmd", &path));
        let script = |beside: &PathBuf| Some(beside.parent()?.join("node_modules/npm/bin/npx-cli.js"));
        let script = npx.iter().chain(&node).filter_map(script).find(|script| script.is_file());
        let (Some(node), Some(script)) = (node, script) else {
            return Err("npx requires Node.js and npm on PATH".into());
        };
        return Ok((node, [script.to_string_lossy().into()].into_iter().chain(args.iter().cloned()).collect()));
    }
    let at = Path::new(command);
    // To Windows a path from the root of its disk is not absolute. It leads to the same place from every folder.
    let program = if at.has_root() {
        at.exists().then(|| at.to_path_buf())
    } else if at.components().count() > 1 || command.starts_with('.') {
        // It depends on the folder it starts in.
        Some(folder.join(at))
    } else {
        host::locate_on(command, &path)
    };
    Ok((program.ok_or_else(missing)?, args.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_looked_for_where_the_server_would_find_it() {
        let folder = env::temp_dir().join(format!("boite-launch-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = std::fs::copy(env::current_exe().unwrap(), folder.join("only-here.exe")).map(|_| "only-here.exe");
        let own = Values::from([("PATH".into(), folder.to_string_lossy().into())]);
        let here = env::current_exe().unwrap().to_string_lossy().to_string();
        let cases = [
            (program.unwrap(), Some(&own), true),
            ("only-here.exe", None, false),
            ("no-such-program", None, false),
            ("https://a.test/mcp", None, false),
            ("tools/server", None, true),
            (&here, None, true),
            ("/no/such/program", None, false),
        ];
        for (command, own, expected) in cases {
            assert_eq!(is_there(command, &own.into_iter().collect::<Vec<_>>()), expected, "{command}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
