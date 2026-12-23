//! What is read of files and of what the person configured.

use super::{
    super::{content::documents, limit::spent},
    *,
};

#[test]
fn a_call_gives_its_text_its_images_and_what_it_changed() {
    let content = json!([{ "type": "text", "text": "written" }, { "type": "file", "uri": "data:image/png;base64,YQ==" },
        { "type": "file", "uri": "file:///elsewhere" }]);
    let patch = "--- file.txt\n+++ file.txt\n@@ -1 +1 @@\n-before\n+after\n";
    let change = |file: &str, status: &str, patch: &str| json!({ "file": file, "status": status, "patch": patch });
    let gone = "--- gone.txt\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-one\n-two\n\\ No newline at end of file\n";
    let files = json!([
        change("file.txt", "modified", patch),
        change("large.txt", "modified", patch),
        change("gone.txt", "deleted", gone),
        change("file.txt", "added", "@@ -0,0 +1 @@\n+after\n"),
        change("file.txt", "modified", "@@ -1 +1 @@\n-before\n+another\n")
    ]);
    let told = documents(&content, &json!({ "files": files }), "/work", file);
    let diff = |name: &str, old: &str, new: &str| {
        let path = Path::new("/work").join(name);
        json!({ "type": "diff", "path": path.to_string_lossy(), "oldText": old, "newText": new })
    };
    assert_eq!(
        told,
        [
            json!({ "type": "content", "content": { "type": "text", "text": "written" } }),
            json!({ "type": "content", "content": { "type": "image", "mimeType": "image/png", "data": "YQ==" } }),
            diff("file.txt", "before\n", "after\n"),
            diff("gone.txt", "one\ntwo", ""),
            diff("file.txt", "", "after\n"),
        ],
        "one that is too large or does not fit its patch is left out"
    );
}

#[test]
fn a_patch_is_taken_back_wherever_it_is() {
    let read = |_: &Path, _: usize| Some("a\nB\nc\nd\ne\nf\ng\nh\nI\nj".to_string());
    let patch = "Index: x\n--- x\n+++ x\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n@@ -7,4 +7,4 @@\n g\n h\n-i\n-j\n+I\n+j\n\\ No newline at end of file\n";
    let files = json!({ "files": [{ "file": "x", "status": "modified", "patch": patch }] });
    let told = documents(&Value::Null, &files, "/work", read);
    assert_eq!(told[0]["oldText"], "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n");
}

#[test]
fn the_configuration_of_the_person_stays() {
    let own = r#"{ // mine
        "mcp": { "servers": { "own": { "url": "http://x//y" } } }, /* two
        lines */ "compaction": { "auto": true, }, "model": "a,}", }"#;
    let servers = config::servers(&json!([{ "name": "docs", "url": "http://z", "headers": [] }]));
    let told = Start { servers, buffer: Some(7) }.config(Some(own)).unwrap();
    let told: Value = serde_json::from_str(&told).unwrap();
    assert_eq!(told["mcp"]["servers"]["own"]["url"], "http://x//y");
    assert_eq!(told["mcp"]["servers"]["docs"]["url"], "http://z");
    assert_eq!((&told["compaction"], &told["model"]), (&json!({ "auto": true, "buffer": 7 }), &json!("a,}")));
    assert_eq!(Start::default().config(Some("no object")), None);
    let mut config = config::read(None).unwrap();
    config::compacts_beside(&mut config, false);
    assert_eq!(Value::Object(config), json!({ "experimental": { "background_compaction": false } }));
}

#[test]
fn a_quota_says_when_it_is_back() {
    let limited = |message: &str| spent(&json!({ "message": message, "status": 429 }));
    let within = |millis: i64| Some(json!({ "resetsIn": millis }));
    assert_eq!(limited("Usage limit exceeded. Try again in 2 hours, 15 minutes and 1 second."), within(8_101_000));
    assert_eq!(limited("usage limit reached"), Some(json!({ "resetsIn": null })));
    let at = limited("This client's share is used up until 2026-12-23T16:00:00Z.");
    assert_eq!(at, Some(json!({ "resetsAt": 1_798_041_600_000_i64 })));
    assert_eq!(limited("Too many requests"), None);
    let down = json!({ "message": "all accounts for this provider are unavailable", "status": 503 });
    assert_eq!(spent(&down), None);
    let after = json!({ "message": "usage limit reached", "retryAfterMs": 5000 });
    assert_eq!(spent(&after), within(5000));
}
