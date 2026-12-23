//! How Muse is started, and what it may do. Part of that is a flag of its process, and the rest is said on the wire.

use crate::{Env, Launch, Session, TOKEN};
use api::threads::PermissionMode;
use serde_json::json;

/// Has what opens the servers of the person. Muse reads it where a setting names it.
const AUTHORIZATION: &str = "BOITE_MCP_AUTHORIZATION";

pub fn launch(session: &Session) -> Launch {
    let mut args = session.args.clone();
    args.extend(posture(session.permission_mode).1.iter().map(ToString::to_string));
    if session.private {
        args.push("--no-session-log".into());
    }
    let mut env = Env::new();
    // Older releases refuse any setting.
    if release(session) >= Some([1, 4, 13]) {
        // Its reminders are agents that each ask the model again at every step.
        args.extend(["-c", "run.reminder_roster={}"].map(String::from));
        for server in &session.servers {
            let headers = json!({ "Authorization": format!("${{{AUTHORIZATION}}}") });
            let entry = json!({ "transport": "streamable_http", "url": server.url, "headers": headers });
            args.extend(["-c".into(), format!("mcp_servers.{}={entry}", server.name)]);
            env = vec![(AUTHORIZATION.into(), Some(format!("Bearer {TOKEN}")))];
        }
    }
    Launch { program: session.program.clone(), args, env, ..Launch::default() }
}

/// What Muse does with what no rule of the person allows, and what it is started without.
pub fn posture(mode: PermissionMode) -> (&'static str, &'static [&'static str]) {
    match mode {
        PermissionMode::Default | PermissionMode::AcceptEdits => ("promptUnmatched", &[]),
        PermissionMode::Plan => ("denyUnmatched", &["--disable-write", "--disable-shell"]),
        PermissionMode::BypassPermissions | PermissionMode::Yolo | PermissionMode::DontAsk => {
            ("allowAll", &["--disable-sandbox"])
        }
    }
}

/// The release of its program: what it says, or else what its path has, in its own name or in that of its folder.
fn release(session: &Session) -> Option<[u32; 3]> {
    let numbers = |word: &str| word.split('.').map(|number| number.parse().ok()).collect::<Option<Vec<u32>>>();
    let path = session.program.rsplit(['/', '\\']).take(2);
    let mut words = session.release.as_deref().into_iter().chain(path).flat_map(|part| part.split(['-', ' ']));
    words.find_map(|word| numbers(word)?.try_into().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Server;

    fn session(program: &str, release: Option<&str>) -> Session {
        let servers = vec![Server { name: "mcp".into(), url: "http://127.0.0.1:1/mcp".into(), edition: 1 }];
        let (program, release) = (program.into(), release.map(Into::into));
        Session { program, release, servers, args: vec!["serve".into()], ..Session::default() }
    }

    #[test]
    fn a_release_is_what_its_program_says_or_what_its_path_has() {
        let cases = [
            ("/home/a/.local/bin/muse-bin-1.4.14-R7309.1", None, Some([1, 4, 14])),
            (r"C:\agents\muse\1.4.13-R6996.1\muse.exe", None, Some([1, 4, 13])),
            ("/opt/1.2.3/bin/muse", None, None),
            ("/usr/bin/muse", None, None),
            ("/usr/bin/muse", Some("muse 1.4.14"), Some([1, 4, 14])),
            ("/usr/bin/muse", Some("1.4.12-R6800.2"), Some([1, 4, 12])),
        ];
        for (program, said, expected) in cases {
            assert_eq!(release(&session(program, said)), expected, "{program} {said:?}");
        }
    }

    #[test]
    fn only_a_muse_that_takes_settings_has_the_servers_of_the_person() {
        for old in [None, Some("1.4.12")] {
            let launch = launch(&session("/usr/bin/muse", old));
            assert_eq!((launch.args, launch.env), (vec!["serve".to_string()], vec![]));
        }
        let launch = launch(&session("/usr/bin/muse", Some("1.4.13")));
        assert_eq!(launch.args[..4], ["serve", "-c", "run.reminder_roster={}", "-c"]);
        let entry = launch.args[4].strip_prefix("mcp_servers.mcp=").unwrap();
        let expected = json!({
            "transport": "streamable_http",
            "url": "http://127.0.0.1:1/mcp",
            "headers": { "Authorization": "${BOITE_MCP_AUTHORIZATION}" },
        });
        assert_eq!(serde_json::from_str::<serde_json::Value>(entry).unwrap(), expected);
        assert_eq!(launch.env, [(AUTHORIZATION.into(), Some(format!("Bearer {TOKEN}")))]);
    }
}
