//! The scripts of `boite browser run`, beyond what one alone does.

use super::{Typed, pages::serve, start};
use crate::core::Folder;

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
