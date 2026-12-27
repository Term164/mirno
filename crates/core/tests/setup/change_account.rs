//! The account for changes: kept apart from the one that reads, and never needed to read.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use mirno_core::{SecretKey, SecretKind, SecretStore, unseal};
use mirno_drivers::{DriverError, WriteRights};

const CHANGE: &str = "S3ntinel-ch-90b2c6fa";

fn with_account(project: &ProjectId, user: &str) -> ConnectionDraft {
    let mut d = draft(project, "Billing");
    set_account(&mut d, Some(user));
    d
}

fn set_account(d: &mut ConnectionDraft, user: Option<&str>) {
    let (DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server }) = &mut d.endpoint
    else {
        panic!()
    };
    server.change_user = user.map(str::to_owned);
}

fn both() -> DraftSecrets {
    DraftSecrets {
        change_password: SecretChange::Set {
            value: SecretText::new(CHANGE),
        },
        ..password(SENTINEL)
    }
}

/// Why the connection does not change data, once it is connected.
async fn reason(h: &Harness, id: &ConnectionId) -> Option<String> {
    let request = Request::GetCatalog {
        connection_id: id.clone(),
        refresh: true,
    };
    h.req(request).await.unwrap();
    let Response::Bootstrap { connections, .. } = h.req(Request::Bootstrap).await.unwrap() else {
        panic!()
    };
    let connection = connections.into_iter().find(|c| c.id == *id).unwrap();
    let writes = &connection.capabilities.transactional_writes;
    writes.reason().map(str::to_owned)
}

fn stored(h: &Harness, id: &ConnectionId, kind: SecretKind) -> Option<String> {
    let sealed = h.secrets.get(&SecretKey::new(id, kind)).unwrap()?;
    Some(unseal(&sealed).unwrap().1.expose().to_owned())
}

#[tokio::test]
async fn its_password_is_kept_apart_and_never_used_to_read() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.writes.lock().unwrap() = Capability::Available;
    let p = project(&h, "Mine").await;
    let (c, states, _) = save(&h, with_account(&p, "writer"), both()).await.unwrap();
    assert_eq!(states.change_password, SecretState::Stored);
    assert_eq!(
        stored(&h, &c.id, SecretKind::Password).as_deref(),
        Some(SENTINEL)
    );
    assert_eq!(
        stored(&h, &c.id, SecretKind::ChangePassword).as_deref(),
        Some(CHANGE)
    );
    assert_eq!(reason(&h, &c.id).await, None);
    let report = check(&h, edit(&c, with_account(&p, "writer")), keep()).await;
    let step = report.steps.last().unwrap();
    assert_eq!(
        (step.step, step.status),
        (CheckStepKind::ChangeAccount, StepStatus::Passed)
    );
    assert_eq!(
        *h.connector.change_checks.lock().unwrap(),
        [("writer".to_owned(), Some(CHANGE.to_owned()))]
    );
    let attempts = h.connector.attempts.lock().unwrap().clone();
    assert!(!attempts.is_empty());
    assert!(
        attempts
            .iter()
            .all(|(_, _, used)| used.as_deref() == Some(SENTINEL))
    );
    let (loaded, _) = load(&h, &c.id).await;
    assert!(!format!("{loaded:?} {report:?}").contains(CHANGE));
    for file in files_under(&h.dir) {
        let bytes = std::fs::read(&file).unwrap();
        let found = bytes
            .windows(CHANGE.len())
            .any(|part| part == CHANGE.as_bytes());
        assert!(!found, "{}", file.display());
    }
}

#[tokio::test]
async fn without_one_a_server_connection_only_reads_and_says_what_to_do() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.writes.lock().unwrap() = Capability::Available;
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "Billing"), password(SENTINEL))
        .await
        .unwrap();
    let why = reason(&h, &c.id).await.unwrap();
    assert!(why.contains("add an account for changes"), "{why}");
    // What the server cannot do is said first.
    let copy = add_server(&h, "copy.test:5432");
    *copy.writes.lock().unwrap() = Capability::disabled("This server is a copy.");
    let mut d = draft(&p, "Copy");
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.host = "copy.test".into();
    }
    let (c, _, _) = save(&h, d, password(SENTINEL)).await.unwrap();
    assert_eq!(
        reason(&h, &c.id).await.as_deref(),
        Some("This server is a copy.")
    );
}

#[tokio::test]
async fn a_password_that_is_gone_stops_changes_but_not_reading() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.writes.lock().unwrap() = Capability::Available;
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, with_account(&p, "writer"), both()).await.unwrap();
    h.secrets
        .delete(&SecretKey::new(&c.id, SecretKind::ChangePassword))
        .unwrap();
    let h = h.restart().await;
    let why = reason(&h, &c.id).await.unwrap();
    assert!(why.contains("is not stored"), "{why}");
    let (_, states) = load(&h, &c.id).await;
    assert_eq!(
        (states.password, states.change_password),
        (SecretState::Stored, SecretState::Missing)
    );
}

#[tokio::test]
async fn its_password_belongs_to_one_user_on_one_server() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, with_account(&p, "writer"), both()).await.unwrap();
    // Another user for changes. The password for reading stays good.
    let error = save(&h, edit(&c, with_account(&p, "other")), keep())
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ChangePasswordNeeded);
    // Another server needs both, so the password for changes alone is not enough to move.
    let mut moved = edit(&c, with_account(&p, "writer"));
    if let DraftEndpoint::Postgres { server } = &mut moved.endpoint {
        server.host = "evil.test".into();
    }
    let read_only_again = password(SENTINEL);
    let error = save(&h, moved, read_only_again).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ChangePasswordNeeded);
    // An entry that was made for the other account is not used, even under this name.
    let sealed = h
        .secrets
        .get(&SecretKey::new(&c.id, SecretKind::Password))
        .unwrap()
        .unwrap();
    h.secrets
        .set(&SecretKey::new(&c.id, SecretKind::ChangePassword), &sealed)
        .unwrap();
    let (_, states) = load(&h, &c.id).await;
    assert_eq!(states.change_password, SecretState::Missing);
}

#[tokio::test]
async fn adding_and_removing_one_starts_a_new_revision_and_leaves_no_password() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "Billing"), password(SENTINEL))
        .await
        .unwrap();
    let only_change = DraftSecrets {
        password: SecretChange::Keep,
        ..both()
    };
    let (c, _, changed) = save(&h, edit(&c, with_account(&p, "writer")), only_change)
        .await
        .unwrap();
    assert!(changed);
    assert_eq!(h.secrets.len(), 2);
    let clear = DraftSecrets {
        change_password: SecretChange::Clear,
        ..keep()
    };
    let (c, states, changed) = save(&h, edit(&c, draft(&p, "Billing")), clear)
        .await
        .unwrap();
    assert!(changed);
    assert_eq!(states.change_password, SecretState::NotSet);
    assert_eq!(h.secrets.len(), 1);
    // Removing the connection takes both passwords with it.
    let (c, _, _) = save(&h, edit(&c, with_account(&p, "writer")), both())
        .await
        .unwrap();
    assert_eq!(h.secrets.len(), 2);
    let connection_id = c.id;
    call(&h, SetupRequest::RemoveConnection { connection_id })
        .await
        .unwrap();
    assert!(h.secrets.is_empty());
}

#[tokio::test]
async fn it_must_be_another_account_on_either_server() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let error = save(&h, with_account(&p, " reader "), both())
        .await
        .unwrap_err();
    assert!(error.message.contains("another one"), "{error:?}");
    let mut d = with_account(&p, " reader ");
    if let DraftEndpoint::Postgres { server } = d.endpoint.clone() {
        d.endpoint = DraftEndpoint::Mysql { server };
    }
    let error = save(&h, d.clone(), both()).await.unwrap_err();
    assert!(error.message.contains("another one"), "{error:?}");
    // A password without an account has nothing to belong to.
    set_account(&mut d, Some("  "));
    let error = save(&h, d, both()).await.unwrap_err();
    assert!(error.message.contains("takes no"), "{error:?}");
}

#[tokio::test]
async fn an_account_that_does_not_fit_is_a_warning_because_reading_still_works() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    *h.connector.change_refusal.lock().unwrap() = Some(DriverError::new(
        ErrorCode::CapabilityDisabled,
        "This account owns objects.",
    ));
    let report = check(&h, with_account(&p, "writer"), both()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    let step = report.steps.last().unwrap();
    assert_eq!(step.status, StepStatus::Warning);
    assert!(step.message.contains("owns objects"), "{}", step.message);
}

/// A connection that restricts `people.email`, where another schema has a table of that name too,
/// and a change on it whose text reads that column.
async fn reads_a_restricted_column_elsewhere(h: &Harness, db: &FakeDb) -> ProposalId {
    *db.writes.lock().unwrap() = Capability::Available;
    *db.catalog.lock().unwrap() = ["public", "archive"]
        .map(|schema| CatalogTable {
            has_restricted_columns: false,
            schema: schema.into(),
            name: "people".into(),
            kind: RelationKind::Table,
            columns: vec![column("id", "INTEGER"), column("email", "TEXT")],
            indexes: vec![],
            foreign_keys: vec![],
            triggers: vec![],
            checks: Vec::new(),
            approximate_rows: None,
            comment: None,
        })
        .into();
    let p = project(h, "Mine").await;
    let mut d = with_account(&p, "writer");
    d.restricted_columns = vec![RestrictedColumn {
        table: "people".into(),
        column: "email".into(),
    }];
    let (c, _, _) = save(h, d, both()).await.unwrap();
    let request = Request::DraftChange {
        connection_id: c.id,
        title: "Copy".into(),
        sql: "UPDATE archive.people SET name = email WHERE id = 1".into(),
    };
    match h.req(request).await.unwrap() {
        Response::DraftChange { proposal } => proposal.id,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_change_knows_the_restricted_columns_of_every_schema_before_anything_else_ran() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let proposal_id = reads_a_restricted_column_elsewhere(&h, &db).await;
    // Nothing has asked for the table definitions since the start.
    let h = h.restart().await;
    db.scopes.lock().unwrap().clear();
    h.review(ReviewRequest::Preview { proposal_id })
        .await
        .unwrap();
    let scopes = db.scopes.lock().unwrap().clone();
    let denied: Vec<String> = scopes[0]
        .denied_columns
        .iter()
        .filter_map(|denied| {
            Some(format!(
                "{}.{}",
                denied.table.as_ref()?.schema,
                denied.column
            ))
        })
        .collect();
    assert_eq!(denied, ["public.email", "archive.email"]);
}

#[tokio::test]
async fn a_change_is_not_looked_up_when_the_restricted_columns_cannot_be_placed() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let proposal_id = reads_a_restricted_column_elsewhere(&h, &db).await;
    let h = h.restart().await;
    db.scopes.lock().unwrap().clear();
    *db.catalog_failure.lock().unwrap() = Some(DriverError::new(
        ErrorCode::TimedOut,
        "The server took too long.",
    ));
    let error = h
        .review(ReviewRequest::Preview { proposal_id })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::TimedOut);
    assert!(db.scopes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn it_may_add_and_delete_rows_only_on_a_local_connection() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.writes.lock().unwrap() = Capability::Available;
    let p = project(&h, "Mine").await;
    for (environment, rights) in [
        (Environment::Local, WriteRights::EveryRow),
        (Environment::Sandbox, WriteRights::UpdateRows),
        (Environment::ProductionDump, WriteRights::UpdateRows),
        (Environment::Production, WriteRights::UpdateRows),
        (Environment::Unclassified, WriteRights::UpdateRows),
    ] {
        let mut d = with_account(&p, "writer");
        d.environment = environment;
        check(&h, d, both()).await;
        assert_eq!(
            h.connector.change_rights.lock().unwrap().take(),
            Some(rights),
            "{environment:?}"
        );
    }
}
