#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
mod common;
use common::*;
use mirno_agents::ProviderEvent;
use mirno_contracts::*;
use tokio::task::JoinHandle;

fn resolve_in_background(h: &Harness, request: &AccessRequest) -> JoinHandle<ResponseEnvelope> {
    let session = h.session.clone();
    let id = request.id.clone();
    tokio::spawn(async move {
        let envelope = RequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "a".into(),
            request: Request::ResolveAccess {
                access_request_id: id,
                allow: true,
                denied_columns: vec![],
            },
        };
        session.handle(envelope).await
    })
}

#[tokio::test]
async fn production_asks_once_then_grants_then_expires_then_revocation_asks_again() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));

    let first = spawn_call(&host, run_call(PROD, "select id, name from events"));
    let request = next_access_request(&mut h.rx).await;
    assert_eq!(
        request.actions,
        vec![GrantAction::ReadMetadata, GrantAction::RunQuery]
    );
    assert_eq!(
        request
            .tables
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        vec!["events"]
    );
    assert_eq!(request.tables[0].schema, "main");
    assert!(!request.leaves_device);
    assert_eq!(request.target.connection_id, ConnectionId::from(PROD));
    let grant = resolve(&h, &request, true).await.unwrap().expect("a grant");
    assert_eq!(grant.revision, 1);
    let output = first.await.unwrap().unwrap();
    assert!(output.text.contains("BEGIN UNTRUSTED DATA"));
    assert!(output.text.contains("con_prod-0"));
    assert_eq!(h.confirm.prompt_count(), 1);
    let prompt = h.confirm.prompts.lock().unwrap()[0].clone();
    assert_eq!(prompt.environment, Environment::Production);
    assert_eq!(prompt.project_name, "Test");

    host.call(run_call(PROD, "select id, name from events"))
        .await
        .unwrap();
    assert_eq!(
        h.confirm.prompt_count(),
        1,
        "a live grant needs no new question"
    );

    h.clock.advance(defaults().grants.default_ttl_seconds + 5);
    let after_expiry = spawn_call(&host, run_call(PROD, "select id, name from events"));
    let request = next_access_request(&mut h.rx).await;
    resolve(&h, &request, true).await.unwrap();
    after_expiry.await.unwrap().unwrap();
    assert_eq!(h.confirm.prompt_count(), 2);

    let now = h.clock.0.lock().unwrap().to_rfc3339();
    let live = grants(&h)
        .await
        .into_iter()
        .find(|g| g.expires_at > now && g.revoked_at.is_none())
        .unwrap();
    let Response::RevokeGrant { grant } = h
        .req(Request::RevokeGrant { grant_id: live.id })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(grant.revoked_at.is_some());
    let after_revoke = spawn_call(&host, run_call(PROD, "select id, name from events"));
    let request = next_access_request(&mut h.rx).await;
    resolve(&h, &request, false).await.unwrap();
    let error = after_revoke.await.unwrap().unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
}

#[tokio::test]
async fn denying_needs_no_prompt_and_a_refused_confirmation_creates_no_grant() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));

    let call = spawn_call(&host, run_call(PROD, "select id from events"));
    let request = next_access_request(&mut h.rx).await;
    assert!(resolve(&h, &request, false).await.unwrap().is_none());
    assert_eq!(h.confirm.prompt_count(), 0);
    assert_eq!(
        call.await.unwrap().unwrap_err().code,
        ErrorCode::PermissionDenied
    );

    h.confirm
        .answer
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let call = spawn_call(&host, run_call(PROD, "select id from events"));
    let request = next_access_request(&mut h.rx).await;
    assert!(resolve(&h, &request, true).await.unwrap().is_none());
    assert_eq!(h.confirm.prompt_count(), 1);
    assert_eq!(
        call.await.unwrap().unwrap_err().code,
        ErrorCode::PermissionDenied
    );
    assert!(grants(&h).await.is_empty());
    assert!(h.db(PROD).executed().is_empty());
}

#[tokio::test]
async fn a_second_allow_while_the_prompt_is_open_is_busy_and_denied_columns_are_validated() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    h.confirm
        .gated
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let call = spawn_call(&host, run_call(PROD, "select id from events"));
    let request = next_access_request(&mut h.rx).await;

    let bad = h
        .req(Request::ResolveAccess {
            access_request_id: request.id.clone(),
            allow: true,
            denied_columns: vec!["a\u{202E}b".into()],
        })
        .await
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::InvalidRequest);
    assert_eq!(h.confirm.prompt_count(), 0);

    let session = h.session.clone();
    let id = request.id.clone();
    let first = tokio::spawn(async move {
        let envelope = RequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "a".into(),
            request: Request::ResolveAccess {
                access_request_id: id,
                allow: true,
                // Spaces around a name are not part of it, or it would never match a column.
                denied_columns: vec![" email ".into(), "first name".into(), "a.b".into()],
            },
        };
        session.handle(envelope).await
    });
    h.confirm.entered.notified().await;
    let busy = h
        .req(Request::ResolveAccess {
            access_request_id: request.id.clone(),
            allow: true,
            denied_columns: vec![],
        })
        .await
        .unwrap_err();
    assert_eq!(busy.code, ErrorCode::Busy);
    h.confirm.release.notify_one();
    let Outcome::Ok { response } = first.await.unwrap().outcome else {
        panic!()
    };
    let Response::ResolveAccess { grant: Some(grant) } = *response else {
        panic!()
    };
    let hidden = ["email", "first name", "a.b"].map(str::to_owned).to_vec();
    assert_eq!(grant.denied_columns, hidden);
    assert_eq!(h.confirm.prompts.lock().unwrap()[0].denied_columns, hidden);
    call.await.unwrap().unwrap();
    // The engine is told the same names, each for every table and none of them taken apart.
    let scopes = h.db(PROD).scopes.lock().unwrap().clone();
    let told = &scopes.last().unwrap().denied_columns;
    for name in &hidden {
        assert!(
            told.iter().any(|d| d.table.is_none() && d.column == *name),
            "{name} is missing in {told:?}"
        );
    }
}

fn asking_script() -> Script {
    script(|_, tools, _, _| {
        Box::pin(async move {
            let _ = tools.call(run_call(PROD, "select id from events")).await;
            Ok(TurnOutcome::Completed)
        })
    })
}

async fn prompt(h: &Harness, thread: &ThreadId) {
    h.req(Request::SendPrompt {
        thread_id: thread.clone(),
        connection_id: PROD.into(),
        provider_id: PROVIDER.into(),
        model: None,
        effort: None,
        text: "How many signups?".into(),
        summary: None,
        attachments: vec![],
        about: None,
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn stopping_the_turn_while_the_prompt_is_open_grants_nothing_even_if_accepted_later() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = asking_script();
    let thread = h.thread().await;
    h.confirm
        .gated
        .store(true, std::sync::atomic::Ordering::SeqCst);
    prompt(&h, &thread).await;
    let request = next_access_request(&mut h.rx).await;
    let answer = resolve_in_background(&h, &request);
    h.confirm.entered.notified().await;
    h.req(Request::StopTurn {
        thread_id: thread.clone(),
    })
    .await
    .unwrap();
    let (outcome, _) = wait_turn_finished(&mut h.rx).await;
    assert_eq!(outcome, TurnOutcome::Stopped);
    h.confirm.release.notify_one();
    let Outcome::Error { error } = answer.await.unwrap().outcome else {
        panic!("should not succeed")
    };
    assert_eq!(error.code, ErrorCode::Conflict);
    assert!(grants(&h).await.is_empty());
    assert!(h.db(PROD).executed().is_empty());
    let Response::GetThread { thread } = h
        .req(Request::GetThread { thread_id: thread })
        .await
        .unwrap()
    else {
        panic!()
    };
    let agent = thread
        .messages
        .iter()
        .find(|m| m.role == MessageRole::Agent)
        .unwrap();
    assert!(agent.parts.iter().any(|p| matches!(
        p,
        MessagePart::Access {
            decision: AccessDecision::Denied,
            ..
        }
    )));
}

#[tokio::test]
async fn stopping_before_anyone_answers_closes_the_request() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = asking_script();
    let thread = h.thread().await;
    prompt(&h, &thread).await;
    let request = next_access_request(&mut h.rx).await;
    h.req(Request::StopTurn { thread_id: thread })
        .await
        .unwrap();
    assert_eq!(wait_turn_finished(&mut h.rx).await.0, TurnOutcome::Stopped);
    let error = resolve(&h, &request, true).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(grants(&h).await.is_empty());
}

#[tokio::test]
async fn a_revision_change_during_the_prompt_grants_nothing() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    h.confirm
        .gated
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let call = spawn_call(&host, run_call(PROD, "select id from events"));
    let request = next_access_request(&mut h.rx).await;
    let answer = resolve_in_background(&h, &request);
    h.confirm.entered.notified().await;
    let mut changed = seed(PROD, Environment::Production, true);
    changed
        .restricted_columns
        .push(("accounts".into(), "email".into()));
    h.service.update_connection(changed).await.unwrap();
    h.confirm.release.notify_one();
    let Outcome::Error { error } = answer.await.unwrap().outcome else {
        panic!()
    };
    assert_eq!(error.code, ErrorCode::TargetChanged);
    assert_eq!(
        call.await.unwrap().unwrap_err().code,
        ErrorCode::PermissionDenied
    );
    assert!(grants(&h).await.is_empty());
}

#[tokio::test]
async fn changing_a_connection_revokes_its_grants_and_results_stop_loading() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, run_call(PROD, "select id, name from events"));
    let request = next_access_request(&mut h.rx).await;
    resolve(&h, &request, true).await.unwrap();
    let output = call.await.unwrap().unwrap();
    let result = result_id_of(&output);
    assert!(
        h.req(Request::GetPage {
            result_id: result.clone(),
            sequence: 0
        })
        .await
        .is_ok()
    );

    let mut changed = seed(PROD, Environment::Production, true);
    changed
        .restricted_columns
        .push(("accounts".into(), "email".into()));
    h.service.update_connection(changed).await.unwrap();
    assert!(grants(&h).await.iter().all(|g| g.revoked_at.is_some()));
    let error = h
        .req(Request::GetPage {
            result_id: result,
            sequence: 0,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
}

#[tokio::test]
async fn revoking_a_grant_stops_its_running_query_and_blocks_page_fetches() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let first = spawn_call(&host, run_call(PROD, "select id, name from events"));
    let request = next_access_request(&mut h.rx).await;
    let grant = resolve(&h, &request, true).await.unwrap().unwrap();
    let result = result_id_of(&first.await.unwrap().unwrap());

    h.db(PROD).set_behavior(|_| Behavior::Hang);
    let running = spawn_call(
        &host,
        run_call(PROD, "select id, name from events where id > 0"),
    );
    h.db(PROD).wait_executed(2).await;
    h.req(Request::RevokeGrant { grant_id: grant.id })
        .await
        .unwrap();
    let error = running.await.unwrap().unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    let fetch = h
        .req(Request::GetPage {
            result_id: result,
            sequence: 0,
        })
        .await
        .unwrap_err();
    assert_eq!(fetch.code, ErrorCode::PermissionDenied);
}

#[tokio::test]
async fn local_reads_are_granted_automatically_and_recorded() {
    let h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    host.call(run_call(LOCAL, "select id, name from events"))
        .await
        .unwrap();
    assert_eq!(h.confirm.prompt_count(), 0);
    let all = grants(&h).await;
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].connection_id, ConnectionId::from(LOCAL));
    let audit = h.service.audit_events().await.unwrap();
    assert!(
        audit
            .iter()
            .any(|e| e.kind == "grant" && e.authorization == "auto-local")
    );
}

#[tokio::test]
async fn a_provider_that_leaves_the_device_adds_a_sharing_question_even_locally() {
    let mut h = Harness::build(None, |_| {}, true).await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, run_call(LOCAL, "select id, name from events"));
    let request = next_access_request(&mut h.rx).await;
    assert!(request.actions.contains(&GrantAction::ShareWithProvider));
    assert!(request.leaves_device);
    assert_eq!(request.provider_name.as_deref(), Some("Script"));
    resolve(&h, &request, true).await.unwrap();
    call.await.unwrap().unwrap();
}

/// Asks for `sql` in the conversation and says yes to the question that comes.
async fn allow_first(h: &mut Harness, thread: &ThreadId, connection: &str, sql: &str) -> Grant {
    let host = h.service.tool_host(h.agent_actor(thread));
    let call = spawn_call(&host, run_call(connection, sql));
    let request = next_access_request(&mut h.rx).await;
    let grant = resolve(h, &request, true).await.unwrap().expect("a grant");
    call.await.unwrap().unwrap();
    grant
}

#[tokio::test]
async fn one_yes_covers_a_conversation_on_a_local_database() {
    let mut h = Harness::build(None, |_| {}, true).await;
    let thread = h.thread().await;
    let grant = allow_first(&mut h, &thread, LOCAL, "select id, name from events").await;
    assert!(grant.tables.is_empty());
    assert_eq!(
        grant.actions,
        [
            GrantAction::ReadMetadata,
            GrantAction::RunQuery,
            GrantAction::ShareWithProvider
        ]
    );
    let prompt = h.confirm.prompts.lock().unwrap()[0].clone();
    assert!(
        prompt.whole_conversation.is_some(),
        "the dialog says how far the yes goes"
    );
    assert!(
        prompt.request.reason.contains("events"),
        "and what set it off"
    );

    let host = h.service.tool_host(h.agent_actor(&thread));
    host.call(run_call(LOCAL, "select id from accounts"))
        .await
        .unwrap();
    host.call(ToolCall::SearchSchema {
        connection_id: LOCAL.into(),
        query: String::new(),
    })
    .await
    .unwrap();
    assert_eq!(h.confirm.prompt_count(), 1);
}

#[tokio::test]
async fn a_yes_for_a_conversation_opens_no_restricted_column_and_no_unknown_table() {
    let mut h = Harness::build(None, |_| {}, true).await;
    let thread = h.thread().await;
    allow_first(&mut h, &thread, LOCAL, "select id, name from events").await;
    let ran = h.db(LOCAL).executed().len();
    let host = h.service.tool_host(h.agent_actor(&thread));
    for sql in [
        "select recovery_code from accounts",
        "select * from accounts",
        "select name from sqlite_master",
        "select id from nowhere",
        "update accounts set status = 'x'",
    ] {
        assert!(host.call(run_call(LOCAL, sql)).await.is_err(), "{sql}");
    }
    assert_eq!(
        h.db(LOCAL).executed().len(),
        ran,
        "nothing reached the database"
    );
    assert_eq!(h.confirm.prompt_count(), 1);
}

#[tokio::test]
async fn a_yes_for_a_conversation_stays_in_it_and_ends() {
    let mut h = Harness::build(None, |_| {}, true).await;
    let thread = h.thread().await;
    let grant = allow_first(&mut h, &thread, LOCAL, "select id, name from events").await;

    // Another conversation asks for itself.
    let other = h.thread().await;
    allow_first(&mut h, &other, LOCAL, "select id, name from events").await;
    assert_eq!(h.confirm.prompt_count(), 2);

    // Taken back, it is asked for again, and so it is once its time is up.
    h.req(Request::RevokeGrant { grant_id: grant.id })
        .await
        .unwrap();
    allow_first(&mut h, &thread, LOCAL, "select id from accounts").await;
    h.clock.advance(defaults().grants.default_ttl_seconds + 5);
    allow_first(&mut h, &thread, LOCAL, "select id from accounts").await;
    assert_eq!(h.confirm.prompt_count(), 4);
}

#[tokio::test]
async fn other_databases_are_asked_for_table_by_table() {
    let mut h = Harness::build(None, |_| {}, true).await;
    let thread = h.thread().await;
    for connection in [SANDBOX, PROD] {
        for table in ["events", "accounts"] {
            let before = h.confirm.prompt_count();
            let sql = format!("select id from {table}");
            let grant = allow_first(&mut h, &thread, connection, &sql).await;
            assert_eq!(grant.tables.len(), 1, "{connection}");
            assert_eq!(grant.tables[0].name, table);
            assert_eq!(h.confirm.prompt_count(), before + 1);
        }
    }
    let prompts = h.confirm.prompts.lock().unwrap();
    assert!(prompts.iter().all(|p| p.whole_conversation.is_none()));
}

#[tokio::test]
async fn a_column_hidden_from_a_conversation_is_not_asked_for_again() {
    let mut h = Harness::build(None, |_| {}, true).await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(&host, run_call(LOCAL, "select id from events"));
    let request = next_access_request(&mut h.rx).await;
    h.req(Request::ResolveAccess {
        access_request_id: request.id,
        allow: true,
        denied_columns: vec!["name".into()],
    })
    .await
    .unwrap();
    call.await.unwrap().unwrap();
    let error = host
        .call(run_call(LOCAL, "select name from events"))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert_eq!(h.confirm.prompt_count(), 1);
}

#[tokio::test]
async fn foreign_result_handles_are_refused_across_actors() {
    let h = Harness::new().await;
    let (a, b) = (h.thread().await, h.thread().await);
    let host_a = h.service.tool_host(h.agent_actor(&a));
    let host_b = h.service.tool_host(h.agent_actor(&b));
    let output = host_a
        .call(run_call(LOCAL, "select id, name from events"))
        .await
        .unwrap();
    let result = result_id_of(&output);
    let error = host_b
        .call(ToolCall::ShowResult {
            result_id: result.clone(),
            chart: None,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(
        host_a
            .call(ToolCall::ShowResult {
                result_id: result.clone(),
                chart: None
            })
            .await
            .is_ok()
    );
    let Response::GetPage { page } = h
        .req(Request::GetPage {
            result_id: result,
            sequence: 0,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(page.rows.len(), 3);
}

#[tokio::test]
async fn restricted_columns_are_refused_through_alias_star_view_and_cte() {
    let h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let refused = [
        "select recovery_code from accounts",
        "select recovery_code as harmless from accounts",
        "select a.recovery_code from accounts a",
        "select * from accounts",
        "select a.* from accounts a",
        "select id from accounts where recovery_code is not null",
        "with x as (select * from accounts) select id from x",
        "select code from v_accounts",
        "select id from (select * from accounts) t",
        "select a.id from accounts a natural join events e",
    ];
    for sql in refused {
        let error = host.call(run_call(LOCAL, sql)).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}: {error:?}");
        // A view is refused without naming a column, because the column may be in a table the agent
        // knows nothing about.
        let expected = if sql.contains("v_accounts") {
            "restricted column"
        } else {
            "recovery_code"
        };
        assert!(error.message.contains(expected), "{sql}: {}", error.message);
    }
    assert!(h.db(LOCAL).executed().is_empty());
    host.call(run_call(LOCAL, "select id, email from accounts"))
        .await
        .unwrap();
    host.call(run_call(LOCAL, "select count(*) from accounts"))
        .await
        .unwrap();
    assert_eq!(h.db(LOCAL).executed().len(), 2);
    let described = host
        .call(ToolCall::DescribeTable {
            connection_id: LOCAL.into(),
            schema: None,
            table: "accounts".into(),
        })
        .await
        .unwrap();
    assert!(described.text.contains("RESTRICTED"));
}

#[tokio::test]
async fn unknown_relations_are_refused_for_agents() {
    let h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let error = host
        .call(run_call(LOCAL, "select id from nonexistent_table"))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(error.message.contains("nonexistent_table"));
}

#[tokio::test]
async fn a_request_for_more_tables_than_the_dialog_can_show_is_refused_without_asking() {
    let h = Harness::new().await;
    let most = defaults().grants.tables_per_request_max;
    let events = h.db(PROD).catalog.lock().unwrap()[0].clone();
    *h.db(PROD).catalog.lock().unwrap() = (0..=most)
        .map(|i| CatalogTable {
            has_restricted_columns: false,
            name: format!("t{i}"),
            ..events.clone()
        })
        .collect();
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let sql = (0..=most)
        .map(|i| format!("select 1 from t{i}"))
        .collect::<Vec<_>>()
        .join(" union all ");
    let refused = host.call(run_call(PROD, &sql)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::PermissionDenied);
    assert!(
        refused.message.contains(&format!("at most {most}")),
        "{}",
        refused.message
    );
    assert_eq!(h.confirm.prompt_count(), 0);
}

fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &target);
        } else if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

async fn stored_decision(h: &Harness, thread: &ThreadId) -> AccessDecision {
    let Response::GetThread { thread } = h
        .req(Request::GetThread {
            thread_id: thread.clone(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    thread
        .messages
        .iter()
        .flat_map(|m| &m.parts)
        .find_map(|part| match part {
            MessagePart::Access { decision, .. } => Some(*decision),
            _ => None,
        })
        .unwrap()
}

#[tokio::test]
async fn a_request_left_open_by_a_crash_is_shown_as_expired() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = asking_script();
    let thread = h.thread().await;
    prompt(&h, &thread).await;
    let request = next_access_request(&mut h.rx).await;
    assert_eq!(stored_decision(&h, &thread).await, AccessDecision::Pending);
    // The files as a crash would leave them, while the request is still open.
    let copy = tempfile::tempdir().unwrap();
    copy_folder(&h.dir, copy.path());
    let after = Harness::build_with(
        Some(copy.path().to_path_buf()),
        |_| {},
        false,
        Some(h.secrets.clone()),
    )
    .await;
    assert_eq!(
        stored_decision(&after, &thread).await,
        AccessDecision::Expired
    );
    resolve(&h, &request, false).await.unwrap();
}

#[tokio::test]
async fn a_refusal_cannot_be_rewritten_by_the_names_in_a_statement() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = spawn_call(
        &host,
        run_call(PROD, "select 1 from \"a\u{202E}b\u{200B}\""),
    );
    let request = next_access_request(&mut h.rx).await;
    resolve(&h, &request, true).await.unwrap();
    let error = call.await.unwrap().unwrap_err();
    assert!(error.message.contains("reads ab,"), "{}", error.message);
}

/// Makes two calls at once and says how many worked.
fn two_calls_at_once() -> Script {
    script(|_, tools, events, _| {
        Box::pin(async move {
            let call = || tools.call(run_call(PROD, "select id from events"));
            let (one, two) = tokio::join!(call(), call());
            let worked = [one, two].iter().filter(|r| r.is_ok()).count();
            let text = format!("{worked} worked");
            events.send(ProviderEvent::Text(text)).await.unwrap();
            Ok(TurnOutcome::Completed)
        })
    })
}

/// The questions in the answer and how each ended, and everything the agent said.
async fn questions(h: &Harness, thread: &ThreadId) -> (Vec<AccessDecision>, String) {
    let request = Request::GetThread {
        thread_id: thread.clone(),
    };
    let Response::GetThread { thread } = h.req(request).await.unwrap() else {
        panic!()
    };
    let (mut decisions, mut said) = (Vec::new(), String::new());
    for part in &thread.messages.last().unwrap().parts {
        match part {
            MessagePart::Access { decision, .. } => decisions.push(*decision),
            MessagePart::Text { text } => said.push_str(text),
            _ => {}
        }
    }
    (decisions, said)
}

#[tokio::test]
async fn calls_made_at_once_share_one_question_and_its_answer() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = two_calls_at_once();
    let thread = h.thread().await;
    // The no is for the calls that were waiting. A later one may ask again.
    for (allow, decision, said) in [
        (false, AccessDecision::Denied, "0 worked"),
        (true, AccessDecision::Allowed, "2 worked"),
    ] {
        prompt(&h, &thread).await;
        let request = next_access_request(&mut h.rx).await;
        resolve(&h, &request, allow).await.unwrap();
        wait_turn_finished(&mut h.rx).await;
        let (decisions, text) = questions(&h, &thread).await;
        assert_eq!((decisions, text.as_str()), (vec![decision], said));
    }
    assert_eq!(grants(&h).await.len(), 1);
}

#[tokio::test]
async fn a_question_nobody_waits_for_any_more_is_closed() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = script(|_, tools, _, _| {
        Box::pin(async move {
            let call = tools.call(run_call(PROD, "select id from events"));
            let _ = tokio::time::timeout(std::time::Duration::from_millis(200), call).await;
            Ok(TurnOutcome::Completed)
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread).await;
    let request = next_access_request(&mut h.rx).await;
    wait_turn_finished(&mut h.rx).await;
    let (decisions, _) = questions(&h, &thread).await;
    assert_eq!(decisions, [AccessDecision::Expired]);
    let late = resolve(&h, &request, true).await.unwrap_err();
    assert_eq!(late.code, ErrorCode::NotFound);
    assert!(grants(&h).await.is_empty());
}
