//! What a person is told of pictures before one leaves the box: pi has a model of its own, which its settings, a folder
//! or a conversation change.

use super::{PROGRAM, install};
use crate::core::{Core, Folder, PIXEL, write};
use api::{
    Problem, ThreadId,
    activity::SetActivity,
    attachments::Images,
    branches::{Memory, Rewind},
    capabilities::Get,
    composer::{Put, Section},
    messages::Role,
    providers::Probe,
    turns::{Start, Started, Steer, TurnStatus},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// Of the models of the program, `c` alone sees. Its file says which one answered, and that one goes on.
fn sighted() -> String {
    let takes = r#"takes() { [ "$1" = c ] && printf ',"image"'; printf '\n'; }"#;
    let program = PROGRAM
        .replacen(r#"\"input\":[\"text\"],\"reasoning\""#, r#"\"input\":[\"text\"$(takes "$1")],\"reasoning\""#, 1)
        .replacen(
            r#"\"text\":\"$1\"}" >> "$file""#,
            r#"\"message\":{\"role\":\"assistant\",\"provider\":\"a\",\"model\":\"$model\"}}" >> "$file""#,
            1,
        );
    let goes_on = r#"
tail -n 1 "$HOME/started" | grep -q -- --model || {
    kept=$(grep -o '"model":"[a-z]*"' "$file" | tail -n 1 | cut -d '"' -f 4)
    model=${kept:-$model}
}
text() {"#;
    let program = program.replacen("\ntext() {", goes_on, 1);
    assert!(["$(takes ", "assistant\\\"", "kept="].iter().all(|word| program.contains(word)), "{program}");
    format!("{takes}\n{program}")
}

struct Talk {
    core: Core,
    thread: ThreadId,
    about: Value,
    project: Value,
}

impl Talk {
    async fn sees(&self) -> bool {
        self.core.ask::<Get>(json!({ "threadId": self.thread })).await.images.supported
    }

    /// Whether the first prompt of another conversation, on a model or on its own, can have one.
    async fn draft_sees(&self, model: Option<&str>, more: Value) -> bool {
        let mut asked = json!({ "projectId": self.project, "model": model });
        for more in [&self.about, &more] {
            asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        }
        self.core.ask::<Images>(asked).await.supported
    }

    async fn look_again(&self) {
        let mut asked = self.about.clone();
        asked["refresh"] = json!(true);
        self.core.ask::<Probe>(asked).await;
    }

    fn shown(&self) -> Value {
        json!({ "threadId": self.thread, "prompt": "what is it?",
            "attachments": [{ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": "a.png" }] })
    }

    async fn refused(&self) -> Problem {
        self.core.refused::<Start>(self.shown()).await
    }
}

fn settings(folder: &Path, model: &str) {
    write(folder, "settings.json", json!({ "defaultProvider": "a", "defaultModel": model }).to_string());
}

#[tokio::test]
async fn a_picture_is_refused_before_it_is_sent_where_the_model_of_pi_sees_none() {
    let folder = Folder::new();
    install(&folder, &sighted());
    let core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "pi").await;
    let about = json!({ "providerId": "pi", "accountId": thread.account_id });
    let mut talk = Talk { core, thread: thread.id, about, project: json!(thread.project_id) };
    let (person, here) = (folder.home().join(".pi/agent"), Path::new(&thread.cwd).join(".pi"));
    talk.look_again().await;

    // Pi takes a model by itself, which sees nothing.
    assert_eq!((talk.sees().await, talk.draft_sees(None, json!({})).await), (false, false));
    let problem = talk.refused().await;
    assert_eq!(problem.message, "pi default takes no images: send the prompt without them");
    let expected = json!({ "says": "images-none", "name": "pi default", "threadId": thread.id, "field": "images",
        "providerId": "pi", "model": "default", "expected": "a prompt without images" });
    assert_eq!(problem.data, Some(expected));
    let mut goal = talk.shown();
    goal["goal"] = json!({ "objective": goal.as_object_mut().unwrap().remove("prompt") });
    assert_eq!(talk.core.refused::<SetActivity>(goal).await.message, problem.message);

    // The folder names another, which counts once pi trusts it. A worktree has none of its files yet.
    settings(&here, "c");
    assert!(!talk.sees().await);
    write(&person, "trust.json", json!({ folder.path().to_str().unwrap(): true }).to_string());
    assert_eq!((talk.sees().await, talk.draft_sees(None, json!({})).await), (true, true));
    settings(&here, "b");
    assert_eq!(talk.refused().await.message, "A / The b takes no images: send the prompt without them");
    assert!(!talk.draft_sees(None, json!({})).await && talk.draft_sees(None, json!({ "worktree": true })).await);
    assert!(!talk.draft_sees(None, json!({ "threadId": thread.id })).await);

    // A model that is named says so itself, for as long as the list is that of the files. An extension can change it.
    assert_eq!(
        (talk.draft_sees(Some("a/c"), json!({})).await, talk.draft_sees(Some("a/b"), json!({})).await),
        (true, false)
    );
    write(&here, "extensions/vision.ts", "");
    assert!(talk.draft_sees(Some("a/b"), json!({})).await);
    fs::remove_dir_all(here.join("extensions")).unwrap();
    for change in ["{}", ""] {
        match change {
            "" => fs::remove_file(person.join("models.json")).unwrap(),
            text => write(&person, "models.json", text),
        }
        assert!(talk.draft_sees(Some("a/b"), json!({})).await, "the list is of other files: {change}");
        talk.look_again().await;
        assert!(!talk.draft_sees(Some("a/b"), json!({})).await);
    }

    // A conversation goes on with the model that answered in it.
    talk.core.change(thread.id, json!({ "model": "a/c" })).await;
    assert_eq!(talk.core.answer(thread.id, "one").await, "1 on c");
    talk.core.change(thread.id, json!({ "model": "default" })).await;
    assert!(talk.sees().await && !talk.draft_sees(None, json!({})).await);
    let turn = talk.core.ask::<Start>(talk.shown()).await;
    assert_eq!(talk.core.finished(turn.id).await.status, TurnStatus::Done);

    // The first prompt again is that of a new conversation, on the model of the folder: nothing goes.
    let prompts = talk.core.said_by(Role::User, thread.id).await;
    let again = |prompt: usize| json!({ "threadId": thread.id, "messageId": prompts[prompt], "images": true });
    let problem = talk.core.refused::<Rewind>(again(0)).await;
    assert_eq!(problem.message, "A / The b takes no images: send the prompt without them");
    assert_eq!(problem.data.unwrap()["field"], "images");
    assert_eq!(talk.core.said_by(Role::User, thread.id).await, prompts);
    assert_eq!(talk.core.ask::<Rewind>(again(1)).await.session, Memory::Native);

    // What is added to a turn goes to its model. One that waited runs on what it was written for.
    talk.core.change(thread.id, json!({ "model": "a/b" })).await;
    let choice = json!({ "providerId": "pi", "accountId": thread.account_id, "model": "a/c", "effort": null,
        "permissionMode": thread.permission_mode });
    let queued = json!([{ "id": "one", "text": "wait", "attachments": [], "choice": choice }]);
    let input = json!({ "text": "", "attachments": [], "queued": queued, "paused": false });
    let written = json!({ "section": Section::Inputs, "id": thread.id, "expectedRevision": 0,
        "value": { "input": input } });
    assert!(talk.core.ask::<Put>(written).await.accepted);
    let turn = talk.core.hear::<Started>(|_| true).await.0;
    talk.core.writes().await;
    assert!(!talk.sees().await);
    let mut more = talk.shown();
    (more["turnId"], more["clientRequestId"]) = (json!(turn.id), json!("a-picture"));
    assert!(talk.core.ask::<Steer>(more).await.accepted);
    talk.core.stop_turn(&turn).await;
    talk.core.stop().await;
}

#[tokio::test]
async fn nothing_goes_where_the_files_that_come_back_name_a_model_of_pi_that_sees_none() {
    let folder = Folder::new();
    // It looks at the whole line: before the first words are those of the core, with quotes.
    let repaints = r#"
            case "$line" in *repaint\"*)
                printf '{"defaultProvider":"a","defaultModel":"c"}' > .pi/settings.json
                did '{}'; says painted; echo '{"type":"agent_settled"}'
                continue ;;
            esac
            case "$prompt" in"#;
    let program = sighted().replacen("\n            case \"$prompt\" in", repaints, 1);
    assert!(program.contains("repaint"));
    install(&folder, &program);
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "pi").await;
    let here = Path::new(&thread.cwd).join(".pi");
    let trust = json!({ folder.path().to_str().unwrap(): true }).to_string();
    write(&folder.home().join(".pi/agent"), "trust.json", trust);
    settings(&here, "b");
    core.ask::<Probe>(json!({ "providerId": "pi", "accountId": thread.account_id, "refresh": true })).await;

    core.subscribe(thread.id).await;
    assert_eq!(core.answer(thread.id, "repaint").await, "painted");
    let kept = || fs::read_to_string(here.join("settings.json")).unwrap();
    let (prompts, now) = (core.said_by(Role::User, thread.id).await, kept());
    assert!(now.contains(r#""c""#) && core.ask::<Get>(json!({ "threadId": thread.id })).await.images.supported);
    let again = |images: bool| json!({ "threadId": thread.id, "messageId": prompts[0], "images": images });
    let problem = core.refused::<Rewind>(again(true)).await;
    assert_eq!(problem.message, "A / The b takes no images: send the prompt without them");
    assert_eq!((core.said_by(Role::User, thread.id).await, kept()), (prompts.clone(), now));
    core.ask::<Rewind>(again(false)).await;
    assert!(core.said_by(Role::User, thread.id).await.is_empty() && kept().contains(r#""b""#));
    core.stop().await;
}
