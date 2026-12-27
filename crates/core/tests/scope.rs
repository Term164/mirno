#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
mod common;
use common::*;
use mirno_contracts::*;
use std::time::Duration;

fn describe(connection: &str, table: &str) -> ToolCall {
    ToolCall::DescribeTable {
        connection_id: connection.into(),
        schema: None,
        table: table.into(),
    }
}

async fn allow(h: &mut Harness, denied: &[&str]) -> Grant {
    let request = next_access_request(&mut h.rx).await;
    let Response::ResolveAccess { grant: Some(grant) } = h
        .req(Request::ResolveAccess {
            access_request_id: request.id,
            allow: true,
            denied_columns: denied.iter().map(|d| (*d).to_owned()).collect(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    grant
}

#[tokio::test]
async fn a_schema_search_says_when_it_does_not_show_everything() {
    let h = Harness::new().await;
    let table = h.db(LOCAL).catalog.lock().unwrap()[0].clone();
    *h.db(LOCAL).catalog.lock().unwrap() = (0..40)
        .map(|i| CatalogTable {
            has_restricted_columns: false,
            name: format!("order_{i:02}"),
            ..table.clone()
        })
        .collect();
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let search = |query: &str| {
        host.call(ToolCall::SearchSchema {
            connection_id: LOCAL.into(),
            query: query.into(),
        })
    };
    let all = search("order").await.unwrap().text;
    assert!(all.contains("Showing 25 of 40 matching tables."), "{all}");
    let few = search("order_1").await.unwrap().text;
    assert!(!few.contains("Showing"), "{few}");
}

fn give_functions(h: &Harness, connection: &str) {
    h.db(connection).objects.lock().unwrap().routines = ["record_change", "SENTINEL_fn"]
        .map(|name| CatalogRoutine {
            schema: "main".into(),
            name: name.into(),
            kind: RoutineKind::Function,
            arguments: "SENTINEL_argument text".into(),
            returns: Some("trigger".into()),
            language: Some("plpgsql".into()),
            comment: Some("SENTINEL_comment".into()),
        })
        .to_vec();
    for table in h.db(connection).catalog.lock().unwrap().iter_mut() {
        table.checks.push(CatalogCheck {
            name: None,
            condition: "recovery_code <> 'SENTINEL_check'".into(),
        });
    }
}

#[tokio::test]
async fn an_agent_reads_the_names_of_functions_and_nothing_else_of_them() {
    let h = Harness::new().await;
    give_functions(&h, LOCAL);
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let search = |query: &str| {
        host.call(ToolCall::SearchSchema {
            connection_id: LOCAL.into(),
            query: query.into(),
        })
    };
    let all = search("").await.unwrap().text;
    assert!(all.contains("record_change"), "{all}");
    for hidden in ["SENTINEL_argument", "SENTINEL_comment", "SENTINEL_check"] {
        assert!(!all.contains(hidden), "{all}");
    }
    let some = search("record").await.unwrap().text;
    assert!(some.contains("record_change") && !some.contains("SENTINEL"));
}

#[tokio::test]
async fn a_table_limited_grant_does_not_name_functions() {
    let mut h = Harness::new().await;
    give_functions(&h, PROD);
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, describe(PROD, "events"));
    allow(&mut h, &[]).await;
    let described = call.await.unwrap().unwrap();
    assert!(!described.text.contains("SENTINEL"), "{}", described.text);
    let found = host
        .call(ToolCall::SearchSchema {
            connection_id: PROD.into(),
            query: "".into(),
        })
        .await
        .unwrap();
    assert!(found.text.contains("events"));
    assert!(!found.text.contains("record_change"), "{}", found.text);
}

#[tokio::test]
async fn a_person_reads_a_definition_and_hears_when_there_is_none() {
    let h = Harness::new().await;
    let view = DefinedObject::View {
        schema: "main".into(),
        name: "v_accounts".into(),
    };
    let long = "é".repeat(defaults().limits.definition_max_bytes);
    *h.db(LOCAL).definitions.lock().unwrap() = vec![(view.clone(), long)];
    let read = async |object: DefinedObject| {
        let request = Request::GetDefinition {
            connection_id: LOCAL.into(),
            object,
        };
        match h.req(request).await.unwrap() {
            Response::GetDefinition { definition } => definition,
            other => panic!("{other:?}"),
        }
    };
    let found = read(view).await;
    assert!(found.truncated, "a very long one is cut");
    assert!(found.sql.unwrap().len() <= defaults().limits.definition_max_bytes);
    let gone = read(DefinedObject::Trigger {
        schema: "main".into(),
        table: "events".into(),
        name: "gone".into(),
    })
    .await;
    assert_eq!((gone.sql, gone.truncated), (None, false));
}

fn map_of(connection: &str, tables: &[&str]) -> ToolCall {
    ToolCall::ShowRelationships {
        connection_id: connection.into(),
        tables: tables
            .iter()
            .map(|name| TableRef {
                schema: String::new(),
                name: (*name).to_owned(),
            })
            .collect(),
    }
}

/// The sample definitions have no foreign key of their own.
fn connect_events(h: &Harness, connection: &str) {
    for table in h.db(connection).catalog.lock().unwrap().iter_mut() {
        if table.name == "events" {
            table.foreign_keys = vec![CatalogForeignKey {
                columns: vec!["account_id".into()],
                referenced_table: "accounts".into(),
                referenced_columns: vec!["id".into()],
            }];
        }
    }
}

#[tokio::test]
async fn a_map_starts_at_a_table_and_holds_the_ones_next_to_it() {
    let h = Harness::new().await;
    connect_events(&h, LOCAL);
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let found = host.call(map_of(LOCAL, &["accounts"])).await.unwrap();
    assert!(
        found.text.contains(
            "\"main\".\"events\" (\"account_id\") references \"main\".\"accounts\" (\"id\")"
        ),
        "{}",
        found.text
    );
    let Some(ToolView::Tables { tables, .. }) = found.view else {
        panic!()
    };
    let mut names: Vec<_> = tables.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["accounts", "events"]);

    let error = host
        .call(map_of(LOCAL, &["no_such_table"]))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn a_map_leaves_out_what_the_grant_does_not_cover() {
    let mut h = Harness::new().await;
    connect_events(&h, PROD);
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = {
        let host = h.service.tool_host(h.agent_actor(&thread));
        tokio::spawn(async move { host.call(map_of(PROD, &["events"])).await })
    };
    let grant = allow(&mut h, &[]).await;
    assert_eq!(grant.tables.len(), 1);
    let found = call.await.unwrap().unwrap();
    assert!(!found.text.contains("accounts"), "{}", found.text);
    assert!(found.text.contains("No foreign key"), "{}", found.text);

    // Without a name it is the same tables, and nobody is asked again.
    let all = host.call(map_of(PROD, &[])).await.unwrap();
    assert!(!all.text.contains("accounts"), "{}", all.text);
}

async fn deny(h: &mut Harness) {
    let request = next_access_request(&mut h.rx).await;
    h.req(Request::ResolveAccess {
        access_request_id: request.id,
        allow: false,
        denied_columns: vec![],
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_table_limited_grant_reveals_nothing_about_other_tables() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, describe(PROD, "events"));
    allow(&mut h, &[]).await;
    call.await.unwrap().unwrap();

    let found = host
        .call(ToolCall::SearchSchema {
            connection_id: PROD.into(),
            query: "".into(),
        })
        .await
        .unwrap();
    assert!(found.text.contains("events"));
    for hidden in ["accounts", "recovery_code", "v_accounts", "email"] {
        assert!(!found.text.contains(hidden), "{hidden}: {}", found.text);
    }
    let Some(ToolView::Tables { tables, .. }) = found.view else {
        panic!()
    };
    assert_eq!(tables.len(), 1);

    // A hidden table and a table that does not exist look the same.
    let real = spawn_call(&host, describe(PROD, "accounts"));
    deny(&mut h).await;
    let missing = spawn_call(&host, describe(PROD, "no_such_table"));
    deny(&mut h).await;
    let (a, b) = (
        real.await.unwrap().unwrap_err(),
        missing.await.unwrap().unwrap_err(),
    );
    assert_eq!(a.code, b.code);
    assert_eq!(a.code, ErrorCode::PermissionDenied);
    assert!(!a.message.contains("exists"));
}

#[tokio::test]
async fn grant_denied_columns_are_hidden_from_definitions_and_denied_in_the_engine_scope() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, describe(SANDBOX, "accounts"));
    allow(&mut h, &["email"]).await;
    let out = call.await.unwrap().unwrap();
    assert!(!out.text.contains("email"), "{}", out.text);
    assert!(out.text.contains("country"));

    let error = host
        .call(run_call(SANDBOX, "select email from accounts"))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
}

/// The window needs to know of a restricted column that the database does not list. An agent that
/// may not see it does not hear that there is one.
#[tokio::test]
async fn a_table_does_not_say_that_it_has_a_column_the_agent_cannot_see() {
    let mut h = Harness::new().await;
    for table in h.db(PROD).catalog.lock().unwrap().iter_mut() {
        table
            .columns
            .retain(|column| column.name != "recovery_code");
    }
    let known = h
        .req(Request::GetCatalog {
            connection_id: PROD.into(),
            refresh: false,
        })
        .await;
    let Response::GetCatalog { catalog } = known.unwrap() else {
        panic!()
    };
    let has = |tables: &[CatalogTable]| {
        let accounts = tables.iter().find(|table| table.name == "accounts");
        accounts.unwrap().has_restricted_columns
    };
    assert!(has(&catalog.tables));

    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, describe(PROD, "accounts"));
    allow(&mut h, &[]).await;
    let Some(ToolView::Tables { tables, .. }) = call.await.unwrap().unwrap().view else {
        panic!()
    };
    assert!(!has(&tables));
}

#[tokio::test]
async fn the_engine_receives_the_grants_tables_and_the_resolved_denied_columns() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, run_call(PROD, "select id from events"));
    allow(&mut h, &["country"]).await;
    call.await.unwrap().unwrap();
    let scope = h.db(PROD).scopes.lock().unwrap().last().cloned().unwrap();
    let tables = scope.tables.expect("table-limited");
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].name, "events");
    assert_eq!(tables[0].schema, "main");
    let denied = denied_names(&scope.denied_columns);
    assert!(
        denied.contains(&"main.accounts.recovery_code".to_owned()),
        "{denied:?}"
    );
    assert!(denied.contains(&"*.country".to_owned()), "{denied:?}");

    let person = h.artifact(PROD).await;
    let (query, _) = h.run(&person.id, "select id from events").await.unwrap();
    watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    assert!(h.db(PROD).scopes.lock().unwrap().last().unwrap().is_open());
}

fn denied_names(columns: &[mirno_drivers::DeniedColumn]) -> Vec<String> {
    columns
        .iter()
        .map(|d| match &d.table {
            Some(t) => format!("{}.{}.{}", t.schema, t.name, d.column),
            None => format!("*.{}", d.column),
        })
        .collect()
}

/// An account that may not read a table or column often does not see it in the definitions
/// either. A view can still show it, so the engine must hear about it.
#[tokio::test]
async fn a_denied_column_the_account_cannot_see_still_reaches_the_engine() {
    let mut h = Harness::new().await;
    h.db(PROD).hide_table("accounts");
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, run_call(PROD, "select id from events"));
    allow(&mut h, &["salary"]).await;
    call.await.unwrap().unwrap();
    let scope = h.db(PROD).scopes.lock().unwrap().last().cloned().unwrap();
    let denied = denied_names(&scope.denied_columns);
    assert!(
        denied.contains(&"main.accounts.recovery_code".to_owned()),
        "{denied:?}"
    );
    assert!(denied.contains(&"*.salary".to_owned()), "{denied:?}");
}

#[tokio::test]
async fn grants_are_not_combined_across_tables() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    for table in ["events", "accounts"] {
        let call = spawn_call(&host, run_call(PROD, &format!("select id from {table}")));
        allow(&mut h, &[]).await;
        call.await.unwrap().unwrap();
    }
    let before = h.confirm.prompt_count();
    let joined = spawn_call(
        &host,
        run_call(
            PROD,
            "select e.id from events e join accounts a on a.id = e.account_id",
        ),
    );
    let request = next_access_request(&mut h.rx).await;
    assert_eq!(
        request.tables.len(),
        2,
        "a joined read needs one grant that covers both"
    );
    h.req(Request::ResolveAccess {
        access_request_id: request.id,
        allow: false,
        denied_columns: vec![],
    })
    .await
    .unwrap();
    assert_eq!(
        joined.await.unwrap().unwrap_err().code,
        ErrorCode::PermissionDenied
    );
    assert_eq!(h.confirm.prompt_count(), before);
}

#[tokio::test]
async fn revoking_the_grant_that_allowed_the_query_stops_it_even_with_other_grants_live() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, describe(PROD, "events"));
    let metadata = allow(&mut h, &[]).await;
    call.await.unwrap().unwrap();
    h.db(PROD).set_behavior(|_| Behavior::Hang);
    let running = spawn_call(&host, run_call(PROD, "select id from accounts"));
    let query_grant = allow(&mut h, &[]).await;
    assert_ne!(metadata.id, query_grant.id);
    h.db(PROD).wait_executed(1).await;
    h.req(Request::RevokeGrant {
        grant_id: query_grant.id,
    })
    .await
    .unwrap();
    assert_eq!(
        running.await.unwrap().unwrap_err().code,
        ErrorCode::PermissionDenied
    );
}

#[tokio::test]
async fn a_grant_that_expires_mid_query_ends_the_query() {
    let mut h = Harness::build(None, |o| o.grants.default_ttl_seconds = 1, false).await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    h.db(PROD).set_behavior(|_| Behavior::Hang);
    let running = spawn_call(&host, run_call(PROD, "select id from events"));
    allow(&mut h, &[]).await;
    let error = tokio::time::timeout(Duration::from_secs(5), running)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
}

#[tokio::test]
async fn rows_are_not_returned_when_the_grant_ended_before_the_query_finished() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    h.db(PROD).set_behavior(|_| Behavior::Rows {
        rows: 3,
        delay: Duration::from_millis(400),
    });
    let running = spawn_call(&host, run_call(PROD, "select id, name from events"));
    allow(&mut h, &[]).await;
    h.db(PROD).wait_executed(1).await;
    // The service clock passes the expiry while the engine is still working.
    h.clock.advance(defaults().grants.default_ttl_seconds + 10);
    let error = running.await.unwrap().unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(!error.message.contains("con_prod"));
}

#[tokio::test]
async fn a_slow_to_stop_engine_keeps_its_permit_until_it_ends() {
    let mut h = Harness::build(
        None,
        |o| {
            o.limits.concurrent_queries_per_target = 1;
            o.limits.metadata.timeout_ms = 100;
        },
        false,
    )
    .await;
    h.db(LOCAL).set_behavior(|sql| {
        if sql.contains("slow") {
            Behavior::Deaf(Duration::from_millis(900))
        } else {
            Behavior::Rows {
                rows: 1,
                delay: Duration::ZERO,
            }
        }
    });
    let slow = h.artifact(LOCAL).await;
    let fast = h.artifact(LOCAL).await;
    let (q1, _) = h
        .run(&slow.id, "select id from events where name = 'slow'")
        .await
        .unwrap();
    h.db(LOCAL).wait_executed(1).await;
    h.req(Request::CancelQuery {
        query_id: q1.clone(),
    })
    .await
    .unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &q1, true).await;
    assert!(
        matches!(
            seen.terminals[0],
            QueryEvent::Cancelled {
                confirmed: false,
                ..
            }
        ),
        "{seen:?}"
    );
    let (q2, _) = h.run(&fast.id, "select id from events").await.unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &q2, true).await;
    assert!(matches!(seen.terminals[0], QueryEvent::Finished { .. }));
    assert_eq!(
        h.db(LOCAL).log(),
        [
            "start select id from events where name = 'slow'",
            "end select id from events where name = 'slow'",
            "start select id from events",
            "end select id from events",
        ],
        "the second query waits for the stuck engine"
    );
}

#[tokio::test]
async fn virtual_tables_are_refused_for_agents_but_not_people() {
    let h = Harness::new().await;
    h.db(LOCAL).catalog.lock().unwrap().push(CatalogTable {
        has_restricted_columns: false,
        schema: "main".into(),
        name: "search_index".into(),
        kind: RelationKind::Virtual,
        columns: vec![column("body", "TEXT")],
        indexes: vec![],
        foreign_keys: vec![],
        triggers: vec![],
        checks: Vec::new(),
        approximate_rows: None,
        comment: None,
    });
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let error = host
        .call(run_call(LOCAL, "select body from search_index"))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(error.message.contains("search_index"));
    let artifact = h.artifact(LOCAL).await;
    assert!(
        h.run(&artifact.id, "select body from search_index")
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_grant_ends_at_its_ttl_even_when_the_wall_clock_never_moves() {
    // The harness clock is fixed, like the sample configuration's agent clock would be.
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let first = spawn_call(&host, run_call(PROD, "select id from events"));
    allow(&mut h, &[]).await;
    first.await.unwrap().unwrap();
    host.call(run_call(PROD, "select id from events"))
        .await
        .unwrap();

    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(
        u64::try_from(defaults().grants.default_ttl_seconds).unwrap() + 1,
    ))
    .await;
    tokio::time::resume();

    // The grant has ended, so the call asks again instead of running.
    let again = spawn_call(&host, run_call(PROD, "select id from events"));
    deny(&mut h).await;
    assert_eq!(
        again.await.unwrap().unwrap_err().code,
        ErrorCode::PermissionDenied
    );
    assert_eq!(h.db(PROD).executed().len(), 2);
}

#[tokio::test]
async fn a_query_that_names_no_table_never_creates_an_all_tables_grant() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let error = host.call(run_call(PROD, "select 1")).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(
        error.message.contains("names no table"),
        "{}",
        error.message
    );
    assert_eq!(h.confirm.prompt_count(), 0);
    assert!(h.db(PROD).executed().is_empty());

    // With a live grant on one table, a table-less query is allowed, still inside that scope.
    let call = spawn_call(&host, run_call(PROD, "select id from events"));
    allow(&mut h, &[]).await;
    call.await.unwrap().unwrap();
    host.call(run_call(PROD, "select 1")).await.unwrap();
    let scope = h.db(PROD).scopes.lock().unwrap().last().cloned().unwrap();
    let tables = scope.tables.expect("still limited to the granted table");
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].name, "events");
}

#[tokio::test]
async fn one_question_covers_the_definition_and_the_first_read_of_a_table() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, describe(PROD, "events"));
    let request = next_access_request(&mut h.rx).await;
    assert!(request.actions.contains(&GrantAction::ReadMetadata));
    assert!(request.actions.contains(&GrantAction::RunQuery));
    assert_eq!(request.tables.len(), 1);
    h.req(Request::ResolveAccess {
        access_request_id: request.id,
        allow: true,
        denied_columns: vec![],
    })
    .await
    .unwrap();
    call.await.unwrap().unwrap();
    host.call(run_call(PROD, "select id from events"))
        .await
        .unwrap();
    assert_eq!(h.confirm.prompt_count(), 1);
}

#[tokio::test]
async fn a_foreign_key_never_names_a_hidden_column_or_a_table_that_only_looks_visible() {
    let mut h = Harness::new().await;
    let key = |table: &str, column: &str| CatalogForeignKey {
        columns: vec!["account_id".into()],
        referenced_table: table.into(),
        referenced_columns: vec![column.into()],
    };
    for table in h.db(SANDBOX).catalog.lock().unwrap().iter_mut() {
        if table.name == "events" {
            table.foreign_keys = vec![
                key("accounts", "id"),
                key("accounts", "country"),
                key("finance.accounts", "ledger_id"),
            ];
        }
    }
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    // The person lets the agent see both tables, and denies one column of accounts.
    let call = spawn_call(&host, describe(SANDBOX, "accounts"));
    allow(&mut h, &["country"]).await;
    call.await.unwrap().unwrap();
    let call = spawn_call(&host, describe(SANDBOX, "events"));
    allow(&mut h, &[]).await;
    let out = call.await.unwrap().unwrap();
    assert!(
        out.text.contains("references \"accounts\" (\"id\")"),
        "{}",
        out.text
    );
    assert!(!out.text.contains("country"), "{}", out.text);
    assert!(!out.text.contains("ledger_id"), "{}", out.text);
}

#[tokio::test]
async fn refusing_a_view_names_no_restricted_column_from_elsewhere() {
    let h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let error = host
        .call(run_call(LOCAL, "select id from v_accounts"))
        .await
        .unwrap_err();
    assert!(error.message.contains("v_accounts"), "{}", error.message);
    assert!(
        !error.message.contains("recovery_code"),
        "{}",
        error.message
    );
}
