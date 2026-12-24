//! Which release is offered, and to whom.

use super::{Installed, JOURNAL, about, status};
use crate::{
    core::{Core, Folder},
    internet::Internet,
};
use api::{
    Refresh,
    update::{Blocked, Channel, Everything, EverythingParams, Follow, FollowParams, Get, Mode, MoveInstall, Phase},
};
use serde_json::{Value, json};
use std::fs;

const NIGHTLY: &str = "2.8.0-nightly.20261220.1";

#[tokio::test]
async fn a_channel_and_a_rule_decide_what_is_offered() {
    let place = Installed::new().await;
    let rules = place.folder.path().join("policy.json");
    let core = place.start(&[], &[("BOITE_POLICY_FILE", &rules.to_string_lossy())]).await;
    let follow = async |channel, consent| core.client.call::<Follow>(&FollowParams { channel, consent }).await;
    assert!(follow(Channel::Nightly, false).await.unwrap_err().message.contains("confirms Switch to Nightly"));
    // Another channel offers what it has, newer or not, unless it cannot read the journal.
    place.pack("nightly", NIGHTLY, 55, &[]);
    let status = follow(Channel::Nightly, true).await.unwrap();
    assert_eq!((status.channel, status.phase), (Channel::Nightly, Phase::Blocked));
    assert_eq!(status.blocked, Some(Blocked { schema: 55, data: JOURNAL }));
    place.pack("nightly", NIGHTLY, JOURNAL, &[]);
    let params = EverythingParams { agents: vec!["nobody".into()], server: Some("2.7.0".into()), app: None };
    assert_eq!(self::status(&core, true).await.phase, Phase::Available);
    let started = core.call::<Everything>(params).await;
    assert_eq!((started.agents.len(), started.failed[0].provider_id.as_str()), (0, "nobody"));
    assert!(started.server_error.unwrap().contains("2.7.0 is not what is offered now"));
    place.pack("stable", "2.8.0", JOURNAL, &[]);
    assert_eq!(follow(Channel::Stable, false).await.unwrap().phase, Phase::Current, "older than this one");
    let kept = fs::read_to_string(place.folder.data().join("server-update-channel.json")).unwrap();
    assert_eq!(kept, r#"{"channel":"stable"}"#);

    fs::write(rules, r#"{"updates":{"server":"off"}}"#).unwrap();
    let refused = core.client.call::<Get>(&Refresh { refresh: true }).await.unwrap_err();
    assert!(refused.message.contains("updates.server"), "{refused:?}");
    core.stop().await;
}

/// Its owner never said so, and hears of it.
#[tokio::test]
async fn a_nightly_that_nobody_chose_becomes_the_release() {
    let place = Installed::called(NIGHTLY).await;
    let rules = place.folder.path().join("policy.json");
    fs::write(&rules, r#"{"updates":{"server":"check"}}"#).unwrap();
    place.pack(
        "stable",
        "2.8.0",
        JOURNAL,
        &[("boite-core", b"#!/bin/sh\nexit 3\n"), ("server-release.json", about("2.8.0").as_bytes())],
    );
    let core = place.start(&[], &[("BOITE_POLICY_FILE", &rules.to_string_lossy())]).await;
    let before = status(&core, false).await;
    assert_eq!((before.channel, before.pending_move.unwrap().install), (Channel::Stable, MoveInstall::Waits));
    let held = status(&core, true).await.pending_move.unwrap();
    assert_eq!((held.moved.from.as_str(), held.install), (NIGHTLY, MoveInstall::Held));
    core.stop().await;

    fs::remove_file(rules).unwrap();
    let mut core = place.start(&[], &[("BOITE_UPDATE_SOON", "0")]).await;
    core.follow(&place.folder).await;
    let after = status(&core, true).await;
    assert_eq!(after.phase, Phase::Error, "what did not start is not tried again by itself");
    assert!(after.error.unwrap().contains("Boite 2.8.0 did not start"));
    assert_eq!(after.moved_to_release.unwrap().at, held.moved.at);
    core.stop().await;
}

#[tokio::test]
async fn a_boite_that_somebody_else_put_there_asks_nothing() {
    let (folder, web) = (Folder::new(), Internet::new().await);
    let core = Core::start_with(&folder, [("BOITE_WEB", web.address.clone())]).await;
    let status = status(&core, true).await;
    assert_eq!((status.mode, status.phase, status.chooses_channel), (Mode::Manual, Phase::Idle, false));
    let params = FollowParams { channel: Channel::Stable, consent: false };
    assert!(core.client.call::<Follow>(&params).await.unwrap_err().message.contains("follows its own build"));
    let answer: Value = serde_json::to_value(&status).unwrap();
    assert!(answer["movedToRelease"].is_null() && answer["pendingMove"].is_null() && answer.get("blocked").is_none());
    core.stop().await;
}

/// Designs are still being tried: everybody has them in the Nightly alone.
#[tokio::test]
async fn a_release_has_no_designs() {
    for (version, has_them) in [("3.0.0", false), ("3.0.0-nightly.20261220.1", true)] {
        let place = Installed::called(version).await;
        let core = place.start(&[], &[]).await;
        let thread = core.thread(&place.folder).await.id;
        let create = json!({ "threadId": thread, "title": "Shop" });
        let shows = json!({ "threadId": thread, "surface": { "kind": "design", "slug": "shop" } });
        let import = json!({ "threadId": thread, "source": { "kind": "html", "path": "none.html" } });
        for (method, params) in [("design.create", create), ("panel.open", shows), ("design.import", import)] {
            let refused = core.client.raw(method, &params).await.err().map(|refused| refused.data);
            let is_closed = refused.flatten().is_some_and(|data| data["feature"] == "design");
            assert_eq!(is_closed, !has_them, "{method} in {version}");
        }
    }
}
