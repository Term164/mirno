//! What the host does for the setup window.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;

#[tokio::test]
async fn opening_setup_asks_the_host_and_choosing_a_file_returns_a_path_only() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let Response::OpenSetup = h
        .req(Request::OpenSetup {
            project_id: Some(p.clone()),
            connection_id: None,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(h.setup_host.opened.lock().unwrap().len(), 1);
    let error = h
        .req(Request::OpenSetup {
            project_id: None,
            connection_id: Some(PROD.into()),
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    h.setup_host
        .chosen
        .lock()
        .unwrap()
        .push_back(Some("/tmp/x.pem".into()));
    let SetupResponse::ChooseFile { path } = call(
        &h,
        SetupRequest::ChooseFile {
            purpose: FilePurpose::CaFile,
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert_eq!(path.as_deref(), Some("/tmp/x.pem"));
    let SetupResponse::ChooseFile { path } = call(
        &h,
        SetupRequest::ChooseFile {
            purpose: FilePurpose::CaFile,
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert_eq!(path, None);
}

#[tokio::test]
async fn an_incompatible_protocol_is_refused_before_anything_is_read() {
    let h = Harness::new().await;
    let answer = h
        .setup
        .handle(SetupRequestEnvelope {
            protocol: PROTOCOL_VERSION + 1,
            request_id: "x".into(),
            request: SetupRequest::CreateProject {
                name: "Nope".into(),
            },
        })
        .await;
    let SetupOutcome::Error { error } = answer.outcome else {
        panic!()
    };
    assert_eq!(error.code, ErrorCode::UnsupportedProtocol);
}
