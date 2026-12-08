use super::*;

#[test]
fn a_304_reuses_only_the_tag_previously_cached_for_the_same_channel() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/latest.json", server.local_addr().unwrap());
    let fixture = std::thread::spawn(move || {
        let body = r#"{"tag":"v2.0.0"}"#;
        for check in 0..3 {
            let (mut stream, _) = server.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut request = BufReader::new(&stream);
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                if request.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break; }
                headers.push_str(&line.to_lowercase());
            }
            assert_eq!(headers.contains("if-none-match: \"feed\""), check == 1);
            if check == 0 {
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: \"feed\"\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
            } else {
                write!(stream, "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n").unwrap();
            }
        }
    });
    let client = release_client(Duration::from_secs(5)).unwrap();
    let feeds = Mutex::new(HashMap::new());
    tauri::async_runtime::block_on(async {
        for _ in 0..2 {
            assert_eq!(read_feed(&client, &url, Track::Stable, &feeds).await.unwrap().unwrap().tag, "v2.0.0");
        }
        assert!(read_feed(&client, &url, Track::Nightly, &feeds).await.is_err());
    });
    fixture.join().unwrap();
}

/// Answers each connection with the next canned response, in order.
fn serve(responses: Vec<&'static str>) -> (String, std::thread::JoinHandle<()>) {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let fixture = std::thread::spawn(move || {
        for response in responses {
            let (mut stream, _) = server.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut request = BufReader::new(&stream);
            loop {
                let mut line = String::new();
                if request.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break; }
            }
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    (base, fixture)
}

#[test]
fn a_rate_limited_release_lookup_reads_the_manifest_from_its_download_url() {
    let (base, fixture) = serve(vec![
        "HTTP/1.1 403 Forbidden\r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: 4102444800\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    ]);
    let client = release_client(Duration::from_secs(5)).unwrap();
    let tag = "v2.1.0-nightly.20261208.1";
    tauri::async_runtime::block_on(async {
        let release = tagged_release(&client, &base, Track::Nightly, tag).await.unwrap();
        assert_eq!(release_asset_url(&release).unwrap(),
            "https://github.com/mtsu-dev/boite/releases/download/v2.1.0-nightly.20261208.1/latest.json");
        assert!(release.body.is_none());
        // Any other refusal still fails the check.
        assert!(matches!(tagged_release(&client, &base, Track::Nightly, tag).await, Err(Lookup::Failed(_))));
    });
    fixture.join().unwrap();
}

#[test]
fn a_verified_download_stays_installable_when_the_check_cannot_reach_github() {
    // tauri-plugin-updater's own test vector: the payload `test`, signed with `version:2.0.0`.
    const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEE0OUVGNDc0NkZBNkU2RDcKUldUWDVxWnZkUFNlcERHV2cyYno4bjZBclFuQk13Z1FLMWdlVm9zb3JjYkx6Y3VuRCtLSitjWWU=";
    const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVUWDVxWnZkUFNlcFBGMnpzanZQL0wvVFF0QkxSbldSdmFxKzRvbUsxVUV1Z3RRcC9VU3JHaUkxdjc2MnNEeTNpZDNhb3I3YlJDOUVUeWVvdDZsTUhIcldvWjVoalVNMVFjPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzkxNjQ5MDUxCWZpbGU6cGF5bG9hZAl2ZXJzaW9uOjIuMC4wCkREcTJDTE9FbDVjUW1DMmVKUkhsblpQVlZpT1pzdTFDanBQS1FvZWk0QS9YQmZrRHFHTzBCK1FNcmNySGdFUTVxVjNtbmU3NXRkRldoSnBxVVhoOUFBPT0=";
    let mut context = tauri::test::mock_context(tauri::test::noop_assets());
    context.config_mut().plugins.0.insert("updater".into(), serde_json::json!({ "pubkey": PUBLIC_KEY }));
    let app = tauri::test::mock_builder().plugin(tauri_plugin_updater::Builder::new().build()).build(context).unwrap();
    let directory = std::env::temp_dir().join(format!("boite-update-restore-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let cache = directory.join("verified-update.bin");
    let platform = serde_json::json!({ "url": format!("{}v2.0.0/Boite_2.0.0_x64-setup.exe", DOWNLOADS[0]), "signature": SIGNATURE });
    // Release notes the size of v2.0.0's (125 KB), which outgrew an earlier 64 KB cap.
    let notes = "x".repeat(200 * 1024);
    let manifest = serde_json::json!({ "version": "2.0.0", "notes": notes, "journal_schema": journal_schema(), "platforms": {
        "windows-x86_64": platform, "linux-x86_64": platform, "linux-aarch64": platform, "darwin-x86_64": platform, "darwin-aarch64": platform,
    } });
    tauri::async_runtime::block_on(async {
        assert!(restore_cached(app.updater_builder(), &cache, Track::Stable).await.is_none(), "nothing was downloaded yet");
        let update = app.updater_builder().endpoints(vec![format!("{}latest.json", DOWNLOADS[0]).parse().unwrap()]).unwrap()
            .build().unwrap().restore_update(manifest.clone()).unwrap().unwrap();
        // What `cache::download` leaves once the package is verified.
        std::fs::write(&cache, [cache::header(&update).as_bytes(), b"test"].concat()).unwrap();
        cache::remember(&cache, &update).await.unwrap();
        let manifests = || std::fs::read_dir(&directory).unwrap().flatten().map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "json")).collect::<Vec<_>>();
        assert_eq!(manifests().len(), 1);

        let (restored, bytes) = restore_cached(app.updater_builder(), &cache, Track::Stable).await.unwrap();
        assert_eq!((restored.version.as_str(), bytes.as_slice()), ("2.0.0", b"test".as_slice()));
        // Not an update on another channel.
        assert!(restore_cached(app.updater_builder(), &cache, Track::Nightly).await.is_none());
        // A manifest edited on disk to name another version than the signature.
        let mut forged = manifest.clone();
        forged["version"] = serde_json::json!("2.0.1");
        std::fs::write(&manifests()[0], forged.to_string()).unwrap();
        assert!(restore_cached(app.updater_builder(), &cache, Track::Stable).await.is_none());
        // Once 2.0.0 runs, the package and its manifest go.
        cache::remove_installed(&cache, "2.0.0");
        assert!(!cache.exists() && manifests().is_empty());
    });
    std::fs::remove_dir_all(&directory).unwrap();
}
