//! Calls an agent or a program makes, and the answers a person gives to what they ask.

use super::{Harness, PROJECT};
use mirno_agents::ToolHost;
use mirno_contracts::{
    AccessRequest, Grant, Request, Response, ResultId, ServiceError, ToolCall, ToolOutput, ToolView,
};
use mirno_core::Service;
use std::{sync::Arc, time::Duration};
use tokio::task::JoinHandle;

pub fn run_call(connection: &str, sql: &str) -> ToolCall {
    ToolCall::RunReadQuery {
        connection_id: connection.into(),
        sql: sql.into(),
        params: vec![],
        title: "Check".into(),
        note: None,
    }
}

pub fn spawn_call(
    host: &Arc<dyn ToolHost>,
    call: ToolCall,
) -> JoinHandle<Result<ToolOutput, ServiceError>> {
    let host = Arc::clone(host);
    tokio::spawn(async move { host.call(call).await })
}

/// The person's answer to an access request.
pub async fn resolve(
    h: &Harness,
    request: &AccessRequest,
    allow: bool,
) -> Result<Option<Grant>, ServiceError> {
    let request = Request::ResolveAccess {
        access_request_id: request.id.clone(),
        allow,
        denied_columns: vec![],
    };
    match h.req(request).await? {
        Response::ResolveAccess { grant } => Ok(grant),
        other => panic!("{other:?}"),
    }
}

pub async fn grants(h: &Harness) -> Vec<Grant> {
    let Response::ListGrants { grants } = h
        .req(Request::ListGrants {
            project_id: PROJECT.into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    grants
}

pub fn result_id_of(output: &ToolOutput) -> ResultId {
    match &output.view {
        Some(ToolView::Result { summary, .. }) => summary.result_id.clone(),
        other => panic!("{other:?}"),
    }
}

/// Waits, for at most ten seconds, until the condition holds.
pub async fn wait_until(what: &str, mut done: impl AsyncFnMut() -> bool) {
    let waited = async {
        while !done().await {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), waited)
        .await
        .unwrap_or_else(|_| panic!("never happened: {what}"));
}

/// Waits until the audit trail holds an event of this kind, which is written after the work.
pub async fn audit_until(service: &Service, kind: &str) -> Vec<mirno_core::AuditEvent> {
    let mut found = Vec::new();
    wait_until(kind, async || {
        found = service.audit_events().await.unwrap();
        found.iter().any(|e| e.kind == kind)
    })
    .await;
    found
}

/// For a call that waits for a place on a connection. Nothing outside the service can see that, so
/// there is no signal to wait for, only time for it to get there.
pub async fn give_time_to_wait() {
    tokio::time::sleep(Duration::from_millis(120)).await;
}
