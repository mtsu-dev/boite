use super::*;

fn good() -> Value {
    let artifact = |name: &str| json!({ "url": format!("https://example.com/{name}"), "sha256": "a".repeat(64) });
    json!({
        "schema": 1, "id": "seat-pool", "name": "Seat pool", "version": "1.4.0",
        "description": "Switches OpenCode logins.", "homepage": "https://example.com/seat-pool",
        "executable": "seat-pool",
        "artifacts": { "win32-x64": artifact("seat.exe"), "linux-x64": artifact("seat") },
        "provides": { "accountPools": { "providers": ["opencode"] } },
    })
}

/// One of schema 2 that has no program.
fn plain(provides: &Value) -> Value {
    json!({
        "schema": 2, "id": "hello", "name": "Hello", "version": "1.0.0", "description": "Greets.",
        "homepage": "https://example.com/hello", "provides": provides,
    })
}

/// `raw` with `value` at `path`, which leads through objects.
fn with(mut raw: Value, path: &str, value: Value) -> Value {
    *path.split('/').fold(&mut raw, |place, name| &mut place[name]) = value;
    raw
}

fn refused(raw: &Value) -> Rejected {
    Place::repository().manifest(raw).err().unwrap_or_else(|| panic!("it was taken: {raw}"))
}

#[test]
fn a_manifest_is_taken_as_it_is() {
    let read = |raw: &Value| Place::repository().manifest(raw).unwrap_or_else(|why| panic!("{}", why.message));
    assert_eq!(json!(read(&good())), good());
    let app = with(good(), "provides", json!({ "desktopApp": {}, "accountPools": { "providers": ["pi"] } }));
    assert_eq!(json!(read(&app).provides), app["provides"]);
    let hello = plain(&json!({ "prompt": "Greet.", "skills": [{ "name": "hi", "description": "d", "body": "b" }] }));
    assert_eq!(json!(read(&hello))["provides"], hello["provides"]);
}

#[test]
fn what_it_cannot_use_is_named() {
    let artifact = |url: &str, sum: &str| json!({ "url": url, "sha256": sum });
    let (sum, url) = ("a".repeat(64), "https://example.com/a");
    let mut run = artifact(url, &sum);
    run["run"] = json!("sh");
    for (path, value, field, expected) in [
        ("scripts", json!({ "postinstall": "curl" }), "scripts", "one of schema, id, name"),
        ("schema", json!(3), "schema", "1 or 2"),
        ("id", json!("../escape"), "id", "lowercase letters"),
        ("id", json!("Seat"), "id", "lowercase letters"),
        ("name", json!(" "), "name", "a string of 1 to 60"),
        ("name", json!("Seat\npool"), "name", "no control characters"),
        ("version", json!("latest"), "version", "a version such as 1.2.0"),
        ("description", json!("x".repeat(301)), "description", "a string of 1 to 300"),
        ("homepage", json!("http://example.com"), "homepage", "an https URL"),
        ("executable", json!("../bin/sh"), "executable", "a file name"),
        ("executable", json!("seat.exe"), "executable", "no extension"),
        ("artifacts", json!({}), "artifacts", "at least one of win32-x64"),
        ("artifacts/freebsd-x64", artifact(url, &sum), "artifacts.freebsd-x64", "one of win32-x64"),
        ("artifacts/linux-x64", artifact("http://a.test/a", &sum), "artifacts.linux-x64.url", "an https URL"),
        ("artifacts/linux-x64", artifact("https://u:p@a.test/a", &sum), "artifacts.linux-x64.url", "no credentials"),
        ("artifacts/linux-x64", artifact(url, &"A".repeat(64)), "artifacts.linux-x64.sha256", "64 lowercase hex"),
        ("artifacts/linux-x64", run, "artifacts.linux-x64.run", "one of url, sha256"),
        ("provides", json!({}), "provides", "at least one of accountPools"),
        ("provides", json!({ "hooks": {} }), "provides.hooks", "one of accountPools"),
        ("provides/accountPools/providers", json!([]), "provides.accountPools.providers", "a non-empty array"),
        ("provides/accountPools/providers", json!(["pi", "echo"]), "provides.accountPools.providers[1]", "among "),
        ("provides/accountPools/providers", json!(["pi", "pi"]), "provides.accountPools.providers[1]", "distinct"),
        ("provides", json!({ "desktopApp": true }), "provides.desktopApp", "an empty object"),
        ("provides", json!({ "desktopApp": { "args": [] } }), "provides.desktopApp.args", "desktopApp takes no fields"),
    ] {
        let why = refused(&with(good(), path, value));
        assert_eq!((&*why.file, &*why.field), (FILE, field), "{}", why.message);
        assert!(why.expected.contains(expected), "{}", why.message);
        assert!(why.message.starts_with(&format!("{FILE}: {field} must be ")), "{}", why.message);
    }
    assert_eq!(refused(&json!([good()])).field, "(root)");
    let inside = Place { file: "installed.json", within: "manifest.", is_dev: false };
    assert_eq!(inside.manifest(&with(good(), "schema", json!(0))).unwrap_err().field, "manifest.schema");
}

#[test]
fn so_is_what_it_cannot_use_in_the_second_schema() {
    let command = |name: &str| json!({ "commands": [{ "name": name, "description": "x" }] });
    let skills = json!({ "skills": [{ "name": "hi", "description": "d", "body": "b" }] });
    let script = |provides: &Value| {
        let artifact = json!({ "url": "https://example.com/a.js", "sha256": "a".repeat(64) });
        let raw = with(plain(provides), "runtime", json!("bun"));
        with(with(raw, "executable", json!("hello")), "artifacts", json!({ "any": artifact }))
    };
    assert!(Place::repository().manifest(&script(&command("hello-tell"))).is_ok());
    for (raw, field) in [
        (script(&command("browser")), "provides.commands[0].name"),
        (script(&command("Hello")), "provides.commands[0].name"),
        (with(script(&command("hello-tell")), "permissions", json!(["everything"])), "permissions[0]"),
        (with(script(&command("hello-tell")), "runtime", Value::Null), "runtime"),
        (with(script(&command("hello-tell")), "schema", json!(1)), "runtime"),
        (plain(&json!({ "prompt": "x".repeat(1001) })), "provides.prompt"),
        (with(plain(&skills), "executable", json!("hello")), "executable"),
    ] {
        assert_eq!(refused(&raw).field, field, "{raw}");
    }
}

#[test]
fn a_file_has_a_most() {
    let text = good().to_string();
    let padded = |bytes: usize| format!("{}{text}", " ".repeat(bytes));
    let read = |text: &str, is_dev| Place { is_dev, ..Place::repository() }.read(text).map_err(|why| why.message);
    assert!(read(&padded(1024), false).is_ok());
    assert!(
        read(&padded(LARGEST_FIRST), false).unwrap_err().contains("(file) must be at most 65536 bytes for schema 1")
    );
    assert!(read(&padded(LARGEST), true).unwrap_err().contains("(file) must be at most 262144 bytes"));
    assert!(read("{\"schema\":", false).unwrap_err().contains("(file) must be valid JSON"));
}
