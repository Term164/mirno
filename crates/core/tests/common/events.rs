//! Following the events of one query or turn.

use mirno_contracts::{
    AccessRequest, AgentEvent, PROTOCOL_VERSION, QueryEvent, Request, RequestEnvelope,
    ServiceError, ServiceEvent, TurnOutcome, defaults::defaults,
};
use mirno_core::ClientSession;
use std::time::Duration;
use tokio::sync::mpsc;

/// Everything one query emitted, up to and including its terminal event.
#[derive(Debug, Default)]
pub struct Seen {
    pub started: Option<QueryEvent>,
    pub batches: Vec<u32>,
    pub terminals: Vec<QueryEvent>,
}

pub fn is_terminal(event: &QueryEvent) -> bool {
    matches!(
        event,
        QueryEvent::Finished { .. } | QueryEvent::Cancelled { .. } | QueryEvent::Failed { .. }
    )
}

/// Reads events until the query's terminal event, acknowledging batches when asked.
pub async fn watch_query(
    rx: &mut mpsc::Receiver<ServiceEvent>,
    session: Option<&ClientSession>,
    query: &mirno_contracts::QueryId,
    ack: bool,
) -> Seen {
    let mut seen = Seen::default();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("timed out waiting for a query event")
            .expect("event channel closed");
        let ServiceEvent::Query { event } = event else {
            continue;
        };
        match &event {
            QueryEvent::Started { query_id, .. } if query_id == query => {
                seen.started = Some(event.clone())
            }
            QueryEvent::Batch {
                query_id, sequence, ..
            } if query_id == query => {
                seen.batches.push(*sequence);
                if ack {
                    let session = session.expect("session needed to acknowledge");
                    let envelope = RequestEnvelope {
                        protocol: PROTOCOL_VERSION,
                        request_id: "ack".into(),
                        request: Request::AcknowledgeBatch {
                            query_id: query.clone(),
                            sequence: *sequence,
                        },
                    };
                    session.handle(envelope).await;
                }
            }
            e if is_terminal(e) && terminal_id(e) == query => {
                seen.terminals.push(event.clone());
                break;
            }
            _ => {}
        }
    }
    seen
}

pub fn terminal_id(event: &QueryEvent) -> &mirno_contracts::QueryId {
    match event {
        QueryEvent::Finished { query_id, .. }
        | QueryEvent::Cancelled { query_id, .. }
        | QueryEvent::Failed { query_id, .. } => query_id,
        _ => panic!("not terminal"),
    }
}

/// Drains whatever is already queued, returning terminal events for `query`.
pub async fn extra_terminals(
    rx: &mut mpsc::Receiver<ServiceEvent>,
    query: &mirno_contracts::QueryId,
) -> usize {
    tokio::time::sleep(Duration::from_millis(150)).await;
    let mut n = 0;
    while let Ok(event) = rx.try_recv() {
        if let ServiceEvent::Query { event } = event
            && is_terminal(&event)
            && terminal_id(&event) == query
        {
            n += 1;
        }
    }
    n
}

pub async fn next_access_request(rx: &mut mpsc::Receiver<ServiceEvent>) -> AccessRequest {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("timed out")
            .expect("closed");
        if let ServiceEvent::Agent {
            event: AgentEvent::AccessRequested { request, .. },
        } = event
        {
            return request;
        }
    }
}

pub async fn wait_turn_finished(
    rx: &mut mpsc::Receiver<ServiceEvent>,
) -> (TurnOutcome, Option<ServiceError>) {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("timed out")
            .expect("closed");
        if let ServiceEvent::Agent {
            event: AgentEvent::TurnFinished { outcome, error, .. },
        } = event
        {
            return (outcome, error);
        }
    }
}

pub fn max_rows() -> u32 {
    defaults().limits.agent.max_rows
}
