//! The scripts of `boite browser run`, beyond what one alone does.

use super::{Typed, pages::serve, start};
use crate::core::{Folder, soon};
use serde_json::{Value, json};

/// Each ends only once the other has done its part.
#[tokio::test]
async fn two_scripts_of_a_conversation_run_at_once() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    typed.say(&["open", "-q", &format!("{}/second", serve())]).await;
    let script = "
      const [own, other] = args;
      await page.eval(`window.${own} = 1`);
      while (!await page.eval(`window.${other} ?? 0`)) await sleep(20);
      return own;
    ";
    let [first, second] = [["run", "-", "first", "second"], ["run", "-", "second", "first"]];
    let ran = tokio::join!(typed.run(&first, script), typed.run(&second, script));
    assert_eq!(ran, (Ok("first".into()), Ok("second".into())));
    core.stop().await;
}

/// Each has its own page, and the next two take no more tabs than these had.
#[tokio::test]
async fn two_scripts_that_open_a_page_each_stay_in_their_own() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, thread) = (serve(), core.thread(&folder).await.id);
    let typed = Typed { folder: &folder, thread };
    typed.say(&["open", "-q", &format!("{site}/second")]).await;
    // Neither reads before both have opened theirs, and the first to end leaves the other alone.
    let script = "
      const [address, own, other] = args;
      await page.open(address);
      const met = async mark => {
        await page.eval(`localStorage['${own}${mark}'] = 1`);
        while (!await page.eval(`localStorage['${other}${mark}'] ?? 0`)) await sleep(20);
      };
      await met(1);
      const titles = [];
      for (let i = 0; i < 5; i++) titles.push(await page.get('title'));
      await met(2);
      return titles.join();
    ";
    for round in 0..2 {
        let [form, around] = ["form", "around"].map(|page| format!("{site}/{page}"));
        let [a, b] = [format!("a{round}"), format!("b{round}")];
        let [first, second] = [["run", "-", &form, &a, &b], ["run", "-", &around, &b, &a]];
        let (first, second) = tokio::join!(typed.run(&first, script), typed.run(&second, script));
        for (ran, title) in [(first, "Form"), (second, "Around")] {
            let ran = ran.unwrap();
            assert_eq!(ran.lines().last(), Some(&*[title; 5].join(",")), "round {round}: {ran}");
        }
    }
    let status: Value = serde_json::from_str(&typed.say(&["status", "--json"]).await).unwrap();
    assert_eq!(status["value"]["tabs"].as_array().map(Vec::len), Some(2), "{status}");
    core.stop().await;
}

/// A window that a page opens is where its script goes on, and nobody else.
#[tokio::test]
async fn a_script_follows_its_page_to_a_window() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, thread) = (serve(), core.thread(&folder).await.id);
    let typed = Typed { folder: &folder, thread };
    let script = "
      await page.open(args[0]);
      await page.click('text=Open a window');
      await page.wait({ url: '**/second' });
      return await page.get('title');
    ";
    let ran = typed.run(&["run", "-", &format!("{site}/around")], script).await.unwrap();
    assert_eq!(ran.lines().last(), Some("Second"), "{ran}");
    core.stop().await;
}

#[tokio::test]
async fn a_script_that_wants_a_program_learns_where_to_find_one() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let way = "read files and start programs from your own shell";
    for wants in [
        "return require('fs').readFileSync('list.txt')",
        "import fs from 'node:fs'",
        "const { readFile } = await import('node:fs')",
        "return process.env.HOME",
    ] {
        let failed = typed.run(&["run", "-"], wants).await.unwrap_err();
        assert!(failed.contains(way), "{wants}: {failed}");
    }
    let alone = format!("return (await fetch('{}/second')).status", serve());
    let failed = typed.run(&["run", "-"], &alone).await.unwrap_err();
    assert!(failed.contains("page.fetch(url) sends it from the open page"), "{failed}");
    core.stop().await;
}

/// One that forgot an `await` learns so, as each of its steps counts.
#[tokio::test]
async fn a_script_stops_at_a_failure_that_nobody_awaits() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    typed.say(&["open", "-q", &format!("{}/form", serve())]).await;
    let late = "the script had ended before this: await each step";
    for (script, said) in [
        ("page.click('#none')", "✗ step 1, click #none: "),
        ("[1, 2].forEach(async n => { await page.click('#none' + n) })", "✗ step 1, click #none1: "),
        ("page.click('#none'); await page.get('title'); await page.click('text=Save')", "✗ step 1, click #none: "),
        ("Promise.reject(new Error('lost')); return 'fine'", "✗ stdin.js line 1: lost"),
        ("setTimeout(() => { throw new Error('lost') })\nreturn 'fine'", "✗ stdin.js line 1: lost"),
        ("[1].forEach(async () => { await page.get('title'); await page.click('text=Save') })", late),
        ("[1].forEach(async () => { await page.get('title'); await sleep(9); console.log('on') })", late),
    ] {
        let failed = typed.run(&["run", "-"], script).await.unwrap_err();
        assert!(failed.contains(said), "{script}: {failed}");
    }
    assert_eq!(typed.say(&["get", "text", "#said"]).await, "", "a step after the failure was taken");
    let save = ["recipe", "save", "lost", "-", "--about", "Whether it is kept"];
    let refused = typed.run(&save, "page.click('#none')").await.unwrap_err();
    assert!(refused.contains("recipe lost not saved: its run stopped at step 1, click #none"), "{refused}");

    // It is no failure where the script looks at it, or where a step went well.
    for script in [
        "page.click('#none').catch(() => {}); return 'fine'",
        "return await Promise.race([page.get('title').then(() => 'fine'), sleep(60_000)])",
        "page.click('#news'); return 'fine'",
    ] {
        assert_eq!(typed.run(&["run", "-"], script).await.as_deref(), Ok("fine"), "{script}");
    }
    assert_eq!(typed.say(&["is", "checked", "#news"]).await, "true");
    core.stop().await;
}

#[tokio::test]
async fn a_script_that_returns_null_says_so() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    typed.say(&["open", "-q", &format!("{}/form", serve())]).await;
    for (script, steps, result) in [
        ("return page.get('attr', 'h1', 'lang')", 1, json!(null)),
        ("return page.eval(() => null)", 1, json!(null)),
        ("return 0 / 0", 0, json!(null)),
        ("return crypto.randomUUID().length", 0, json!(36)),
        ("return { at: new Date(0) }", 0, json!({ "at": "1970-01-01T00:00:00.000Z" })),
    ] {
        let said: Value = serde_json::from_str(&typed.run(&["run", "--json", "-"], script).await.unwrap()).unwrap();
        assert_eq!(said, json!({ "steps": steps, "result": result }), "{script}");
    }
    assert_eq!(typed.run(&["run", "-"], "return null").await.as_deref(), Ok("null"));
    for script in ["await page.get('title')", "return page.eval(() => {})"] {
        let nothing = typed.run(&["run", "-"], script).await.unwrap();
        assert!(nothing.starts_with("✓ 1 step; the page is Form"), "{script}: {nothing}");
    }
    core.stop().await;
}

/// Whoever forgot a word of a step, or wrote it wrong, reads which.
#[tokio::test]
async fn a_step_that_is_written_wrong_says_what_it_needs() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    for (script, said) in [
        ("await page.click()", "selector: expected a value"),
        ("await page.press()", "key: expected a value"),
        ("await page.get('color')", "what must be one of text, html, value, attr, "),
        ("await page.command('scroll', 'sideways')", "takes up, down, left or right, not sideways\n"),
    ] {
        let failed = typed.run(&["run", "-"], script).await.unwrap_err();
        assert!(failed.contains(said), "{script}: {failed}");
    }
    core.stop().await;
}

/// Whoever stops a script stops it for good: its tab is there for the next one.
#[tokio::test]
async fn a_script_that_is_killed_leaves_its_tab() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    let [form, around] = ["form", "around"].map(|page| format!("{site}/{page}"));
    let status = async || typed.say(&["status", "--json"]).await;
    let words = ["run", "-", &form];
    tokio::select! {
        ran = typed.run(&words, "await page.open(args[0]); await sleep(1e8)") => panic!("{ran:?}"),
        () = soon("its page is there", async || status().await.contains(&form)) => {}
    }
    // The core hears a little later that it is gone. Until then the next one has a tab of its own.
    soon("its tab is taken", async || {
        typed.run(&["run", "-", &around], "await page.open(args[0])").await.unwrap();
        let status = status().await;
        if status.contains(&form) {
            typed.say(&["close"]).await;
            return false;
        }
        let status: Value = serde_json::from_str(&status).unwrap();
        assert_eq!(status["value"]["tabs"].as_array().map(Vec::len), Some(1), "{status}");
        true
    })
    .await;
    core.stop().await;
}
