//! Which files are not as our index has them.

use crate::{
    error::Result,
    git::{Git, records},
};

/// Their names, with those of the repositories inside a folder of `ours` too. Git says no more of one of them than where
/// it is until the index has a file there: it gets one that is not, which leaves with the first copy.
pub async fn listed(git: &Git, ours: bool) -> Result<Vec<u8>> {
    let mut before = vec![];
    loop {
        let listed = git.run(["ls-files", "--modified", "--deleted", "--others", "--exclude-standard", "-z"]).await?;
        let inside: Vec<_> = records(&listed).filter(|path| ours && path.ends_with(b"/")).collect();
        if inside.is_empty() || listed == before {
            return Ok(listed);
        }
        let id = git.feed(["hash-object", "--stdin"], b"").await?;
        let id = String::from_utf8_lossy(&id);
        let entry = |folder: &&[u8]| [format!("100644 {}\t", id.trim()).as_bytes(), folder, b".boite.none\0"].concat();
        let entries: Vec<_> = inside.iter().flat_map(entry).collect();
        git.feed(["update-index", "-z", "--index-info"], &entries).await?;
        before = listed;
    }
}
