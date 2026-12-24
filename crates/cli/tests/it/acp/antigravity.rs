//! The server of Antigravity unpacks itself each time it starts, and works in a folder of its own account. Its program
//! is a script.

use crate::core::{Core, Folder, install, script, soon, write};
use api::{
    accounts::{self, AccountStatus, Login, LoginState, Named},
    providers::Probed,
};
use std::fs;

/// Says where it unpacks and who it is spoken to by, and does so. A prompt has it leave a file there.
const SERVER: &str = r#"
printf '%s|%s|%s\n' "$TMPDIR" "$SSL_CERT_FILE" "$GEMINI_API_KEY" >> "$GEMINI_HOME/starts"
mkdir -p "$TMPDIR/_MEI/deep" && echo unpacked > "$TMPDIR/_MEI/deep/file"
say() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$1"; }
while read -r line; do
    printf '%s\n' "$line" >> "$GEMINI_HOME/heard"
    id=${line#*\"id\":}; id=${id%%[,\}]*}
    case "$line" in
        *'"initialize"'*) say "{\"protocolVersion\":1,\"agentCapabilities\":{},\"authMethods\":[{\"id\":\"$(cat "$GEMINI_HOME/way")\"}]}" ;;
        *'"authenticate"'*)
            [ -f "$GEMINI_HOME/broken" ] && { echo "no route to Google" >&2; exit 7; }
            echo '{"refresh_token":"r"}' > "$GEMINI_HOME/antigravity-acp/acp_token.json"
            say '{}' ;;
        *'"session/new"'*) say '{"sessionId":"s","models":{"availableModels":[{"modelId":"gemini-of-the-test"}]}}' ;;
        *'"session/prompt"'*) say '{"stopReason":"end_turn"}' ;;
    esac
done"#;

#[tokio::test]
async fn the_server_of_antigravity_unpacks_in_a_folder_that_goes_with_it() {
    let folder = Folder::new();
    script(&folder.data().join("agents/antigravity/releases/1.0.0/agy_acp_server.par"), SERVER);
    install(&folder.data(), "antigravity", &["agy_acp_server.par"]);
    let certificates = folder.path().join("trusted.crt").to_string_lossy().into_owned();
    write(folder.path(), "trusted.crt", "");
    // What the machine names already stays. Elsewhere than on Linux they are in no file.
    let own = if cfg!(target_os = "linux") { certificates.clone() } else { String::new() };
    let trusted = std::env::var("SSL_CERT_FILE").unwrap_or(own);
    let env = [("NIX_SSL_CERT_FILE", certificates), ("GEMINI_API_KEY", "the person's own".to_string())];
    let mut core = Core::start_with(&folder, env).await;
    let account = core.account("antigravity").await.expect("it has one that waits for its sign-in");
    let home = std::path::PathBuf::from(account.isolation_dir.unwrap());
    let of = || Named { account_id: account.id };
    // One that a crash of the machine left.
    write(&home, "tmp/run-old/file", "old");

    let mut fails = async |way: &str| {
        write(&home, "way", way);
        core.call::<accounts::SignIn>(of()).await;
        core.hear::<Login>(|login| login.state != LoginState::Running).await.output
    };
    assert_eq!(fails("api-key").await, "the agent offers no oauth-personal sign-in, only api-key");
    write(&home, "broken", "");
    let why = "the agent exited with code 7 before it authenticated: no route to Google";
    assert_eq!(fails("oauth-personal").await, why);
    fs::remove_file(home.join("broken")).unwrap();
    core.call::<accounts::SignIn>(of()).await;
    core.hear::<accounts::Updated>(|event| event.0.status == AccountStatus::Ok).await;
    core.hear::<Login>(|login| login.state == LoginState::Done).await;
    let offered = core.hear::<Probed>(|told| told.sign_in == Some(true)).await.models.read().unwrap();
    assert!(offered.iter().any(|model| model.id == "gemini-of-the-test"), "{offered:?}");
    let starts = fs::read_to_string(home.join("starts")).unwrap();
    assert_eq!(starts.lines().count(), 3, "the one that signed in says them, and no other has to unpack: {starts}");

    let thread = core.thread_with(&folder, "antigravity").await.id;
    core.turn(thread, "hello").await;
    let starts = fs::read_to_string(home.join("starts")).unwrap();
    let starts: Vec<Vec<_>> = starts.lines().map(|line| line.split('|').collect()).collect();
    assert!(starts.len() >= 4, "three sign-ins and a prompt: {starts:?}");
    let unpacks = home.join("tmp/run-").to_string_lossy().into_owned();
    for start in &starts {
        assert!(start[0].starts_with(&unpacks), "{start:?}");
        assert_eq!(start[1..], [&*trusted, ""], "the key of the person stays theirs");
    }
    soon("nothing is left of what was unpacked", async || fs::read_dir(home.join("tmp")).unwrap().next().is_none())
        .await;
    let heard = fs::read_to_string(home.join("heard")).unwrap();
    assert!(heard.lines().filter(|line| line.contains("clientInfo")).all(|line| line.contains(r#""name":"zed""#)));
    core.stop().await;
}
