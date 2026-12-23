#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use chrono::{DateTime, Duration, Utc};
use mirno_contracts::{
    Actor, ClientId, ClientSessionId, ConnectionId, ErrorCode, Grant, GrantAction, GrantId,
    NextAction, ProjectId, TableRef, Target, ThreadId,
};
use mirno_policy::authorize;

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-06-01T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn stamp(offset: Duration) -> String {
    (now() + offset).to_rfc3339()
}

fn agent(thread: &str) -> Actor {
    Actor::Agent {
        provider_id: "provider".into(),
        thread_id: ThreadId::from(thread),
    }
}

fn client(id: &str) -> Actor {
    Actor::ExternalClient {
        client_id: ClientId::from(id),
        session_id: ClientSessionId::from("cse_1"),
        name: "Editor".into(),
    }
}

fn target() -> Target {
    Target {
        project_id: ProjectId::from("prj_1"),
        connection_id: ConnectionId::from("con_1"),
        revision: 3,
        database: "app".into(),
        schema: None,
    }
}

fn table(schema: &str, name: &str) -> TableRef {
    TableRef {
        schema: schema.into(),
        name: name.into(),
    }
}

fn grant(actor: Actor) -> Grant {
    Grant {
        id: GrantId::from("grt_1"),
        actor,
        project_id: ProjectId::from("prj_1"),
        connection_id: ConnectionId::from("con_1"),
        revision: 3,
        actions: vec![GrantAction::RunQuery],
        tables: vec![],
        denied_columns: vec![],
        created_at: stamp(Duration::hours(-1)),
        expires_at: stamp(Duration::hours(1)),
        revoked_at: None,
    }
}

fn check(
    actor: &Actor,
    tables: &[TableRef],
    columns: &[&str],
    grants: &[Grant],
) -> Result<(), mirno_contracts::ServiceError> {
    let columns: Vec<String> = columns.iter().map(|c| (*c).to_owned()).collect();
    authorize(
        actor,
        &target(),
        GrantAction::RunQuery,
        tables,
        &columns,
        grants,
        now(),
    )
}

fn denied(
    result: Result<(), mirno_contracts::ServiceError>,
    code: ErrorCode,
) -> mirno_contracts::ServiceError {
    let error = result.expect_err("should be refused");
    assert_eq!(error.code, code, "{}", error.message);
    assert!(error.message.ends_with('.'));
    error
}

#[test]
fn people_read_without_a_grant() {
    assert!(check(&Actor::Person, &[table("", "users")], &["id"], &[]).is_ok());
    for action in [
        GrantAction::ReadMetadata,
        GrantAction::RunQuery,
        GrantAction::ShowInHost,
    ] {
        assert!(authorize(&Actor::Person, &target(), action, &[], &[], &[], now()).is_ok());
    }
}

#[test]
fn agents_and_clients_need_a_grant() {
    for actor in [agent("thr_1"), client("cli_1")] {
        let error = denied(check(&actor, &[], &[], &[]), ErrorCode::GrantRequired);
        assert_eq!(error.next_action, Some(NextAction::RequestAccess));
        assert!(check(&actor, &[], &[], &[grant(actor.clone())]).is_ok());
    }
}

#[test]
fn the_actor_must_match_exactly() {
    let granted = agent("thr_1");
    let grants = [grant(granted.clone())];
    denied(
        check(&agent("thr_2"), &[], &[], &grants),
        ErrorCode::GrantRequired,
    );
    denied(
        check(&client("cli_1"), &[], &[], &grants),
        ErrorCode::GrantRequired,
    );
    denied(
        check(&Actor::Person, &[], &[], &[]).and(Err(mirno_contracts::ServiceError::new(
            ErrorCode::GrantRequired,
            "x.",
        ))),
        ErrorCode::GrantRequired,
    );
    let other_provider = Actor::Agent {
        provider_id: "other".into(),
        thread_id: ThreadId::from("thr_1"),
    };
    denied(
        check(&other_provider, &[], &[], &grants),
        ErrorCode::GrantRequired,
    );
    let next_session = Actor::ExternalClient {
        client_id: ClientId::from("cli_1"),
        session_id: ClientSessionId::from("cse_2"),
        name: "Editor".into(),
    };
    for other in [next_session, client("cli_2")] {
        denied(
            check(&other, &[], &[], &[grant(client("cli_1"))]),
            ErrorCode::GrantRequired,
        );
    }
}

#[test]
fn project_connection_revision_and_action_must_match() {
    let actor = agent("thr_1");
    let mut other_project = grant(actor.clone());
    other_project.project_id = ProjectId::from("prj_2");
    denied(
        check(&actor, &[], &[], &[other_project]),
        ErrorCode::GrantRequired,
    );

    let mut other_connection = grant(actor.clone());
    other_connection.connection_id = ConnectionId::from("con_2");
    denied(
        check(&actor, &[], &[], &[other_connection]),
        ErrorCode::GrantRequired,
    );

    let mut older = grant(actor.clone());
    older.revision = 2;
    let error = denied(check(&actor, &[], &[], &[older]), ErrorCode::GrantRequired);
    assert!(error.message.contains("revision"), "{}", error.message);

    let mut metadata_only = grant(actor.clone());
    metadata_only.actions = vec![GrantAction::ReadMetadata];
    denied(
        check(&actor, &[], &[], &[metadata_only.clone()]),
        ErrorCode::GrantRequired,
    );
    assert!(
        authorize(
            &actor,
            &target(),
            GrantAction::ReadMetadata,
            &[],
            &[],
            &[metadata_only],
            now()
        )
        .is_ok()
    );

    let mut share_only = grant(actor.clone());
    share_only.actions = vec![GrantAction::ShareWithProvider];
    denied(
        check(&actor, &[], &[], &[share_only]),
        ErrorCode::GrantRequired,
    );
}

#[test]
fn revoked_and_expired_grants_do_not_count() {
    let actor = agent("thr_1");
    let mut revoked = grant(actor.clone());
    revoked.revoked_at = Some(stamp(Duration::minutes(-5)));
    let error = denied(
        check(&actor, &[], &[], &[revoked.clone()]),
        ErrorCode::GrantRequired,
    );
    assert!(error.message.contains("revoked"), "{}", error.message);

    let mut expired = grant(actor.clone());
    expired.expires_at = stamp(Duration::seconds(-1));
    let error = denied(
        check(&actor, &[], &[], &[expired.clone()]),
        ErrorCode::GrantExpired,
    );
    assert_eq!(error.next_action, Some(NextAction::RequestAccess));

    let mut at_the_moment = grant(actor.clone());
    at_the_moment.expires_at = stamp(Duration::zero());
    denied(
        check(&actor, &[], &[], &[at_the_moment]),
        ErrorCode::GrantExpired,
    );

    let mut unreadable = grant(actor.clone());
    unreadable.expires_at = "not a date".into();
    denied(
        check(&actor, &[], &[], &[unreadable]),
        ErrorCode::GrantExpired,
    );

    let mut both = grant(actor.clone());
    both.revoked_at = Some(stamp(Duration::minutes(-5)));
    both.expires_at = stamp(Duration::seconds(-1));
    // A live grant next to dead ones is what counts.
    assert!(
        check(
            &actor,
            &[],
            &[],
            &[revoked, expired, both, grant(actor.clone())]
        )
        .is_ok()
    );
}

#[test]
fn offsets_in_expiry_are_honoured() {
    let actor = agent("thr_1");
    let mut shifted = grant(actor.clone());
    // 12:30 at +01:00 is 11:30 UTC, which is already past.
    shifted.expires_at = "2026-06-01T12:30:00+01:00".into();
    denied(check(&actor, &[], &[], &[shifted]), ErrorCode::GrantExpired);
}

#[test]
fn tables_must_be_covered_when_the_grant_lists_any() {
    let actor = agent("thr_1");
    let mut g = grant(actor.clone());
    g.tables = vec![table("public", "orders"), table("public", "users")];
    let grants = [g];
    assert!(check(&actor, &[table("public", "orders")], &[], &grants).is_ok());
    assert!(
        check(
            &actor,
            &[table("public", "orders"), table("public", "users")],
            &[],
            &grants
        )
        .is_ok()
    );
    denied(
        check(&actor, &[table("", "orders")], &[], &grants),
        ErrorCode::PermissionDenied,
    );
    denied(
        check(&actor, &[table("PUBLIC", "Orders")], &[], &grants),
        ErrorCode::PermissionDenied,
    );
    let error = denied(
        check(&actor, &[table("public", "payments")], &[], &grants),
        ErrorCode::PermissionDenied,
    );
    assert!(error.message.contains("payments"));
    assert_eq!(error.next_action, Some(NextAction::RequestAccess));
    denied(
        check(&actor, &[table("other", "orders")], &[], &grants),
        ErrorCode::PermissionDenied,
    );
    denied(
        check(
            &actor,
            &[table("public", "orders"), table("", "payments")],
            &[],
            &grants,
        ),
        ErrorCode::PermissionDenied,
    );
    assert!(
        check(&actor, &[], &[], &grants).is_ok(),
        "a query with no table needs none"
    );
}

#[test]
fn empty_table_list_means_every_table() {
    let actor = agent("thr_1");
    assert!(
        check(
            &actor,
            &[table("secret", "anything")],
            &["x"],
            &[grant(actor.clone())]
        )
        .is_ok()
    );
}

#[test]
fn an_unqualified_name_must_not_be_ambiguous() {
    let actor = agent("thr_1");
    let mut g = grant(actor.clone());
    g.tables = vec![table("public", "users"), table("audit", "users")];
    let grants = [g];
    denied(
        check(&actor, &[table("", "users")], &[], &grants),
        ErrorCode::PermissionDenied,
    );
    assert!(check(&actor, &[table("audit", "users")], &[], &grants).is_ok());

    // With a default schema on the connection the name resolves to that one.
    let mut with_schema = target();
    with_schema.schema = Some("public".into());
    let result = authorize(
        &actor,
        &with_schema,
        GrantAction::RunQuery,
        &[table("", "users")],
        &[],
        &grants,
        now(),
    );
    assert!(result.is_ok());

    // The same name listed twice in one schema is still one table.
    let mut duplicated = grant(actor.clone());
    duplicated.tables = vec![table("public", "users"), table("public", "users")];
    assert!(check(&actor, &[table("public", "users")], &[], &[duplicated]).is_ok());
}

#[test]
fn a_grant_without_schema_covers_the_default_schema_only() {
    let actor = agent("thr_1");
    let mut g = grant(actor.clone());
    g.tables = vec![table("", "users")];
    let grants = [g];
    assert!(check(&actor, &[table("", "users")], &[], &grants).is_ok());
    denied(
        check(&actor, &[table("other", "users")], &[], &grants),
        ErrorCode::PermissionDenied,
    );
    let mut with_schema = target();
    with_schema.schema = Some("main".into());
    let covered = |schema: &str| {
        authorize(
            &actor,
            &with_schema,
            GrantAction::RunQuery,
            &[table(schema, "users")],
            &[],
            &grants,
            now(),
        )
    };
    assert!(covered("main").is_ok());
    assert!(covered("other").is_err());
}

#[test]
fn denied_columns_are_refused() {
    let actor = agent("thr_1");
    let mut g = grant(actor.clone());
    g.denied_columns = vec!["ssn".into(), "Users.Card_Number".into()];
    let grants = [g];
    assert!(check(&actor, &[], &["id", "name"], &grants).is_ok());
    let error = denied(
        check(&actor, &[], &["id", "ssn"], &grants),
        ErrorCode::PermissionDenied,
    );
    assert!(error.message.contains("ssn"));
    assert_eq!(error.next_action, Some(NextAction::EditSql));
    denied(
        check(&actor, &[], &["SSN"], &grants),
        ErrorCode::PermissionDenied,
    );
    denied(
        check(&actor, &[], &["card_number"], &grants),
        ErrorCode::PermissionDenied,
    );
}

#[test]
fn a_wildcard_is_refused_when_any_column_is_denied() {
    let actor = agent("thr_1");
    let mut g = grant(actor.clone());
    g.denied_columns = vec!["ssn".into()];
    let error = denied(
        check(&actor, &[table("", "users")], &["*"], &[g]),
        ErrorCode::PermissionDenied,
    );
    assert!(error.message.contains("SELECT *"));
    assert_eq!(error.next_action, Some(NextAction::EditSql));
    // With nothing denied a wildcard is fine.
    assert!(
        check(
            &actor,
            &[table("", "users")],
            &["*"],
            &[grant(actor.clone())]
        )
        .is_ok()
    );
}

#[test]
fn only_the_matching_grant_decides() {
    let actor = agent("thr_1");
    let mut narrow = grant(actor.clone());
    narrow.tables = vec![table("", "orders")];
    let mut wide = grant(actor.clone());
    wide.id = GrantId::from("grt_2");
    wide.denied_columns = vec!["ssn".into()];
    let grants = [narrow, wide];
    // The narrow grant covers orders; the wide one covers everything but ssn.
    assert!(check(&actor, &[table("", "orders")], &["id"], &grants).is_ok());
    assert!(check(&actor, &[table("", "users")], &["id"], &grants).is_ok());
    // No single grant allows users.ssn.
    denied(
        check(&actor, &[table("", "users")], &["ssn"], &grants),
        ErrorCode::PermissionDenied,
    );
    // Another actor's grants never help.
    denied(
        check(&agent("thr_9"), &[], &[], &grants),
        ErrorCode::GrantRequired,
    );
}

#[test]
fn messages_do_not_echo_odd_names() {
    let actor = agent("thr_1");
    let mut g = grant(actor.clone());
    g.tables = vec![table("", "orders")];
    let error = denied(
        check(&actor, &[table("", "x\n'; DROP TABLE y; --")], &[], &[g]),
        ErrorCode::PermissionDenied,
    );
    assert!(
        !error.message.contains('\n') && !error.message.contains(';'),
        "{}",
        error.message
    );
}

#[test]
fn a_grant_is_in_force_between_its_start_and_its_end_unless_revoked() {
    let live = grant(agent("thr_1"));
    assert!(mirno_policy::grant_in_force(&live, now()));
    let mut revoked = live.clone();
    revoked.revoked_at = Some(stamp(Duration::minutes(-5)));
    let mut expired = live.clone();
    expired.expires_at = stamp(Duration::seconds(-1));
    let mut ahead = live.clone();
    ahead.created_at = stamp(Duration::seconds(1));
    let mut unreadable = live;
    unreadable.expires_at = "soon".into();
    for grant in [revoked, expired, ahead, unreadable] {
        assert!(!mirno_policy::grant_in_force(&grant, now()));
    }
}
