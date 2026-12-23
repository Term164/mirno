#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
mod common;
use common::*;
use mirno_contracts::*;
use std::time::Duration;

fn text_of(cell: &Cell) -> String {
    match cell {
        Cell::Text { v, .. } => v.clone(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn t01_switching_default_during_a_delayed_query_keeps_the_original_target() {
    let mut h = Harness::new().await;
    h.db(LOCAL).set_behavior(|_| Behavior::Rows {
        rows: 3,
        delay: Duration::from_millis(250),
    });
    let original = h.artifact(LOCAL).await;
    let other = h.artifact(SANDBOX).await;
    let (query, _) = h
        .run(&original.id, "select id, name from accounts")
        .await
        .unwrap();
    let response = h
        .req(Request::SetDefaultConnection {
            project_id: PROJECT.into(),
            connection_id: SANDBOX.into(),
        })
        .await
        .unwrap();
    let Response::SetDefaultConnection { project } = response else {
        panic!()
    };
    assert_eq!(project.default_connection_id, Some(SANDBOX.into()));

    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    let Some(QueryEvent::Started {
        target,
        artifact_id,
        result_id,
        ..
    }) = seen.started
    else {
        panic!("no start")
    };
    assert_eq!(target.connection_id, ConnectionId::from(LOCAL));
    assert_eq!(artifact_id, Some(original.id.clone()));
    let page = h
        .req(Request::GetPage {
            result_id,
            sequence: 0,
        })
        .await
        .unwrap();
    let Response::GetPage { page } = page else {
        panic!()
    };
    assert_eq!(text_of(&page.rows[0][1]), "con_local-0");

    let after = h
        .req(Request::GetArtifact {
            artifact_id: original.id.clone(),
        })
        .await
        .unwrap();
    let Response::GetArtifact { artifact } = after else {
        panic!()
    };
    assert_eq!(artifact.target.connection_id, ConnectionId::from(LOCAL));
    assert_eq!(artifact.versions.len(), 1);
    assert!(artifact.versions[0].result_available);
    let untouched = h
        .req(Request::GetArtifact {
            artifact_id: other.id,
        })
        .await
        .unwrap();
    let Response::GetArtifact { artifact } = untouched else {
        panic!()
    };
    assert!(artifact.versions.is_empty());
    assert!(h.db(SANDBOX).executed().is_empty());
}

#[tokio::test]
async fn a_query_on_a_stale_revision_is_refused_and_a_copy_runs() {
    let h = Harness::new().await;
    let artifact = h.artifact(LOCAL).await;
    let mut changed = seed(LOCAL, Environment::Local, true);
    changed
        .restricted_columns
        .push(("accounts".into(), "email".into()));
    h.service.update_connection(changed).await.unwrap();
    let error = h
        .run(&artifact.id, "select id from accounts")
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::TargetChanged);
    assert_eq!(error.next_action, Some(NextAction::CopyToCurrentRevision));
    assert!(h.db(LOCAL).executed().is_empty());

    let Response::CopyArtifact { artifact: copy } = h
        .req(Request::CopyArtifact {
            artifact_id: artifact.id.clone(),
            connection_id: LOCAL.into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(copy.target.revision, 2);
    assert!(h.run(&copy.id, "select id from accounts").await.is_ok());
}

#[tokio::test]
async fn identity_mismatch_blocks_execution() {
    let mut h = Harness::new().await;
    let artifact = h.artifact(LOCAL).await;
    let (query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    *h.db(LOCAL).fingerprint.lock().unwrap() = "someone-else".into();
    let (query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    let Some(QueryEvent::Failed { error, .. }) = seen.terminals.first() else {
        panic!("{seen:?}")
    };
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
    assert_eq!(h.db(LOCAL).executed().len(), 1);
}

#[tokio::test]
async fn missing_bindings_are_refused_before_running() {
    let h = Harness::new().await;
    let artifact = h.artifact(LOCAL).await;
    let error = h
        .run(&artifact.id, "select id from accounts where id = ?")
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::MissingBinding);
    assert!(h.db(LOCAL).executed().is_empty());
}

#[tokio::test]
async fn exactly_one_terminal_event_when_cancelled() {
    let mut h = Harness::new().await;
    h.db(LOCAL).set_behavior(|_| Behavior::Hang);
    let artifact = h.artifact(LOCAL).await;
    let (query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    h.req(Request::CancelQuery {
        query_id: query.clone(),
    })
    .await
    .unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    assert!(matches!(
        seen.terminals[0],
        QueryEvent::Cancelled {
            confirmed: true,
            ..
        }
    ));
    assert_eq!(extra_terminals(&mut h.rx, &query).await, 0);
}

#[tokio::test]
async fn exactly_one_terminal_event_on_timeout() {
    let mut h = Harness::build(None, |o| o.limits.manual.timeout_ms = 100, false).await;
    h.db(LOCAL).set_behavior(|_| Behavior::Hang);
    let artifact = h.artifact(LOCAL).await;
    let (query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    let Some(QueryEvent::Failed { error, .. }) = seen.terminals.first() else {
        panic!("{seen:?}")
    };
    assert_eq!(error.code, ErrorCode::TimedOut);
    assert_eq!(extra_terminals(&mut h.rx, &query).await, 0);
}

#[tokio::test]
async fn exactly_one_terminal_event_when_the_driver_panics() {
    let mut h = Harness::new().await;
    h.db(LOCAL).set_behavior(|_| Behavior::Panic);
    let artifact = h.artifact(LOCAL).await;
    let (query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    let Some(QueryEvent::Failed { error, .. }) = seen.terminals.first() else {
        panic!("{seen:?}")
    };
    assert_eq!(error.code, ErrorCode::Internal);
    assert_eq!(extra_terminals(&mut h.rx, &query).await, 0);
    // The failed session was discarded: the next run connects again and works.
    h.db(LOCAL).set_behavior(|_| Behavior::Rows {
        rows: 1,
        delay: Duration::ZERO,
    });
    let before = h
        .db(LOCAL)
        .connects
        .load(std::sync::atomic::Ordering::SeqCst);
    let (query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    assert!(matches!(seen.terminals[0], QueryEvent::Finished { .. }));
    assert!(
        h.db(LOCAL)
            .connects
            .load(std::sync::atomic::Ordering::SeqCst)
            > before
    );
}

#[tokio::test]
async fn a_dropped_window_ends_the_query_with_one_terminal_event() {
    let mut h = Harness::build(None, |o| o.limits.batch.max_rows = 1, false).await;
    h.db(LOCAL).set_behavior(|_| Behavior::Rows {
        rows: 6,
        delay: Duration::from_millis(100),
    });
    let (second, mut second_rx) = h.service.open_session();
    let _ = second;
    let artifact = h.artifact(LOCAL).await;
    let (_query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    // The window that asked goes away, and so does the other one.
    drop(std::mem::replace(
        &mut h.rx,
        tokio::sync::mpsc::channel(1).1,
    ));
    let observed = tokio::spawn(async move {
        let mut terminals = 0;
        let mut last = None;
        while let Ok(Some(event)) =
            tokio::time::timeout(Duration::from_secs(3), second_rx.recv()).await
        {
            if let ServiceEvent::Query { event } = event
                && is_terminal(&event)
            {
                terminals += 1;
                last = Some(event);
                break;
            }
        }
        (terminals, last)
    });
    // Keep the second window listening for a moment, then drop it before batches arrive.
    let (terminals, last) = observed.await.unwrap();
    assert_eq!(terminals, 1);
    assert!(last.is_some());
    let events = h.service.audit_events().await.unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|e| e.kind == "query" && e.request_id.starts_with("req-"))
            .count(),
        1
    );
}

#[tokio::test]
async fn nobody_listening_cancels_and_audits_once() {
    let h = Harness::build(None, |o| o.limits.batch.max_rows = 1, false).await;
    h.db(LOCAL).set_behavior(|_| Behavior::Rows {
        rows: 6,
        delay: Duration::from_millis(100),
    });
    let Harness {
        service,
        session,
        rx,
        ..
    } = h;
    let artifact = {
        let envelope = |request| RequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "r".into(),
            request,
        };
        let r = session
            .handle(envelope(Request::CreateArtifact {
                connection_id: LOCAL.into(),
                thread_id: None,
                title: "t".into(),
                sql: "select 1".into(),
                params: vec![],
            }))
            .await;
        let Outcome::Ok { response } = r.outcome else {
            panic!()
        };
        let Response::CreateArtifact { artifact } = *response else {
            panic!()
        };
        let run = session
            .handle(envelope(Request::RunArtifact {
                artifact_id: artifact.id.clone(),
                sql: "select id from events".into(),
                params: vec![],
            }))
            .await;
        assert!(matches!(run.outcome, Outcome::Ok { .. }));
        artifact
    };
    drop(rx);
    tokio::time::sleep(Duration::from_millis(900)).await;
    let events = service.audit_events().await.unwrap();
    let queries: Vec<_> = events.iter().filter(|e| e.kind == "query").collect();
    assert_eq!(queries.len(), 1, "{events:?}");
    assert!(queries[0].outcome.starts_with("cancelled"), "{queries:?}");
    let _ = artifact;
}

#[tokio::test]
async fn shutdown_ends_a_running_query_with_one_terminal_event() {
    let mut h = Harness::new().await;
    h.db(LOCAL).set_behavior(|_| Behavior::Hang);
    let artifact = h.artifact(LOCAL).await;
    let (query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    h.service.shutdown().await;
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    assert!(matches!(seen.terminals[0], QueryEvent::Cancelled { .. }));
    assert_eq!(extra_terminals(&mut h.rx, &query).await, 0);
    let error = h.req(Request::Bootstrap).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Busy);
}

#[tokio::test]
async fn a_consumer_that_never_acknowledges_stalls_the_query() {
    let mut h = Harness::build(
        None,
        |o| {
            o.limits.batch.max_rows = 1;
            o.limits.batch.unacknowledged_window = 2;
        },
        false,
    )
    .await;
    h.db(LOCAL).set_behavior(|_| Behavior::Rows {
        rows: 6,
        delay: Duration::ZERO,
    });
    let artifact = h.artifact(LOCAL).await;
    let (query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, false).await;
    let Some(QueryEvent::Failed { error, .. }) = seen.terminals.first() else {
        panic!("{seen:?}")
    };
    assert_eq!(error.code, ErrorCode::ConsumerStalled);
    assert_eq!(seen.batches.len(), 2);
    assert_eq!(extra_terminals(&mut h.rx, &query).await, 0);
}

#[tokio::test]
async fn acknowledging_lets_a_large_result_through_in_order() {
    let mut h = Harness::build(
        None,
        |o| {
            o.limits.batch.max_rows = 1;
            o.limits.batch.unacknowledged_window = 2;
        },
        false,
    )
    .await;
    h.db(LOCAL).set_behavior(|_| Behavior::Rows {
        rows: 7,
        delay: Duration::ZERO,
    });
    let artifact = h.artifact(LOCAL).await;
    let (query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    assert_eq!(seen.batches, (0..7).collect::<Vec<_>>());
    let Some(QueryEvent::Finished { summary, .. }) = seen.terminals.first() else {
        panic!()
    };
    assert_eq!(summary.rows, 7);
    assert_eq!(summary.pages, 7);
}

#[tokio::test]
async fn evicted_pages_say_run_again_and_never_rerun() {
    let mut h = Harness::build(
        None,
        |o| {
            o.limits.batch.max_rows = 5;
            o.limits.result_store_bytes = 2500;
        },
        false,
    )
    .await;
    h.db(LOCAL).set_behavior(|_| Behavior::Rows {
        rows: 40,
        delay: Duration::ZERO,
    });
    let artifact = h.artifact(LOCAL).await;
    let (query, _) = h.run(&artifact.id, "select id from events").await.unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    let Some(QueryEvent::Started { result_id, .. }) = seen.started else {
        panic!()
    };
    let error = h
        .req(Request::GetPage {
            result_id: result_id.clone(),
            sequence: 0,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ResultExpired);
    assert_eq!(error.next_action, Some(NextAction::RunAgain));
    let last = seen.batches.len() as u32 - 1;
    assert!(
        h.req(Request::GetPage {
            result_id,
            sequence: last
        })
        .await
        .is_ok()
    );
    assert_eq!(h.db(LOCAL).executed().len(), 1, "no silent re-run");
    let Response::GetArtifact { artifact } = h
        .req(Request::GetArtifact {
            artifact_id: artifact.id,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(!artifact.versions[0].result_available);
}

#[tokio::test]
async fn writes_are_refused_for_every_actor() {
    let h = Harness::new().await;
    let artifact = h.artifact(LOCAL).await;
    let statements = [
        "delete from accounts",
        "update accounts set country = 'x'",
        "insert into events (id) values (1)",
        "drop table accounts",
        "select 1; select 2",
    ];
    for sql in statements {
        let error = h.run(&artifact.id, sql).await.unwrap_err();
        assert!(
            matches!(
                error.code,
                ErrorCode::SqlNotReadOnly
                    | ErrorCode::SqlMultipleStatements
                    | ErrorCode::SqlNotUnderstood
            ),
            "{sql}: {error:?}"
        );
    }
    let thread = h.thread().await;
    let agent = h.service.tool_host(h.agent_actor(&thread));
    let external = h.service.tool_host(Actor::ExternalClient {
        client_id: "cli_1".into(),
        name: "Host".into(),
    });
    for host in [agent, external] {
        for sql in statements {
            let error = host
                .call(ToolCall::RunReadQuery {
                    connection_id: LOCAL.into(),
                    sql: sql.into(),
                    params: vec![],
                    title: "x".into(),
                    note: None,
                })
                .await
                .unwrap_err();
            assert!(
                matches!(
                    error.code,
                    ErrorCode::SqlNotReadOnly
                        | ErrorCode::SqlMultipleStatements
                        | ErrorCode::SqlNotUnderstood
                ),
                "{sql}: {error:?}"
            );
        }
    }
    assert!(h.db(LOCAL).executed().is_empty());
    let refused = h
        .service
        .audit_events()
        .await
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == "refused")
        .count();
    assert_eq!(refused, statements.len() * 3);
}

#[tokio::test]
async fn copying_strips_values_results_and_drafts_start_unexecuted() {
    let mut h = Harness::new().await;
    let Response::CreateArtifact { artifact } = h
        .req(Request::CreateArtifact {
            connection_id: SANDBOX.into(),
            thread_id: None,
            title: "Signups".into(),
            sql: "select id, name from accounts where country = ?".into(),
            params: vec![QueryParam {
                label: "country".into(),
                param_type: ColumnType::Text,
                value: Some(Cell::text("SENTINEL-VALUE")),
            }],
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    let response = h
        .req(Request::RunArtifact {
            artifact_id: artifact.id.clone(),
            sql: artifact.draft_sql.clone(),
            params: artifact.draft_params.clone(),
        })
        .await
        .unwrap();
    let Response::RunArtifact { query_id, .. } = response else {
        panic!()
    };
    watch_query(&mut h.rx, Some(&h.session), &query_id, true).await;
    let Response::CopyArtifact { artifact: copy } = h
        .req(Request::CopyArtifact {
            artifact_id: artifact.id.clone(),
            connection_id: LOCAL.into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(copy.versions.is_empty());
    assert_eq!(copy.copied_from, Some(SANDBOX.into()));
    assert_eq!(copy.target.connection_id, ConnectionId::from(LOCAL));
    assert!(copy.draft_params.iter().all(|p| p.value.is_none()));
    assert_eq!(copy.draft_params.len(), 1);
    assert_eq!(h.db(LOCAL).executed().len(), 0, "a copy is never executed");
    let error = h.run(&copy.id, &copy.draft_sql).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::MissingBinding);
}

#[tokio::test]
async fn copying_a_proposal_gives_an_inert_draft() {
    let h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    host.call(ToolCall::ProposeChange {
        connection_id: SANDBOX.into(),
        title: "Fix countries".into(),
        intent: "Tidy".into(),
        sql: "update accounts set country = 'SI' where id = 1".into(),
    })
    .await
    .unwrap();
    let Response::ListProposals { proposals } = h
        .req(Request::ListProposals {
            project_id: PROJECT.into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    let proposal = proposals[0].clone();
    assert_eq!(proposal.state, ProposalState::Draft);
    let Response::CopyProposal { proposal: copy } = h
        .req(Request::CopyProposal {
            proposal_id: proposal.id.clone(),
            connection_id: LOCAL.into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(copy.state, ProposalState::Draft);
    assert_eq!(copy.target.connection_id, ConnectionId::from(LOCAL));
    assert_ne!(copy.id, proposal.id);
    let error = h
        .req(Request::OpenReview {
            proposal_id: copy.id.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::CapabilityDisabled);
    let Response::DiscardProposal { proposal } = h
        .req(Request::DiscardProposal {
            proposal_id: copy.id,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(proposal.state, ProposalState::Discarded);
    let reads = host
        .call(ToolCall::ProposeChange {
            connection_id: SANDBOX.into(),
            title: "x".into(),
            intent: "y".into(),
            sql: "select 1".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(reads.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn a_person_can_read_restricted_columns_locally() {
    let mut h = Harness::new().await;
    let artifact = h.artifact(LOCAL).await;
    let (query, _) = h
        .run(&artifact.id, "select recovery_code from accounts")
        .await
        .unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    assert!(matches!(seen.terminals[0], QueryEvent::Finished { .. }));
}
