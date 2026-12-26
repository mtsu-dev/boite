//! What is said in the salon of a council: rows that never change, in their order.

use super::{find, perform, start, words};
use crate::{
    error::{Error, Result, refuse},
    store::{Db, Tx},
    token,
};
use api::{
    CouncilId,
    council::{Council, OWNER, Post, Status, WriteParams},
};

/// The longest post of the owner, in characters.
const POST: usize = 4000;

/// The owner writes for the next round, to the member they name or to all of them.
pub fn write(tx: &mut Tx, asked: WriteParams) -> Result<Post> {
    let mut council = find(tx, &asked.council_id)?;
    let text = start::text("text", &asked.text, POST)?;
    if let Some(id) = &asked.id {
        match read(tx, "WHERE id = ?1", [id])?.pop() {
            Some(made) if made.council_id == council.id => return Ok(made),
            Some(_) => return Err(Error::Invalid("id: already used in another council".into())),
            None => {}
        }
    }
    if !matches!(council.status, Status::Running | Status::Waiting) {
        refuse!({ "says": "council-over", "councilId": council.id, "status": council.status }, "the council is over");
    }
    let to = words::mentioned(&text, &council.members).map(|member| member.id.clone());
    let blank = blank(tx, &council, OWNER, text);
    let id = asked.id.unwrap_or_else(|| blank.id.clone());
    let written = post(tx, Post { id, to, round: council.round + 1, ..blank })?;
    perform(tx, &mut council, vec![], None)?;
    Ok(written)
}

/// A post of a council, which has yet to say to whom or to what.
pub fn blank(tx: &Tx, council: &Council, author: &str, text: String) -> Post {
    Post {
        id: token::id::<24>("cpo_"),
        council_id: council.id,
        seq: 0,
        round: council.round,
        author: author.into(),
        text,
        to: None,
        in_reply_to: None,
        created_at: tx.now,
    }
}

/// Says something in a salon. The council is still to be written, or nobody would see it.
pub fn post(tx: &mut Tx, post: Post) -> Result<Post> {
    let last = tx.one::<u32>("SELECT count(*) FROM posts WHERE council = ?1", [post.council_id])?;
    let post = Post { seq: last.unwrap_or_default() + 1, ..post };
    tx.execute("INSERT INTO posts (data) VALUES (?1)", [serde_json::to_string(&post)?])?;
    Ok(post)
}

/// All that was said in one, the oldest first.
pub fn posts(db: &Db, council: CouncilId) -> Result<Vec<Post>> {
    read(db, "WHERE council = ?1 ORDER BY seq", [council])
}

fn read(db: &Db, filter: &str, params: impl rusqlite::Params) -> Result<Vec<Post>> {
    let found = db.all(&format!("SELECT data FROM posts {filter}"), params, |row| row.get::<_, String>(0))?;
    Ok(found.iter().map(|post| serde_json::from_str(post)).collect::<serde_json::Result<_>>()?)
}
