//! The connection check.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[tokio::test]
async fn a_check_reports_version_identity_and_agent_access() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let report = check(&h, draft(&p, "A"), password(SENTINEL)).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    assert_eq!(report.server.as_ref().unwrap().server_version, "fake 1");
    assert_eq!(report.identity, IdentityFinding::WillBeLearned);
    assert_eq!(report.agent_access, AgentAccess::Allowed);
    assert!(matches!(report.access_script, AccessScript::Script { .. }));
    assert!(
        h.connector
            .attempts
            .lock()
            .unwrap()
            .iter()
            .all(|(_, role, _)| *role == mirno_drivers::SessionRole::Metadata)
    );
    *db.safe_reads.lock().unwrap() =
        Capability::disabled("The account can write.\nIt owns tables.");
    let report = check(&h, draft(&p, "A"), password(SENTINEL)).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    assert_eq!(
        report.agent_access,
        AgentAccess::Refused {
            reasons: vec!["The account can write.".into(), "It owns tables.".into()]
        }
    );
    assert!(!serde_json::to_string(&report).unwrap().contains(SENTINEL));
}

#[tokio::test]
async fn a_check_counts_the_tables_in_words_that_fit_the_number() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    for (count, said) in [
        (0, "Read 0 tables and views."),
        (1, "Read 1 table or view."),
        (2, "Read 2 tables and views."),
    ] {
        let tables = default_catalog().into_iter().take(count).collect();
        *db.catalog.lock().unwrap() = tables;
        let report = check(&h, draft(&p, "A"), password(SENTINEL)).await;
        let step = |one: &&CheckStep| one.step == CheckStepKind::Catalog;
        assert_eq!(report.steps.iter().find(step).unwrap().message, said);
    }
}

#[tokio::test]
async fn a_failed_connection_is_told_apart_as_tls_login_or_connect() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    use mirno_drivers::FailureCategory as C;
    let cases = [
        (C::Tls, CheckStepKind::Tls),
        (C::Login, CheckStepKind::Login),
        (C::Transport, CheckStepKind::Connect),
        (C::Ssh, CheckStepKind::Ssh),
        (C::Database, CheckStepKind::Database),
    ];
    for (category, kind) in cases {
        h.connector.failures.lock().unwrap().insert(
            "db.test:5432".into(),
            mirno_drivers::DriverError::new(ErrorCode::ConnectionFailed, "Failed.")
                .in_category(category),
        );
        let report = check(&h, draft(&p, "A"), password(SENTINEL)).await;
        assert_eq!(report.outcome, CheckOutcome::Failed);
        let last = report.steps.last().unwrap();
        assert_eq!((last.step, last.status), (kind, StepStatus::Failed));
    }
}

#[tokio::test]
async fn a_slow_server_ends_the_check_with_the_steps_so_far() {
    let h = Harness::build(
        None,
        |o| {
            o.setup.check_deadline_ms = 200;
            o.limits.metadata.timeout_ms = 5000;
        },
        false,
    )
    .await;
    add_server(&h, "db.test:5432");
    h.connector.delay_ms.store(3000, Ordering::SeqCst);
    let p = project(&h, "Mine").await;
    let started = std::time::Instant::now();
    let report = check(&h, draft(&p, "A"), keep()).await;
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(report.outcome, CheckOutcome::Failed);
    assert!(
        report
            .steps
            .iter()
            .any(|s| s.step == CheckStepKind::Transport && s.status == StepStatus::Passed)
    );
    assert!(
        report
            .steps
            .last()
            .unwrap()
            .message
            .contains("ran out of time")
    );
}

/// An SSH host may take its time to let someone in. Reading a table list may not.
#[tokio::test]
async fn connecting_may_take_longer_than_a_question_about_the_database() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    h.connector.limit_ms.store(5_000, Ordering::SeqCst);
    h.connector.delay_ms.store(600, Ordering::SeqCst);
    let p = project(&h, "Mine").await;
    let report = check(&h, draft(&p, "A"), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
}

#[tokio::test]
async fn the_ssh_host_is_asked_for_the_key_that_is_on_file() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let pinned = ssh_draft(&p, Some(TestProbe::FINGERPRINT));
    check(&h, pinned.clone(), keep()).await;
    let (c, _, _) = save(&h, pinned, keep()).await.unwrap();
    check(&h, edit(&c, ssh_draft(&p, None)), keep()).await;
    let on_file = Some(TestProbe::FINGERPRINT.to_owned());
    assert_eq!(
        *h.probe.pins.lock().unwrap(),
        vec![on_file.clone(), on_file]
    );
}

/// A file on a disk that does not answer. The runtime has one thread for file work and it is taken,
/// so the question about the file never gets an answer.
#[test]
fn a_file_that_does_not_answer_is_the_step_that_ran_out_of_time() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let report = runtime.block_on(async {
        let h = Harness::build(None, |o| o.setup.check_deadline_ms = 200, false).await;
        let p = project(&h, "Mine").await;
        let mut d = draft(&p, "A");
        d.endpoint = DraftEndpoint::Sqlite {
            path: full_path("nowhere/slow.db"),
        };
        let (release, held) = std::sync::mpsc::channel::<()>();
        let disk = tokio::task::spawn_blocking(move || held.recv());
        let report = check(&h, d, keep()).await;
        drop(release);
        assert!(disk.await.unwrap().is_err());
        report
    });
    assert_eq!(report.outcome, CheckOutcome::Failed);
    let steps: Vec<_> = report.steps.iter().map(|s| (s.step, s.status)).collect();
    assert_eq!(steps, [(CheckStepKind::File, StepStatus::Failed)]);
    assert!(report.steps[0].message.contains("ran out of time"));
}

fn pinned_name(p: &ProjectId, name: &str) -> ConnectionDraft {
    let mut d = ssh_draft(p, Some(TestProbe::FINGERPRINT));
    d.name = name.into();
    d
}

#[tokio::test]
async fn an_unknown_or_changed_ssh_host_key_stops_the_check_before_login() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let report = check(&h, ssh_draft(&p, None), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::NeedsHostKey);
    let finding = report.host_key.unwrap();
    assert_eq!(finding.fingerprint, TestProbe::FINGERPRINT);
    assert_eq!(finding.algorithm, "ssh-ed25519");
    assert_eq!(finding.pinned_fingerprint, None);
    assert!(h.connector.attempts.lock().unwrap().is_empty());
    // Saving without a pinned key is refused.
    assert!(save(&h, ssh_draft(&p, None), keep()).await.is_err());
    // Once accepted, the fingerprint is part of the draft and the check goes on.
    let pinned = ssh_draft(&p, Some(TestProbe::FINGERPRINT));
    let report = check(&h, pinned.clone(), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    // A different key than the pinned one stops again and shows both.
    let other = "SHA256:ZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZ";
    let report = check(&h, ssh_draft(&p, Some(other)), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::NeedsHostKey);
    assert_eq!(
        report.host_key.unwrap().pinned_fingerprint.as_deref(),
        Some(other)
    );
    let (c, _, _) = save(&h, pinned, keep()).await.unwrap();
    assert!(c.user_defined);
    // A form that lost the pinned key cannot turn a changed key into a first meeting.
    let old = ssh_draft(&p, Some(other));
    let mut renamed = old.clone();
    renamed.name = "Tunnel 2".into();
    let (c, _, _) = save(&h, renamed, keep()).await.unwrap();
    let report = check(&h, edit(&c, ssh_draft(&p, None)), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::NeedsHostKey);
    assert_eq!(
        report.host_key.unwrap().pinned_fingerprint.as_deref(),
        Some(other)
    );
    // The same key as the saved one is neither changed nor new.
    let mut kept = pinned_name(&p, "Tunnel 3");
    let (c3, _, _) = save(&h, kept.clone(), keep()).await.unwrap();
    if let DraftEndpoint::Postgres { server } = &mut kept.endpoint {
        server.ssh.as_mut().unwrap().host_key = None;
    }
    let report = check(&h, edit(&c3, kept), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::NeedsHostKey);
    let step = report
        .steps
        .iter()
        .find(|s| s.step == CheckStepKind::SshHostKey)
        .unwrap();
    assert!(step.message.contains("was saved with"), "{}", step.message);
    // Another SSH host is a first meeting.
    let mut elsewhere = edit(&c, ssh_draft(&p, None));
    if let DraftEndpoint::Postgres { server } = &mut elsewhere.endpoint {
        server.ssh.as_mut().unwrap().host = "other-jump.test".into();
    }
    let report = check(&h, elsewhere, keep()).await;
    assert_eq!(report.host_key.unwrap().pinned_fingerprint, None);
}

#[tokio::test]
async fn a_check_that_never_connected_names_no_database() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    h.connector.failures.lock().unwrap().insert(
        "db.test:5432".into(),
        mirno_drivers::DriverError::new(ErrorCode::ConnectionFailed, "Refused."),
    );
    let report = check(&h, draft(&p, "A"), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Failed);
    assert_eq!(report.identity_token, None);
}

#[tokio::test]
async fn a_check_loads_stored_secrets_the_store_could_not_give_at_start() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    h.secrets.set_unavailable(true);
    let h = h.restart().await;
    h.secrets.set_unavailable(false);
    h.connector.attempts.lock().unwrap().clear();
    let report = check(&h, edit(&c, draft(&p, "A")), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    let attempts = h.connector.attempts.lock().unwrap();
    assert!(
        attempts
            .iter()
            .any(|(_, _, pw)| pw.as_deref() == Some(SENTINEL)),
        "the check signed in without the stored password: {attempts:?}"
    );
}
