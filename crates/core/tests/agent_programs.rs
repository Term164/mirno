//! Picking the program of an agent.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

mod common;

use common::*;
use mirno_contracts::*;
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};

fn asks(provider: &str) -> Request {
    Request::ChooseProgram {
        provider_id: provider.into(),
    }
}

/// Picks `answer` in the dialog.
async fn choose(h: &Harness, answer: Option<PathBuf>) -> Result<Option<Provider>, ServiceError> {
    h.setup_host.chosen.lock().unwrap().push_back(answer);
    match h.req(asks(PROVIDER)).await? {
        Response::ChooseProgram { provider } => Ok(provider),
        other => panic!("{other:?}"),
    }
}

async fn program_of(h: &Harness, id: &str) -> Option<AgentProgram> {
    let request = Request::ListProviders { refresh: false };
    let Response::ListProviders { providers } = h.req(request).await.unwrap() else {
        panic!()
    };
    providers.into_iter().find(|p| p.id == id).unwrap().program
}

fn chosen(path: &Path) -> Option<AgentProgram> {
    Some(AgentProgram {
        path: Some(path.to_str().unwrap().into()),
        chosen: true,
    })
}

const FOUND: Option<AgentProgram> = Some(AgentProgram {
    path: None,
    chosen: false,
});

/// This test itself: a file that can be started, on every system. Nothing starts it.
fn program() -> PathBuf {
    std::env::current_exe().unwrap()
}

#[tokio::test]
async fn a_picked_program_is_used_and_outlives_the_app_until_it_is_forgotten() {
    let h = Harness::new().await;
    let picked = choose(&h, Some(program())).await.unwrap().unwrap();
    assert_eq!(picked.program, chosen(&program()));
    assert_eq!(program_of(&h, PROVIDER).await, chosen(&program()));

    let h = h.restart().await;
    assert_eq!(program_of(&h, PROVIDER).await, chosen(&program()));
    // The dialog opens where the program in use is.
    choose(&h, None).await.unwrap();
    let asked = h.setup_host.programs.lock().unwrap().clone();
    assert_eq!(asked, [("Script".to_owned(), Some(program()))]);

    let provider_id = PROVIDER.into();
    h.req(Request::ForgetProgram { provider_id }).await.unwrap();
    assert_eq!(program_of(&h, PROVIDER).await, FOUND);
    let h = h.restart().await;
    assert_eq!(program_of(&h, PROVIDER).await, FOUND);
}

#[tokio::test]
async fn closing_the_dialog_or_picking_something_else_changes_nothing() {
    let h = Harness::new().await;
    choose(&h, Some(program())).await.unwrap();
    assert_eq!(choose(&h, None).await.unwrap(), None);
    let text = h.dir.join("notes.txt");
    std::fs::write(&text, "not a program").unwrap();
    let gone = h.dir.join("gone");
    let mut wrong = vec![h.dir.clone(), gone, "claude".into()];
    // Elsewhere every file counts as one that can be started.
    if cfg!(unix) {
        wrong.push(text);
    }
    for file in wrong {
        let refused = choose(&h, Some(file)).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
    }
    assert_eq!(program_of(&h, PROVIDER).await, chosen(&program()));
}

#[tokio::test]
async fn only_an_agent_with_a_program_can_get_another() {
    let h = Harness::new().await;
    let forget = |provider: &str| Request::ForgetProgram {
        provider_id: provider.into(),
    };
    for (provider, code) in [
        (OTHER_PROVIDER, ErrorCode::CapabilityDisabled),
        ("nobody", ErrorCode::NotFound),
    ] {
        for request in [asks(provider), forget(provider)] {
            assert_eq!(h.req(request).await.unwrap_err().code, code);
        }
    }
    assert!(h.setup_host.programs.lock().unwrap().is_empty());
}

#[tokio::test]
async fn one_dialog_is_open_at_a_time() {
    let h = Harness::new().await;
    h.setup_host.keeps_open.store(true, Ordering::SeqCst);
    let mut first = Box::pin(h.req(asks(PROVIDER)));
    // Goes as far as the dialog, which nobody answers.
    let waiting = tokio::time::timeout(Duration::from_millis(50), &mut first).await;
    assert!(waiting.is_err());
    assert_eq!(h.setup_host.programs.lock().unwrap().len(), 1);
    let provider_id = PROVIDER.into();
    for request in [asks(PROVIDER), Request::ForgetProgram { provider_id }] {
        assert_eq!(h.req(request).await.unwrap_err().code, ErrorCode::Busy);
    }
    drop(first);
    h.setup_host.keeps_open.store(false, Ordering::SeqCst);
    let picked = choose(&h, Some(program())).await.unwrap().unwrap();
    assert_eq!(picked.program, chosen(&program()));
}
