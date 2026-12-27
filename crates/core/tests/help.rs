//! The update check, the problem report and the places a window can open.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::*;
use mirno_contracts::*;

async fn with_public_pages(public: bool) -> Harness {
    Harness::build(None, |options| options.repository.public = public, false).await
}

async fn update(h: &Harness) -> UpdateCheck {
    match h.req(Request::CheckForUpdate).await.unwrap() {
        Response::CheckForUpdate { update } => update,
        other => panic!("{other:?}"),
    }
}

async fn report(h: &Harness) -> String {
    match h.req(Request::GetProblemReport).await.unwrap() {
        Response::GetProblemReport { report } => report,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn only_a_newer_release_is_an_update() {
    let h = with_public_pages(true).await;
    assert_eq!(update(&h).await, UpdateCheck::Newest);
    // The harness runs as version 1.2.3.
    for (newest, newer) in [
        ("1.2.3", false),
        ("1.2.2", false),
        ("1.2.3-beta.1", false),
        ("1.2.4", true),
        ("1.10.0", true),
    ] {
        *h.help.newest.lock().unwrap() = Some(newest);
        let expected = if newer {
            UpdateCheck::Available {
                version: newest.into(),
            }
        } else {
            UpdateCheck::Newest
        };
        assert_eq!(update(&h).await, expected, "{newest}");
    }
}

#[tokio::test]
async fn nothing_leads_to_pages_that_are_not_public() {
    let h = with_public_pages(false).await;
    let refused = h.req(Request::CheckForUpdate).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::CapabilityDisabled);
    for place in [HelpPlace::Guide, HelpPlace::Releases, HelpPlace::Problem] {
        let refused = h.req(Request::OpenHelp { place }).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::CapabilityDisabled);
    }
    let place = HelpPlace::LogFile;
    h.req(Request::OpenHelp { place }).await.unwrap();
    assert_eq!(*h.help.opened.lock().unwrap(), [HelpPlace::LogFile]);
}

#[tokio::test]
async fn a_report_names_versions_and_no_connection_project_or_folder() {
    let h = with_public_pages(false).await;
    let connection_id = PROD.into();
    h.req(Request::Connect { connection_id }).await.unwrap();
    let text = report(&h).await;
    for part in [
        "Mirno 1.2.3\n",
        "System: Test system 1\n",
        "Script: ",
        "line 0\n",
    ] {
        assert!(text.contains(part), "{part} is missing:\n{text}");
    }
    assert!(!text.contains(h.dir.to_str().unwrap()), "{text}");
    let Response::Bootstrap {
        projects,
        connections,
        ..
    } = h.req(Request::Bootstrap).await.unwrap()
    else {
        panic!()
    };
    let before_log = text.split("\nLog:").next().unwrap();
    for name in projects
        .iter()
        .map(|p| p.name.clone())
        .chain(connections.iter().map(|c| c.name.clone()))
    {
        // The projects of the harness are called "Test" and "Alpha".
        let named = before_log.replace("Test system", "").contains(&name);
        assert!(!named, "{name} is in the report:\n{text}");
    }
}

#[tokio::test]
async fn the_menu_bar_reaches_the_window() {
    let mut h = Harness::new().await;
    h.service.menu(MenuAction::ReportProblem).await;
    let wait = async {
        loop {
            if let Some(ServiceEvent::Menu { action }) = h.rx.recv().await {
                return action;
            }
        }
    };
    let action = tokio::time::timeout(std::time::Duration::from_secs(5), wait).await;
    assert_eq!(action.unwrap(), MenuAction::ReportProblem);
}
