//! What a conversation links, what its branch has, and what a review shows.

use super::{GitHub, link, own_branch, pull, repository, url};
use crate::core::Folder;
use api::{
    pulls::{self, LinksChanged, PullState},
    threads::{self, Thread},
};
use serde_json::{Value, json};
use std::fs;

#[tokio::test]
async fn a_conversation_links_pull_requests_and_reads_them_again() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let id = core.thread(&folder).await.id;

    for (address, why) in [
        ("https://github.com/o/r/issues/1", "pull request url must be https://host/owner/repository/pull/number"),
        ("https://example.com/o/r/pull/1", "pull request host must be github.com"),
    ] {
        let problem = core.refused::<pulls::Link>(json!({ "threadId": id, "url": address })).await;
        assert_eq!(problem.message, why);
    }
    github.show(&pull(1, json!({})));
    github.show(&pull(2, json!({ "baseRefName": "work-1" })));
    link(&core, id, 2).await;
    link(&core, id, 1).await;
    core.hear::<LinksChanged>(|told| told.pull_requests.iter().map(|pull| pull.number).eq([1, 2])).await;
    github.asked();

    // They are known, so nobody asks GitHub. Then everybody asks at once, for more than is known.
    let known = json!({ "threadId": id });
    assert_eq!(core.ask::<pulls::Linked>(known.clone()).await.len(), 2);
    assert_eq!(core.ask::<pulls::Badged>(known.clone()).await.unwrap().number, 2);
    assert!(github.asked().is_empty());
    github.show(&pull(2, json!({ "baseRefName": "work-1", "state": "MERGED" })));
    github.answer("fails", "gh: Something is wrong on their side\n");
    let links = core.ask::<pulls::Linked>(json!({ "threadId": id, "refresh": true })).await;
    assert_eq!(links[0].error.as_deref(), Some("Something is wrong on their side"));
    assert_eq!((links[1].state, &*links[1].title), (PullState::Open, "Change 2"), "what is known stays");
    let why = core.refused::<pulls::Badged>(json!({ "threadId": id, "refresh": true })).await;
    assert_eq!(why.message, "Something is wrong on their side", "whoever asks again is told");
    fs::remove_file(github.0.join("fails")).unwrap();
    let links = core.ask::<pulls::Linked>(json!({ "threadId": id, "refresh": true })).await;
    assert_eq!((links[0].error.as_ref(), links[1].state), (None, PullState::Merged));

    let left = core.ask::<pulls::Unlink>(json!({ "threadId": id, "url": url(1) })).await;
    assert_eq!(left.iter().map(|pull| pull.number).collect::<Vec<_>>(), [2]);

    // One that is linked is not read again, and there is an end to those that are open: the merged one makes room.
    for number in 3..=22 {
        github.show(&pull(number, json!({})));
        link(&core, id, number).await;
    }
    github.asked();
    let links = core.ask::<pulls::Linked>(known).await;
    assert_eq!(links.iter().map(|pull| pull.number).collect::<Vec<_>>(), (3..=22).collect::<Vec<_>>());
    link(&core, id, 3).await;
    let why = core.refused::<pulls::Link>(json!({ "threadId": id, "url": url(1) })).await.message;
    assert_eq!(why, "a conversation can link at most 20 open pull requests");
    core.ask::<threads::Archive>(json!({ "threadId": id, "archived": true })).await;
    let why = core.refused::<pulls::Link>(json!({ "threadId": id, "url": url(3) })).await.message;
    assert_eq!(why, "linkPullRequest needs an active conversation");
    assert!(github.asked().is_empty());
    core.stop().await;
}

#[tokio::test]
async fn a_branch_finds_its_own_pull_request() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let core = github.core(&folder).await;
    let project = repository(&core, &folder).await;
    let own = async |branch: &str| own_branch(&core, &project, branch).await;
    let (first, second, third) = (own("one").await, own("two").await, own("three").await);
    let again = own("again").await;

    // Whoever asks about one repository is served by the same reading.
    let of = |number: u32, head: &str, more: Value| {
        let mut found = pull(number, more);
        found["headRefName"] = head.into();
        found
    };
    github.list(
        "page",
        &[
            of(9, "one", json!({ "isCrossRepository": true })),
            of(8, "again", json!({ "state": "CLOSED" })),
            of(5, "one", json!({ "state": "CLOSED" })),
            of(4, "one", json!({})),
        ],
    );
    let old = [of(2, "again", json!({})), of(3, "two", json!({ "state": "MERGED" })), of(8, "again", json!({}))];
    github.list("branch", &old);
    let badge = async |thread: &Thread| core.ask::<pulls::Badged>(json!({ "threadId": thread.id })).await;
    let (one, two) = (badge(&first).await.unwrap(), badge(&second).await.unwrap());
    assert_eq!((one.number, one.state), (4, PullState::Open));
    assert_eq!((two.number, two.state), (3, PullState::Merged));
    assert_eq!(badge(&second).await.unwrap().number, 3);
    assert_eq!(github.asked(), ["page", "branch"]);
    // A branch that was used again: what is open may be older than the page, which tells last what is on it.
    let open = badge(&again).await.unwrap();
    assert_eq!((open.number, open.state), (2, PullState::Open));
    // One that is over does not hide the one that was linked.
    github.show(&pull(7, json!({ "state": "CLOSED" })));
    link(&core, second.id, 7).await;
    assert_eq!(badge(&second).await.unwrap().number, 7);

    // A machine without a login has none to show, and says why to whoever wants to know.
    github.answer("fails", "To get started with GitHub CLI, please run:  gh auth login\n");
    assert!(badge(&third).await.is_none());
    let why = core.refused::<pulls::Badged>(json!({ "threadId": third.id, "refresh": true })).await;
    assert_eq!(why.message, "`gh` is not signed in to github.com. Run `gh auth login`.");
    core.stop().await;
}

#[tokio::test]
async fn a_review_is_read_in_the_app() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let core = github.core(&folder).await;
    let id = core.thread(&folder).await.id;
    let said = |id: &str, at: &str, more: Value| {
        let mut said = json!({ "id": id, "body": id, "createdAt": at, "url": format!("https://x/{id}"),
            "author": { "__typename": "User", "login": "grace" } });
        said.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        said
    };
    let run = json!({ "name": "test", "status": "IN_PROGRESS", "conclusion": null, "detailsUrl": "https://x/run" });
    let on_a_line = said(
        "line",
        "2026-12-01T09:00:00Z",
        json!({ "publishedAt": "2026-12-01T12:00:00Z", "path": "a.rs", "line": 3 }),
    );
    github.show(&pull(
        1,
        json!({
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "first": { "totalCount": 1, "nodes": [run] } } } }] },
            "comments": { "totalCount": 101, "pageInfo": { "startCursor": "c1" },
                "nodes": [said("early", "2026-12-01T10:00:00Z", json!({}))] },
            "reviews": { "totalCount": 1, "nodes": [said("no", "2026-12-01T11:00:00Z", json!({
                "state": "CHANGES_REQUESTED", "comments": { "totalCount": 80, "nodes": [on_a_line] } }))] },
        }),
    ));
    let before =
        json!({ "comments": { "totalCount": 101, "nodes": [said("first", "2026-11-01T10:00:00Z", json!({}))] } });
    github.show_as("pull-1.c1", &before);
    let about = |more: Value| {
        let mut about = json!({ "threadId": id, "url": url(1) });
        about.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        about
    };
    let refused = core.refused::<pulls::ReadReview>(about(json!({}))).await;
    assert_eq!(refused.message, "link this pull request to the conversation before reading its review");
    link(&core, id, 1).await;
    let review = core.ask::<pulls::ReadReview>(about(json!({}))).await;
    assert_eq!((&*review.checks[0].name, &*review.checks[0].state, &*review.body), ("test", "IN_PROGRESS", "Why."));
    assert_eq!(review.comments.iter().map(|comment| &*comment.body).collect::<Vec<_>>(), ["first", "early", "line"]);
    assert_eq!((review.comments[2].path.as_deref(), review.comments[2].line), (Some("a.rs"), Some(3)));
    assert_eq!(review.reviews[0].state.as_deref(), Some("CHANGES_REQUESTED"));
    assert!(review.truncated, "there are more lines than it has");

    let file =
        |name: &str| json!({ "filename": name, "status": "added", "additions": 1, "deletions": 0, "patch": "+a" });
    github.answer("files.json", &json!([file("a.rs"), file("bun.lock")]).to_string());
    let files = core.ask::<pulls::ReadFiles>(about(json!({ "page": 1 }))).await;
    assert_eq!((files.files[0].patch.as_deref(), files.has_more), (Some("+a"), false));
    assert!(files.files[1].patch.as_ref().unwrap().starts_with("[generated or lock file: +1 -0"));
    assert!(files.truncated);
    github.asked();
    let whole = core.ask::<pulls::ReadFiles>(about(json!({ "page": 1, "path": "bun.lock" }))).await;
    assert_eq!((whole.files.len(), whole.files[0].patch.as_deref(), whole.truncated), (1, Some("+a"), false));
    assert!(github.asked().is_empty(), "the page was read a moment ago");
    let problem = core.refused::<pulls::ReadFiles>(about(json!({ "page": 1, "path": "c.rs" }))).await;
    assert_eq!(problem.message, "page 1 has no file c.rs");
    assert_eq!(problem.data.unwrap(), json!({ "field": "path", "expected": "a.rs, bun.lock" }));
    core.stop().await;
}
