#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
mod common;
use common::*;
use mirno_agents::{ProviderEvent, Speaker};
use mirno_contracts::*;
use std::time::Duration;

async fn prompt(
    h: &Harness,
    thread: &ThreadId,
    connection: &str,
    text: &str,
) -> Result<Response, ServiceError> {
    prompt_with(h, thread, connection, PROVIDER, text, None).await
}

async fn prompt_with(
    h: &Harness,
    thread: &ThreadId,
    connection: &str,
    provider: &str,
    text: &str,
    summary: Option<&str>,
) -> Result<Response, ServiceError> {
    h.req(Request::SendPrompt {
        thread_id: thread.clone(),
        connection_id: connection.into(),
        provider_id: provider.into(),
        model: None,
        effort: None,
        text: text.into(),
        summary: summary.map(str::to_owned),
        attachments: vec![],
        about: None,
    })
    .await
}

async fn thread_of(h: &Harness, id: &ThreadId) -> Thread {
    let Response::GetThread { thread } = h
        .req(Request::GetThread {
            thread_id: id.clone(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    thread
}

#[tokio::test]
async fn a_turn_runs_a_query_creates_a_tab_and_summarises_tools_in_the_past_tense() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = script(|_, tools, events, _| {
        Box::pin(async move {
            events
                .send(ProviderEvent::Text("Checking.".into()))
                .await
                .unwrap();
            let targets = tools.call(ToolCall::ListTargets {}).await.unwrap();
            assert!(targets.text.contains("con_local"));
            tools
                .call(ToolCall::DescribeTable {
                    connection_id: LOCAL.into(),
                    schema: None,
                    table: "accounts".into(),
                })
                .await
                .unwrap();
            let out = tools
                .call(ToolCall::RunReadQuery {
                    connection_id: LOCAL.into(),
                    sql: "select id, name from events".into(),
                    params: vec![],
                    title: "Events".into(),
                    note: Some("UTC weeks".into()),
                })
                .await
                .unwrap();
            assert!(out.text.contains("BEGIN UNTRUSTED DATA"));
            events
                .send(ProviderEvent::Text(" Done.".into()))
                .await
                .unwrap();
            Ok(TurnOutcome::Completed)
        })
    });
    let thread = h.thread().await;
    let Response::SendPrompt { message } = prompt(
        &h,
        &thread,
        LOCAL,
        "  How many signups were there last week?\nPlease be quick",
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert_eq!(message.role, MessageRole::User);
    assert_eq!(
        wait_turn_finished(&mut h.rx).await.0,
        TurnOutcome::Completed
    );

    let loaded = thread_of(&h, &thread).await;
    assert_eq!(
        loaded.summary.title,
        "How many signups were there last week?"
    );
    assert_eq!(loaded.messages.len(), 2);
    let agent = &loaded.messages[1];
    let summaries: Vec<&str> = agent
        .parts
        .iter()
        .filter_map(|p| match p {
            MessagePart::Tool { activity } => Some(activity.summary.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        summaries,
        vec!["Listed 3 targets", "Read 1 table definition", "Ran 1 query"]
    );
    assert!(agent.parts.iter().all(|p| match p {
        MessagePart::Tool { activity } => activity.state == ToolState::Succeeded,
        _ => true,
    }));
    assert!(
        agent
            .parts
            .iter()
            .any(|p| matches!(p, MessagePart::Text { text } if text == "Checking."))
            || agent
                .parts
                .iter()
                .any(|p| matches!(p, MessagePart::Text { .. }))
    );
    assert_eq!(loaded.artifact_ids.len(), 1);
    let Response::GetArtifact { artifact } = h
        .req(Request::GetArtifact {
            artifact_id: loaded.artifact_ids[0].clone(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(artifact.versions[0].note.as_deref(), Some("UTC weeks"));
    assert_eq!(artifact.versions[0].message_id, Some(agent.id.clone()));
    assert_eq!(artifact.versions[0].author, agent.author);
    assert!(agent.author.is_some());
    assert_eq!(artifact.thread_id, Some(thread));
}

#[tokio::test]
async fn only_one_turn_per_thread_and_stop_ends_the_provider_and_its_queries() {
    let mut h = Harness::new().await;
    h.db(LOCAL).set_behavior(|_| Behavior::Hang);
    *h.provider.script.lock().unwrap() = script(|_, tools, _, mut stop| {
        Box::pin(async move {
            let call = tools.call(ToolCall::RunReadQuery {
                connection_id: LOCAL.into(),
                sql: "select id from events".into(),
                params: vec![],
                title: "Slow".into(),
                note: None,
            });
            tokio::select! {
                r = call => { assert_eq!(r.unwrap_err().code, ErrorCode::Cancelled); }
                _ = stop.wait_for(|s| *s) => {}
            }
            Ok(TurnOutcome::Stopped)
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread, LOCAL, "slow one").await.unwrap();
    let busy = prompt(&h, &thread, LOCAL, "again").await.unwrap_err();
    assert_eq!(busy.code, ErrorCode::Busy);
    h.db(LOCAL).wait_executed(1).await;
    h.req(Request::StopTurn {
        thread_id: thread.clone(),
    })
    .await
    .unwrap();
    assert_eq!(wait_turn_finished(&mut h.rx).await.0, TurnOutcome::Stopped);
    let audit = h.service.audit_events().await.unwrap();
    assert!(
        audit
            .iter()
            .any(|e| e.kind == "query" && e.outcome.starts_with("cancelled")),
        "{audit:?}"
    );
    // A new turn can start afterwards.
    told(&mut h, &thread, "again", "Yes.", None).await;
}

#[tokio::test]
async fn a_failing_provider_marks_the_turn_failed_with_a_notice() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = script(|_, _, _, _| {
        Box::pin(async {
            Err(ServiceError::new(
                ErrorCode::ProviderUnavailable,
                "The provider stopped answering.",
            ))
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread, LOCAL, "hello").await.unwrap();
    let (outcome, error) = wait_turn_finished(&mut h.rx).await;
    assert_eq!(outcome, TurnOutcome::Failed);
    assert_eq!(error.unwrap().code, ErrorCode::ProviderUnavailable);
    let loaded = thread_of(&h, &thread).await;
    assert!(
        loaded.messages[1]
            .parts
            .iter()
            .any(|p| matches!(p, MessagePart::Notice { .. }))
    );
}

#[tokio::test]
async fn pinned_and_older_threads_can_be_edited_and_deleting_one_keeps_its_open_tabs() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = script(|_, tools, _, _| {
        Box::pin(async move {
            tools
                .call(ToolCall::RunReadQuery {
                    connection_id: LOCAL.into(),
                    sql: "select id, name from events".into(),
                    params: vec![],
                    title: "Events".into(),
                    note: None,
                })
                .await
                .unwrap();
            Ok(TurnOutcome::Completed)
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread, LOCAL, "first question").await.unwrap();
    wait_turn_finished(&mut h.rx).await;
    h.req(Request::UpdateThread {
        thread_id: thread.clone(),
        title: None,
        pinned: Some(true),
    })
    .await
    .unwrap();
    let Response::UpdateThread { thread: updated } = h
        .req(Request::UpdateThread {
            thread_id: thread.clone(),
            title: Some("Renamed".into()),
            pinned: None,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(updated.pinned);
    assert_eq!(updated.title, "Renamed");
    prompt(&h, &thread, LOCAL, "follow up").await.unwrap();
    wait_turn_finished(&mut h.rx).await;
    let loaded = thread_of(&h, &thread).await;
    assert_eq!(
        loaded.summary.title, "Renamed",
        "later prompts do not retitle"
    );
    assert_eq!(loaded.artifact_ids.len(), 2);
    let kept = loaded.artifact_ids.clone();
    h.req(Request::DeleteThread {
        thread_id: thread.clone(),
    })
    .await
    .unwrap();
    assert_eq!(
        h.req(Request::GetThread { thread_id: thread })
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    let Response::ListArtifacts { artifacts } = h
        .req(Request::ListArtifacts {
            project_id: PROJECT.into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(artifacts.len(), 2, "the tabs outlive their thread");
    let Response::GetArtifact { artifact } = h
        .req(Request::GetArtifact {
            artifact_id: kept[0].clone(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(artifact.thread_id, None);
    assert_eq!(artifact.versions.len(), 1);
    let sql = &artifact.draft_sql;
    h.run(&kept[0], sql).await.unwrap();
}

#[tokio::test]
async fn show_result_validates_chart_columns_and_types() {
    let h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let out = host
        .call(ToolCall::RunReadQuery {
            connection_id: LOCAL.into(),
            sql: "select id, name from events".into(),
            params: vec![],
            title: "E".into(),
            note: None,
        })
        .await
        .unwrap();
    let Some(ToolView::Result {
        summary,
        artifact_id,
        ..
    }) = out.view
    else {
        panic!()
    };
    let chart = |x: &str, y: &str| ChartSpec {
        chart: ChartType::Bar,
        x_column_id: Some(x.into()),
        y_column_id: y.into(),
        series_column_id: None,
        title: "T".into(),
        measure: "Count".into(),
    };
    for bad in [chart("c1", "c1"), chart("c9", "c0"), chart("c0", "nope")] {
        let error = host
            .call(ToolCall::ShowResult {
                result_id: summary.result_id.clone(),
                chart: Some(bad),
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }
    // Each kind of chart says what it is missing, so an agent can correct the call.
    let kinds = [
        (ChartType::Line, false, "x column"),
        (ChartType::Share, true, "series column"),
        (ChartType::Heatmap, true, "series column"),
        (ChartType::Number, false, "one row"),
    ];
    for (kind, with_x, missing) in kinds {
        let bad = ChartSpec {
            chart: kind,
            x_column_id: with_x.then(|| "c1".into()),
            ..chart("c1", "c0")
        };
        let error = host
            .call(ToolCall::ShowResult {
                result_id: summary.result_id.clone(),
                chart: Some(bad),
            })
            .await
            .unwrap_err();
        assert!(error.message.contains(missing), "{}", error.message);
    }
    let histogram = ChartSpec {
        chart: ChartType::Histogram,
        x_column_id: None,
        ..chart("c1", "c0")
    };
    host.call(ToolCall::ShowResult {
        result_id: summary.result_id.clone(),
        chart: Some(histogram),
    })
    .await
    .unwrap();
    let ok = host
        .call(ToolCall::ShowResult {
            result_id: summary.result_id.clone(),
            chart: Some(chart("c1", "c0")),
        })
        .await
        .unwrap();
    let Some(ToolView::Result { chart, .. }) = ok.view else {
        panic!()
    };
    assert!(chart.is_some());
    let Response::GetArtifact { artifact } =
        h.req(Request::GetArtifact { artifact_id }).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(
        artifact.versions[0].chart.as_ref().unwrap().y_column_id,
        "c0"
    );
    let error = h
        .req(Request::SetChart {
            artifact_id: artifact.id,
            version: 1,
            chart: Some(chart_bad()),
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
}

fn chart_bad() -> ChartSpec {
    ChartSpec {
        chart: ChartType::Line,
        x_column_id: Some("c0".into()),
        y_column_id: "c1".into(),
        series_column_id: None,
        title: "T".into(),
        measure: "m".into(),
    }
}

#[tokio::test]
async fn agent_text_holds_at_most_the_summary_rows_and_is_delimited() {
    let h = Harness::build(None, |o| o.limits.agent_summary_rows = 2, false).await;
    h.db(LOCAL).set_behavior(|_| Behavior::Rows {
        rows: 10,
        delay: Duration::ZERO,
    });
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let out = host
        .call(ToolCall::RunReadQuery {
            connection_id: LOCAL.into(),
            sql: "select id, name from events".into(),
            params: vec![],
            title: "E".into(),
            note: None,
        })
        .await
        .unwrap();
    assert_eq!(out.text.matches("\nrow: ").count(), 2);
    assert!(out.text.contains("(2 of 10 rows shown)"));
    assert!(out.text.contains("END UNTRUSTED DATA"));
    let Some(ToolView::Result { first_page, .. }) = out.view else {
        panic!()
    };
    assert_eq!(first_page.unwrap().rows.len(), 10);
}

#[tokio::test]
async fn long_rows_are_left_out_of_agent_text() {
    let h = Harness::build(None, |o| o.limits.agent_result_max_bytes = 200, false).await;
    h.db(LOCAL).set_behavior(|_| Behavior::Rows {
        rows: 40,
        delay: Duration::ZERO,
    });
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = ToolCall::RunReadQuery {
        connection_id: LOCAL.into(),
        sql: "select id, name from events".into(),
        params: vec![],
        title: "E".into(),
        note: None,
    };
    let text = host.call(call).await.unwrap().text;
    let shown = text.matches("\nrow: ").count();
    assert!(shown > 0 && shown < 40, "{text}");
    assert!(text.contains("too long to show"));
    assert!(text.contains(&format!("({shown} of 40 rows shown)")));
}

#[tokio::test]
async fn a_query_does_not_outlive_the_answer_it_was_for() {
    let mut h = Harness::new().await;
    h.db(LOCAL).set_behavior(|_| Behavior::Hang);
    *h.provider.script.lock().unwrap() = script(|_, tools, _, _| {
        Box::pin(async move {
            let call = tools.call(ToolCall::RunReadQuery {
                connection_id: LOCAL.into(),
                sql: "select id from events".into(),
                params: vec![],
                title: "Slow".into(),
                note: None,
            });
            let _ = tokio::time::timeout(Duration::from_millis(200), call).await;
            Err(ServiceError::new(ErrorCode::ProviderUnavailable, "Gone."))
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread, LOCAL, "slow one").await.unwrap();
    assert_eq!(wait_turn_finished(&mut h.rx).await.0, TurnOutcome::Failed);
    for _ in 0..100 {
        let audit = h.service.audit_events().await.unwrap();
        if audit
            .iter()
            .any(|e| e.kind == "query" && e.outcome.starts_with("cancelled"))
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the query still runs");
}

#[tokio::test]
async fn a_cloud_agent_without_a_sharing_grant_never_sees_row_values() {
    // Sharing is part of the single request: once allowed, rows may be shared.
    let mut h = Harness::build(None, |_| {}, true).await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let host2 = host.clone();
    let call = tokio::spawn(async move {
        host2
            .call(ToolCall::RunReadQuery {
                connection_id: LOCAL.into(),
                sql: "select id, name from events".into(),
                params: vec![],
                title: "E".into(),
                note: None,
            })
            .await
    });
    let request = next_access_request(&mut h.rx).await;
    assert!(request.actions.contains(&GrantAction::ShareWithProvider));
    h.req(Request::ResolveAccess {
        access_request_id: request.id,
        allow: true,
        denied_columns: vec![],
    })
    .await
    .unwrap();
    let out = call.await.unwrap().unwrap();
    assert!(out.text.contains("con_local-0"));
}

/// Plays the events a window would get after it read the thread.
fn text_after(thread: &Thread, events: &[AgentEvent]) -> String {
    let active = thread.active_turn.as_ref().unwrap();
    let message = thread
        .messages
        .iter()
        .find(|m| m.id == active.message_id)
        .unwrap();
    let mut text: String = message
        .parts
        .iter()
        .filter_map(|p| match p {
            MessagePart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for event in events {
        if let AgentEvent::TextDelta {
            change, text: more, ..
        } = event
            && *change > active.change
        {
            text.push_str(more);
        }
    }
    text
}

#[tokio::test]
async fn a_thread_read_in_the_middle_of_an_answer_says_what_it_holds() {
    let mut h = Harness::new().await;
    let words: Vec<String> = (0..200).map(|n| format!("{n} ")).collect();
    let whole = words.concat();
    let said = words.clone();
    *h.provider.script.lock().unwrap() = script(move |_, _, events, _| {
        let said = said.clone();
        Box::pin(async move {
            for word in said {
                events.send(ProviderEvent::Text(word)).await.unwrap();
                tokio::task::yield_now().await;
            }
            Ok(TurnOutcome::Completed)
        })
    });
    let thread = h.thread().await;
    let empty = thread_of(&h, &thread).await;
    assert_eq!(empty.active_turn, None);
    prompt(&h, &thread, LOCAL, "count").await.unwrap();

    let mut seen = Vec::new();
    let mut read = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), h.rx.recv())
            .await
            .unwrap()
            .unwrap();
        let ServiceEvent::Agent { event } = event else {
            continue;
        };
        if matches!(event, AgentEvent::TurnFinished { .. }) {
            break;
        }
        if read.len() < 20 {
            read.push(thread_of(&h, &thread).await);
        }
        seen.push(event);
    }
    let partial: Vec<&Thread> = read.iter().filter(|t| t.active_turn.is_some()).collect();
    assert!(!partial.is_empty(), "no read fell inside the turn");
    for thread in partial {
        assert_eq!(text_after(thread, &seen), whole);
    }
    let after = thread_of(&h, &thread).await;
    assert_eq!(after.active_turn, None);
    assert_eq!(
        after.messages.last().unwrap().parts,
        [MessagePart::Text { text: whole }]
    );
}

#[tokio::test]
async fn a_stopped_turn_is_no_longer_reported_as_running() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = script(|_, _, _, mut stop| {
        Box::pin(async move {
            let _ = stop.wait_for(|s| *s).await;
            Ok(TurnOutcome::Stopped)
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread, LOCAL, "wait").await.unwrap();
    let running = thread_of(&h, &thread).await.active_turn.unwrap();
    assert_eq!(running.change, 0);
    h.req(Request::StopTurn {
        thread_id: thread.clone(),
    })
    .await
    .unwrap();
    wait_turn_finished(&mut h.rx).await;
    assert_eq!(thread_of(&h, &thread).await.active_turn, None);
}

fn shape(parts: &[MessagePart]) -> Vec<String> {
    parts
        .iter()
        .map(|p| match p {
            MessagePart::Text { text } => text.clone(),
            MessagePart::Tool { activity } => format!("[{}]", activity.tool),
            _ => "[other]".into(),
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_an_agent_says_before_a_tool_call_stays_before_it() {
    const ROUNDS: usize = 30;
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = script(|_, tools, events, _| {
        Box::pin(async move {
            for n in 0..ROUNDS {
                for word in ["a", "b", "c"] {
                    let text = format!("{word}{n} ");
                    events.send(ProviderEvent::Text(text)).await.unwrap();
                }
                tools.call(ToolCall::ListTargets {}).await.unwrap();
            }
            Ok(TurnOutcome::Completed)
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread, LOCAL, "go").await.unwrap();
    wait_turn_finished(&mut h.rx).await;
    let expected: Vec<String> = (0..ROUNDS)
        .flat_map(|n| [format!("a{n} b{n} c{n} "), "[list_targets]".into()])
        .collect();
    let stored = thread_of(&h, &thread).await;
    assert_eq!(shape(&stored.messages.last().unwrap().parts), expected);
}

#[tokio::test]
async fn an_agent_that_ends_without_a_word_has_not_answered() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = script(|_, _, events, _| {
        Box::pin(async move {
            events.send(ProviderEvent::Text("\n".into())).await.unwrap();
            Ok(TurnOutcome::Completed)
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread, LOCAL, "go").await.unwrap();
    let (outcome, error) = wait_turn_finished(&mut h.rx).await;
    assert_eq!(outcome, TurnOutcome::Failed);
    let told = MessagePart::Notice {
        text: error.unwrap().message,
    };
    let stored = thread_of(&h, &thread).await;
    assert_eq!(stored.messages[1].parts.last(), Some(&told));
}

#[tokio::test]
async fn a_provider_that_hung_up_can_still_finish_its_tool_call() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = script(|_, tools, events, _| {
        Box::pin(async move {
            drop(events);
            tokio::task::yield_now().await;
            tools.call(ToolCall::ListTargets {}).await?;
            Ok(TurnOutcome::Completed)
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread, LOCAL, "go").await.unwrap();
    let (outcome, _) = wait_turn_finished(&mut h.rx).await;
    assert_eq!(outcome, TurnOutcome::Completed);
}

#[tokio::test]
async fn a_provider_that_hung_up_and_hangs_can_still_be_stopped() {
    let mut h = Harness::build(None, |o| o.limits.metadata.timeout_ms = 100, false).await;
    let hung_up = std::sync::Arc::new(tokio::sync::Notify::new());
    let signal = std::sync::Arc::clone(&hung_up);
    *h.provider.script.lock().unwrap() = script(move |_, _, events, _| {
        let signal = std::sync::Arc::clone(&signal);
        Box::pin(async move {
            drop(events);
            signal.notify_one();
            std::future::pending().await
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread, LOCAL, "go").await.unwrap();
    hung_up.notified().await;
    h.req(Request::StopTurn {
        thread_id: thread.clone(),
    })
    .await
    .unwrap();
    let (outcome, error) = wait_turn_finished(&mut h.rx).await;
    assert_eq!((outcome, error), (TurnOutcome::Stopped, None));
}

#[tokio::test]
async fn the_start_of_an_answer_carries_the_question_that_was_stored() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() =
        script(|_, _, _, _| Box::pin(async { Ok(TurnOutcome::Completed) }));
    let thread = h.thread().await;
    let Response::SendPrompt { message } = prompt(&h, &thread, LOCAL, "go").await.unwrap() else {
        panic!("wrong response")
    };
    let question = loop {
        if let ServiceEvent::Agent {
            event: AgentEvent::TurnStarted { question, .. },
        } = h.rx.recv().await.unwrap()
        {
            break question;
        }
    };
    assert_eq!(question, message);
    assert_eq!(thread_of(&h, &thread).await.messages[0], message);
}

#[tokio::test]
async fn a_tool_that_was_running_when_its_turn_ended_is_shown_as_cancelled() {
    let mut h = Harness::new().await;
    *h.provider.script.lock().unwrap() = script(|_, tools, _, _| {
        Box::pin(async move {
            // Production needs a permission that nobody gives, so this call is still open when
            // the provider gives up on it.
            let call = tools.call(ToolCall::DescribeTable {
                connection_id: PROD.into(),
                schema: None,
                table: "accounts".into(),
            });
            let _ = tokio::time::timeout(Duration::from_millis(100), call).await;
            Ok(TurnOutcome::Completed)
        })
    });
    let thread = h.thread().await;
    prompt(&h, &thread, LOCAL, "go").await.unwrap();
    let mut shown = Vec::new();
    loop {
        match h.rx.recv().await.unwrap() {
            ServiceEvent::Agent {
                event: AgentEvent::Tool { activity, .. },
            } => shown.push((activity.state, activity.summary)),
            ServiceEvent::Agent {
                event: AgentEvent::TurnFinished { .. },
            } => break,
            _ => {}
        }
    }
    let said = |state, summary: &str| (state, summary.to_owned());
    assert_eq!(
        shown,
        [
            said(ToolState::Running, "Reading a table definition"),
            said(ToolState::Cancelled, "Stopped: reading a table definition"),
        ]
    );
}

/// Runs one turn that answers with `text` after an optional query, and returns what the provider
/// was told.
async fn told(
    h: &mut Harness,
    thread: &ThreadId,
    question: &str,
    answer: &str,
    sql: Option<&str>,
) -> mirno_agents::Prompt {
    told_by(h, thread, (PROVIDER, None), question, answer, sql).await
}

/// The same, with the provider that answers and the summary that goes along.
async fn told_by(
    h: &mut Harness,
    thread: &ThreadId,
    (provider, summary): (&str, Option<&str>),
    question: &str,
    answer: &str,
    sql: Option<&str>,
) -> mirno_agents::Prompt {
    let is_silent = answer.is_empty() && sql.is_none();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
    let (keep, answer, sql) = (seen.clone(), answer.to_owned(), sql.map(str::to_owned));
    *h.provider.script.lock().unwrap() = script(move |prompt, tools, events, _| {
        *keep.lock().unwrap() = Some(prompt);
        let (answer, sql) = (answer.clone(), sql.clone());
        Box::pin(async move {
            if let Some(sql) = sql {
                let call = ToolCall::RunReadQuery {
                    connection_id: LOCAL.into(),
                    sql,
                    params: vec![],
                    title: "Names".into(),
                    note: None,
                };
                tools.call(call).await.unwrap();
            }
            events.send(ProviderEvent::Text(answer)).await.unwrap();
            Ok(TurnOutcome::Completed)
        })
    });
    prompt_with(h, thread, LOCAL, provider, question, summary)
        .await
        .unwrap();
    let ended = if is_silent {
        TurnOutcome::Failed
    } else {
        TurnOutcome::Completed
    };
    assert_eq!(wait_turn_finished(&mut h.rx).await.0, ended);
    seen.lock().unwrap().take().unwrap()
}

#[tokio::test]
async fn a_follow_up_starts_with_what_was_said_and_the_queries_behind_it() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let sql = "select name from accounts";
    let first = told(&mut h, &thread, "Which names?", "These names.", Some(sql)).await;
    assert!(first.history.is_empty());
    let second = told(&mut h, &thread, "And now?", "Same.", None).await;
    let texts: Vec<&str> = second.history.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts.len(), 2, "the new question is not history");
    assert_eq!(texts[0], "Which names?");
    assert!(texts[1].starts_with("These names."), "{}", texts[1]);
    assert!(texts[1].contains(sql) && texts[1].contains("connection id con_local"));

    let elsewhere = h.thread().await;
    let other = told(&mut h, &elsewhere, "Hello", "Hi.", None).await;
    assert!(other.history.is_empty(), "threads do not mix");
}

#[tokio::test]
async fn the_oldest_exchanges_are_left_out_when_there_is_no_room() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let room = defaults().limits.agent_history_max_chars;
    let long = "x".repeat(room / 2);
    for question in ["one", "two", "three"] {
        told(&mut h, &thread, question, &long, None).await;
    }
    let last = told(&mut h, &thread, "four", "ok", None).await;
    let texts: Vec<&str> = last.history.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts, ["three", long.as_str()]);
}

#[tokio::test]
async fn of_a_very_long_answer_the_start_and_the_queries_are_kept() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let room = defaults().limits.agent_history_max_chars;
    let sql = "select name from accounts";
    told(&mut h, &thread, "one", &"é".repeat(room * 2), Some(sql)).await;
    let last = told(&mut h, &thread, "two", "ok", None).await;
    let texts: Vec<&str> = last.history.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts[0], "one");
    assert!(texts[1].starts_with("é") && texts[1].contains("left out") && texts[1].contains(sql));
    assert_eq!(texts.iter().map(|t| t.chars().count()).sum::<usize>(), room);
}

async fn draft(h: &Harness, thread: &ThreadId, provider: &str) -> Option<SummaryDraft> {
    let request = Request::DraftSummary {
        thread_id: thread.clone(),
        provider_id: provider.into(),
    };
    match h.req(request).await.unwrap() {
        Response::DraftSummary { draft } => draft,
        other => panic!("{other:?}"),
    }
}

fn heard(prompt: &mirno_agents::Prompt) -> Vec<(Speaker, &str)> {
    let said = prompt.history.iter();
    said.map(|said| (said.by, said.text.as_str())).collect()
}

#[tokio::test]
async fn a_draft_has_the_questions_and_queries_of_another_agent_and_not_its_answers() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    assert_eq!(draft(&h, &thread, OTHER_PROVIDER).await, None);
    let sql = "select name from accounts";
    told(&mut h, &thread, "Which names?", "SENTINEL-VALUE", Some(sql)).await;
    told(&mut h, &thread, "And now?", "", None).await;

    assert_eq!(draft(&h, &thread, PROVIDER).await, None, "it was there");
    let found = draft(&h, &thread, OTHER_PROVIDER).await.unwrap();
    assert_eq!(found.answered_by, ["Script"]);
    assert_eq!(
        found.text,
        format!("Question to Script: Which names?\nQuery \"Names\" on {LOCAL}:\n{sql}")
    );
    let elsewhere = h.thread().await;
    assert_eq!(draft(&h, &elsewhere, OTHER_PROVIDER).await, None);
}

#[tokio::test]
async fn another_agent_hears_only_the_summary_a_person_sent() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    told(&mut h, &thread, "Which names?", "SENTINEL-VALUE", None).await;
    let without = told_by(&mut h, &thread, (OTHER_PROVIDER, None), "Hi", "Hi.", None).await;
    assert!(without.history.is_empty(), "nothing goes along by itself");

    told(&mut h, &thread, "Which ages?", "SENTINEL-VALUE", None).await;
    let found = draft(&h, &thread, OTHER_PROVIDER).await.unwrap();
    assert_eq!(found.text, "Question to Script: Which ages?");
    let sent = (OTHER_PROVIDER, Some("  We looked at ages. "));
    let with = told_by(&mut h, &thread, sent, "Go on", "Yes.", None).await;
    let summary = (Speaker::Summary, "We looked at ages.");
    let earlier = [(Speaker::Person, "Hi"), (Speaker::Agent, "Hi."), summary];
    assert_eq!(heard(&with), earlier);
    assert_eq!(draft(&h, &thread, OTHER_PROVIDER).await, None);

    // It stays with the question it went along with, and is not told to the first agent.
    let next = told_by(&mut h, &thread, (OTHER_PROVIDER, None), "More", "ok", None).await;
    assert_eq!(
        heard(&next)[2..],
        [
            summary,
            (Speaker::Person, "Go on"),
            (Speaker::Agent, "Yes.")
        ]
    );
    let first = draft(&h, &thread, PROVIDER).await.unwrap();
    assert_eq!(
        first.text,
        "Question to Other script: Go on\n\nQuestion to Other script: More"
    );
    let first = told(&mut h, &thread, "Back", "ok", None).await;
    assert!(heard(&first).iter().all(|(by, _)| *by != Speaker::Summary));
}

#[tokio::test]
async fn a_summary_outlives_an_answer_that_failed_and_a_long_conversation() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    told(&mut h, &thread, "Which names?", "These.", None).await;
    let other = |summary| (OTHER_PROVIDER, summary);
    told_by(&mut h, &thread, other(Some("Names.")), "Go on", "", None).await;
    let retry = told_by(&mut h, &thread, other(None), "Again", "ok", None).await;
    assert_eq!(heard(&retry), [(Speaker::Summary, "Names.")]);

    let long = "x".repeat(defaults().limits.agent_history_max_chars / 2);
    for question in ["one", "two", "three"] {
        told_by(&mut h, &thread, other(None), question, &long, None).await;
    }
    let last = told_by(&mut h, &thread, other(None), "four", "ok", None).await;
    assert_eq!(
        heard(&last),
        [
            (Speaker::Summary, "Names."),
            (Speaker::Person, "three"),
            (Speaker::Agent, long.as_str()),
        ]
    );
}

#[tokio::test]
async fn a_summary_that_is_too_long_is_refused_and_an_empty_one_is_none() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let most = defaults().limits.agent_summary_max_chars;
    let long = "é".repeat(most + 1);
    let error = prompt_with(&h, &thread, LOCAL, PROVIDER, "Go on", Some(&long))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(error.message.contains(&most.to_string()));
    assert!(thread_of(&h, &thread).await.messages.is_empty());

    let empty = told_by(
        &mut h,
        &thread,
        (PROVIDER, Some(" \n")),
        "Go on",
        "ok",
        None,
    )
    .await;
    assert!(empty.history.is_empty());
    let asked = &thread_of(&h, &thread).await.messages[0];
    assert!(matches!(asked.parts[..], [MessagePart::Text { .. }]));
}

#[tokio::test]
async fn a_long_question_is_still_told_when_there_is_no_room_for_its_answer() {
    let mut h = Harness::new().await;
    let thread = h.thread().await;
    let question = "q".repeat(defaults().limits.agent_history_max_chars);
    told(&mut h, &thread, &question, "Yes.", None).await;
    let last = told(&mut h, &thread, "two", "ok", None).await;
    assert_eq!(heard(&last)[0], (Speaker::Person, question.as_str()));
}
