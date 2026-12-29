//! The pages that the tests browse.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    time::Duration,
};

const FORM: &str = r#"<!doctype html><title>Form</title>
<h1>Sign up</h1>
<label>Name <input id="name"></label>
<label><input type="checkbox" id="news"> News</label>
<select id="size" aria-label="Size"><option>Small</option><option value="l">Large</option></select>
<button id="save">Save</button>
<a href="/second">Second page</a>
<div style="height: 3000px"></div><button id="low" onclick="document.title = 'Low'">Far below</button>
<p id="said"></p>
<script>
  console.warn('hello', { from: 'the page' });
  save.onclick = async () => {
    const asked = await fetch('/save', { method: 'POST', body: JSON.stringify({ name: document.getElementById('name').value, news: news.checked, size: size.value }) });
    said.textContent = 'Saved ' + (await asked.json()).name;
  };
</script>"#;

/// Its button is the whole left half, its fields are on the right.
const LIVE: &str = r#"<!doctype html><title>Live</title><style>body { margin: 0 } * { position: fixed; left: 50%; width: 40%; height: 20% }</style>
<body style="position: static; width: auto; height: auto"><button style="left: 0; width: 50%; height: 100%" onclick="this.style.background = 'red'; document.title = 'Clicked'">Click</button>
<input style="top: 0"><select style="top: 40%"><option>One<option>Two</select>"#;

/// A click takes it to another address of the same document a second later, and it looks the same all along.
const STILL: &str = r#"<!doctype html><title>Still</title><style>html, body { margin: 0; height: 100% }</style>
<body onclick="setTimeout(() => { history.pushState(0, ''); document.title += ' on' }, 1000)">Still</body>"#;

/// It holds a page of another site, which Chrome runs in a process of its own.
const AROUND: &str = r#"<!doctype html><title>Around</title>
<button onclick="window.open('/second')">Open a window</button>
<button onclick="document.title = 'Said ' + prompt('Who is it?')">Ask</button>
<button onclick="document.cookie = 'who=Ada'">Sign in</button>
<a href="/notes">Notes</a>
<a href="/client">Client</a>
<iframe id="inner" title="Inside"></iframe>
<script>inner.src = `http://localhost:${location.port}/inside`</script>"#;

const INSIDE: &str =
    r#"<label>Code <input oninput="said.textContent = 'Typed ' + this.value"></label><p id="said"></p>"#;

/// It holds a page of its own site, then one of another.
const FRAMED: &str = r#"<!doctype html><title>Framed</title><h1>Shop</h1>
<iframe src="/form" title="Own"></iframe><iframe id="inner" title="Other"></iframe>
<script>inner.src = `http://localhost:${location.port}/inside`</script>"#;

/// Its own script never lets go of it once somebody pressed its button.
const HANGS: &str = r#"<!doctype html><title>Hangs</title><h1>Still here</h1>
<button onclick="setTimeout(() => { for (;;) {} }, 200)">Begin</button>"#;

const NAPS: &str = r#"<!doctype html><title>Up</title><script>
  document.addEventListener('freeze', () => document.title = 'Asleep');
  document.addEventListener('resume', () => document.title = 'Awake');
</script>"#;

/// An OAuth client as Google gives it to download.
const CLIENT: &str = r#"{"web":{"client_id":"1234567890-abcdefgh12345678.apps.googleusercontent.com","client_secret":"GOCSPX-abcdefgh1234"}}"#;

/// It moves for a while each time somebody scrolls it, then rests.
const LONG: &str = r#"<!doctype html><title>Long</title><div style="height: 9000px"></div>
<p id="box" style="position: fixed; top: 0">Here</p>
<script>
  let end = 0;
  const step = now => { box.style.left = now % 500 + 'px'; if (now < end) requestAnimationFrame(step); };
  onwheel = () => { const rests = performance.now() > end; end = performance.now() + 600; if (rests) requestAnimationFrame(step); };
</script>"#;

/// A passkey of its own account, to make and to sign in with.
const DOOR: &str = r#"<!doctype html><title>Door</title>
<button onclick="ask('create', { ...asked, rp: { name: 'Shop' }, user: { id: Uint8Array.of(7), name: 'ada', displayName: 'Ada' }, pubKeyCredParams: [{ type: 'public-key', alg: -7 }] })">Register</button>
<button onclick="ask('get', asked)">Sign in</button><p id="said"></p>
<script>
  const asked = { challenge: new Uint8Array(32) };
  async function ask(what, publicKey) {
    said.textContent = 'asked';
    said.textContent = await navigator.credentials[what]({ publicKey }).then(({ id }) => id, ({ name }) => name);
  }
</script>"#;

pub const NOTES: &str = "#!/bin/sh\necho hello\n";

/// Green under a pane that lets it through, red in its corner.
const GLASS: &str = "<title>Glass</title><style>body{margin:0;background:#0f0}
    b{position:fixed;left:0;top:0;width:60px;height:60px;background:#f00}
    i{position:fixed;left:100px;top:100px;width:60px;height:60px;backdrop-filter:blur(2px)}</style><b></b><i></i>";

/// Serves the pages of a test, and gives their address.
pub fn serve() -> String {
    serve_at(TcpListener::bind("127.0.0.1:0").unwrap())
}

/// The same at a door that is open already.
pub fn serve_at(listener: TcpListener) -> String {
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });
    address
}

fn answer(mut stream: TcpStream) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let (mut length, mut cookies) = (0, String::new());
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().ok()?;
        }
        if let Some(value) = line.strip_prefix("Cookie:") {
            cookies = value.trim().into();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let (status, kind, body) = match first.split(' ').nth(1)? {
        "/form" => ("200 OK", "text/html", FORM.into()),
        "/live" => ("200 OK", "text/html", LIVE.into()),
        "/still" => ("200 OK", "text/html", STILL.into()),
        "/second" => ("200 OK", "text/html", b"<title>Second</title><h1>Second</h1>".to_vec()),
        "/bare" => ("200 OK", "text/html", b"<h1>Bare</h1>".to_vec()),
        "/slow" => {
            std::thread::sleep(Duration::from_millis(500));
            ("200 OK", "text/html", b"<title>Slow</title>".to_vec())
        }
        "/around" => ("200 OK", "text/html", AROUND.into()),
        "/framed" => ("200 OK", "text/html", FRAMED.into()),
        "/hangs" => ("200 OK", "text/html", HANGS.into()),
        "/inside" => ("200 OK", "text/html", INSIDE.into()),
        "/glass" => ("200 OK", "text/html", GLASS.into()),
        "/long" => ("200 OK", "text/html", LONG.into()),
        "/door" => ("200 OK", "text/html", DOOR.into()),
        "/naps" => ("200 OK", "text/html", NAPS.into()),
        "/notes" => ("200 OK", "text/plain\r\nContent-Disposition: attachment; filename=\"notes.txt\"", NOTES.into()),
        "/files" => {
            ("200 OK", "text/html", b"<title>Files</title><a href=/huge>Huge</a> <a href=/notes>Notes</a>".into())
        }
        "/huge" => ("200 OK", "application/zip\r\nContent-Disposition: attachment", b"PK".into()),
        "/client" => {
            let kind = "application/json\r\nContent-Disposition: attachment; filename=\"client.json\"";
            ("200 OK", kind, CLIENT.into())
        }
        // A file of which nothing more comes, for as long as somebody waits for it.
        "/endless" => {
            let kind = "application/zip\r\nContent-Disposition: attachment; filename=\"endless.zip\"";
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: 4000000\r\n\r\nPK").ok()?;
            return reader.read(&mut [0]).ok().map(drop);
        }
        "/save" => ("200 OK", "application/json", body),
        // Who asks is told what they are signed in with, a page with no address too.
        "/who" => {
            let kind = "text/plain\r\nAccess-Control-Allow-Origin: null\r\nAccess-Control-Allow-Credentials: true";
            ("200 OK", kind, cookies.into())
        }
        _ => ("404 Not Found", "text/html", b"<title>Nothing</title>".to_vec()),
    };
    let is_huge = first.contains(" /huge ");
    let length = if is_huge { 3 << 30 } else { body.len() as u64 };
    let head =
        format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
    stream.write_all(&[head.as_bytes(), &body].concat()).ok()?;
    if is_huge {
        // The rest never comes: the browser hangs up first.
        reader.read_line(&mut String::new()).ok()?;
    }
    Some(())
}
