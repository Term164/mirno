#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

//! Each window's socket can do what that window is for, and nothing else.

mod common;

use common::{Bridge, call, next_json, send};
use futures_util::SinkExt;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

/// One request of each surface that it would answer.
fn requests() -> [(&'static str, Value); 3] {
    [
        ("main", json!({"kind": "bootstrap"})),
        ("setup", json!({"kind": "createProject", "name": "X"})),
        ("review", json!({"kind": "loadReview", "proposalId": "prp"})),
    ]
}

#[tokio::test]
async fn a_socket_that_sends_the_request_of_another_surface_is_closed() {
    let bridge = Bridge::start().await;
    for own in ["main", "setup", "review"] {
        for (other, request) in requests() {
            let mut socket = bridge.ready(Some(own)).await;
            if own == other {
                assert!(call(&mut socket, own, request).await.is_object());
            } else {
                send(&mut socket, other, request).await;
                assert_eq!(next_json(&mut socket).await, None, "{other} on {own}");
            }
        }
    }
    // A socket that names no surface is an ordinary one.
    let mut socket = bridge.ready(None).await;
    send(&mut socket, "review", requests()[2].1.clone()).await;
    assert_eq!(next_json(&mut socket).await, None);
    let mut socket = bridge.open(Some("elsewhere")).await;
    assert_eq!(next_json(&mut socket).await, None);
    bridge.finish().await;
}

#[tokio::test]
async fn only_the_main_surface_hears_events() {
    let bridge = Bridge::start().await;
    for surface in ["setup", "review"] {
        let mut socket = bridge.ready(Some(surface)).await;
        socket
            .send(Message::Text(
                json!({"type": "subscribe"}).to_string().into(),
            ))
            .await
            .unwrap();
        assert_eq!(next_json(&mut socket).await, None, "{surface}");
    }
    bridge.finish().await;
}

#[tokio::test]
async fn a_change_is_drafted_on_the_main_surface_and_approved_from_the_review_surface() {
    let bridge = Bridge::start().await;
    let mut main = bridge.ready(None).await;
    let drafted = call(
        &mut main,
        "main",
        json!({"kind": "draftChange", "connectionId": "con_lumen_local", "title": "Disable one",
               "sql": "UPDATE accounts SET status = 'inactive' WHERE id = 6"}),
    )
    .await;
    let id = drafted["response"]["proposal"]["id"].clone();
    assert!(id.is_string(), "{drafted}");

    let mut review = bridge.ready(Some("review")).await;
    let shown = call(
        &mut review,
        "review",
        json!({"kind": "preview", "proposalId": id}),
    )
    .await;
    let state = &shown["response"]["subject"]["proposal"]["state"];
    assert_eq!(state["kind"], "previewed", "{shown}");
    let ask = json!({"kind": "askApproval", "proposalId": id, "previewId": state["previewId"]});
    let saved = call(&mut review, "review", ask.clone()).await;
    assert_eq!(saved["response"]["approved"], true, "{saved}");
    assert_eq!(
        saved["response"]["subject"]["receipt"]["state"],
        "committed"
    );
    // The same approval does not work twice.
    let again = call(&mut review, "review", ask).await;
    assert_eq!(again["kind"], "error", "{again}");
    bridge.finish().await;
}
