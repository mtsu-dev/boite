//! What a prompt brings with it.

use super::*;
use crate::Attachment;

#[test]
fn a_sound_is_heard_and_opened() {
    let mut talk = Talk::open(Session::default());
    let file = |name: &str, sent_as: Option<&str>| Attachment::File {
        mime_type: "audio/wav".into(),
        path: format!("/files/{name}"),
        name: Some(name.into()),
        bytes: 3,
        sent_as: sent_as.map(String::from),
    };
    let attachments = vec![file("note.wav", Some("audio")), file("old.aiff", None)];
    let (_, asked) = talk.tell(Command::Prompt(Prompt { text: "Listen".into(), attachments, added: None }));
    let input = &asked[0]["params"]["input"];
    let told = input[0]["text"].as_str().unwrap();
    assert!(
        told.starts_with("Listen\n\nAttached files available on this machine.") && told.contains("`sentAs`"),
        "{told}"
    );
    let line = r#"{"name":"note.wav","path":"/files/note.wav","mimeType":"audio/wav","bytes":3,"sentAs":"audio"}"#;
    assert_eq!(told.lines().rev().nth(1), Some(line));
    assert!(told.ends_with(r#""mimeType":"audio/wav","bytes":3}"#), "{told}");
    assert_eq!(
        (&input[1], input.as_array().unwrap().len()),
        (&json!({ "type": "localAudio", "path": "/files/note.wav" }), 2)
    );
}
