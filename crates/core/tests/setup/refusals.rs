//! What a save refuses.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;

#[tokio::test]
async fn copies_the_store_set_aside_cannot_be_opened_as_a_database() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let copy = h.dir.join("Mirno-Unreadable-20261222-090000000.sqlite3");
    rusqlite::Connection::open(&copy)
        .unwrap()
        .execute_batch("create table t (id integer)")
        .unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    #[cfg(windows)]
    let paths = [copy.clone()];
    #[cfg(unix)]
    let paths = {
        let (soft, hard) = (
            elsewhere.path().join("soft.db"),
            elsewhere.path().join("hard.db"),
        );
        std::os::unix::fs::symlink(&copy, &soft).unwrap();
        std::fs::hard_link(&copy, &hard).unwrap();
        [copy.clone(), soft, hard]
    };
    let sqlite = |path: &std::path::Path| {
        let mut d = draft(&p, "Fresh");
        d.endpoint = DraftEndpoint::Sqlite {
            path: path.to_string_lossy().into(),
        };
        d
    };
    for path in paths {
        assert!(
            save(&h, sqlite(&path), keep()).await.is_err(),
            "{} was accepted",
            path.display()
        );
    }
    // The same content in a file of the person's own is an ordinary database.
    let own = elsewhere.path().join("own.db");
    std::fs::copy(&copy, &own).unwrap();
    save(&h, sqlite(&own), keep()).await.unwrap();
}

#[tokio::test]
async fn the_service_refuses_what_the_form_should_never_send() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (first, _, _) = save(&h, draft(&p, "Taken"), keep()).await.unwrap();
    let own_file = h.dir.join("mirno.sqlite3");
    type Mutate = Box<dyn Fn(&mut ConnectionDraft)>;
    let pg = |f: fn(&mut DraftServer)| -> Mutate {
        Box::new(move |d: &mut ConnectionDraft| {
            if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
                f(server)
            }
        })
    };
    let cases: Vec<(&str, Mutate)> = vec![
        ("empty name", Box::new(|d| d.name = String::new())),
        ("long name", Box::new(|d| d.name = "x".repeat(81))),
        (
            "control char in name",
            Box::new(|d| d.name = "a\u{7}b".into()),
        ),
        ("duplicate name", Box::new(|d| d.name = "TAKEN".into())),
        ("empty host", pg(|s| s.host = String::new())),
        ("long host", pg(|s| s.host = "h".repeat(300))),
        ("host with space", pg(|s| s.host = "a b".into())),
        ("port zero", pg(|s| s.port = 0)),
        ("empty user", pg(|s| s.user = String::new())),
        ("control char in user", pg(|s| s.user = "a\nb".into())),
        ("system database", pg(|s| s.database = "template1".into())),
        ("pg_ schema", pg(|s| s.schema = Some("pg_catalog".into()))),
        (
            "information_schema",
            pg(|s| s.schema = Some("information_schema".into())),
        ),
        (
            "relative ca file",
            pg(|s| {
                s.tls = DraftTls::Verify {
                    ca_file: Some("ca.pem".into()),
                }
            }),
        ),
        (
            "bad fingerprint",
            pg(|s| {
                s.ssh = Some(DraftSsh {
                    host: "jump.test".into(),
                    port: 22,
                    user: "me".into(),
                    host_key: Some("SHA256:short".into()),
                    auth: DraftSshAuth::Agent,
                })
            }),
        ),
        (
            "restricted column with control char",
            Box::new(|d| {
                d.restricted_columns = vec![RestrictedColumn {
                    table: "t".into(),
                    column: "c\u{0}".into(),
                }]
            }),
        ),
        (
            "relative sqlite path",
            Box::new(|d| {
                d.endpoint = DraftEndpoint::Sqlite {
                    path: "data.db".into(),
                }
            }),
        ),
        (
            "mirno's own file",
            Box::new(move |d| {
                d.endpoint = DraftEndpoint::Sqlite {
                    path: own_file.to_string_lossy().into(),
                }
            }),
        ),
        (
            "unknown project",
            Box::new(|d| d.project_id = Some("prj_nope".into())),
        ),
    ];
    for (what, change) in cases {
        let mut d = draft(&p, "Fresh");
        change(&mut d);
        let result = save(&h, d, keep()).await;
        assert!(result.is_err(), "{what} was accepted");
    }
    let connections = connections_of(&h, &p).await;
    assert_eq!(connections.len(), 1);
    assert_eq!(connections[0].id, first.id);
}

#[tokio::test]
async fn a_saved_connection_keeps_its_engine() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let mut other = edit(&c, draft(&p, "A"));
    let DraftEndpoint::Postgres { server } = other.endpoint else {
        panic!("another engine")
    };
    other.endpoint = DraftEndpoint::Mysql { server };
    let error = save(&h, other, password(SENTINEL)).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(error.message.contains("engine"), "{}", error.message);
    let (kept, _) = load(&h, &c.id).await;
    assert!(matches!(kept.endpoint, DraftEndpoint::Postgres { .. }));
}

#[tokio::test]
async fn the_loopback_rule_is_a_report_step_and_a_save_refusal() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "Open");
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.tls = DraftTls::LoopbackOnly;
    }
    let report = check(&h, d.clone(), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Failed);
    let step = report
        .steps
        .iter()
        .find(|s| s.step == CheckStepKind::Transport)
        .unwrap();
    assert_eq!(step.status, StepStatus::Failed);
    assert!(h.connector.attempts.lock().unwrap().is_empty());
    assert!(save(&h, d.clone(), keep()).await.is_err());
    // A server elsewhere needs a choice of its own, and the report says what that means.
    let mut chosen = d.clone();
    if let DraftEndpoint::Postgres { server } = &mut chosen.endpoint {
        server.tls = DraftTls::Unencrypted;
    }
    let report = check(&h, chosen.clone(), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    let step = report
        .steps
        .iter()
        .find(|s| s.step == CheckStepKind::Transport)
        .unwrap();
    assert_eq!(step.status, StepStatus::Warning);
    assert!(step.message.contains("can read"), "{}", step.message);
    let (saved, _, _) = save(&h, chosen, keep()).await.unwrap();
    let (kept, _) = load(&h, &saved.id).await;
    let DraftEndpoint::Postgres { server } = kept.endpoint else {
        panic!("another engine")
    };
    assert_eq!(server.tls, DraftTls::Unencrypted);
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.host = "localhost".into();
    }
    add_server(&h, "localhost:5432");
    let report = check(&h, d, keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
}

/// The window and every dialog about a connection name its server with this text.
async fn shown_endpoint(h: &Harness, id: &ConnectionId) -> String {
    let Response::Bootstrap { connections, .. } = h.req(Request::Bootstrap).await.unwrap() else {
        panic!("another response")
    };
    let connection = connections.into_iter().find(|c| c.id == *id).unwrap();
    connection.endpoint
}

#[tokio::test]
async fn a_server_reached_unencrypted_is_named_so_wherever_it_is_shown() {
    const UNENCRYPTED: &str = "Unencrypted: db.test:5432";
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "Billing");
    d.environment = Environment::Production;
    let (protected, _, _) = save(&h, d.clone(), password(SENTINEL)).await.unwrap();
    assert_eq!(protected.endpoint, "db.test:5432");
    let mut chosen = edit(&protected, d);
    if let DraftEndpoint::Postgres { server } = &mut chosen.endpoint {
        server.tls = DraftTls::Unencrypted;
    }
    let (c, _, _) = save(&h, chosen, password(SENTINEL)).await.unwrap();
    assert_eq!(c.endpoint, UNENCRYPTED);
    // It comes from how the connection is made, not from a text that was kept beside it.
    rusqlite::Connection::open(h.dir.join("mirno.sqlite3"))
        .unwrap()
        .execute("UPDATE connections SET endpoint_label = 'db.test:5432'", [])
        .unwrap();
    let h = h.restart().await;
    assert_eq!(shown_endpoint(&h, &c.id).await, UNENCRYPTED);
    let connection_id = c.id.clone();
    call(&h, SetupRequest::RemoveConnection { connection_id })
        .await
        .unwrap();
    let removals = h.confirm.removals.lock().unwrap();
    assert_eq!(removals.last().unwrap().endpoint_label, UNENCRYPTED);
}
