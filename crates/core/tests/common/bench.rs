//! A person who changes rows of real SQLite files, from the draft to the receipt.

use super::{
    Fault, FileConnector, Harness, LOCAL, OTHER, PROD, PROJECT, SANDBOX, seed, watch_query,
};
use mirno_contracts::*;
use mirno_core::ConnectionSeed;
use rusqlite::Connection as Sqlite;
use std::sync::Arc;

/// A value of a row that nothing but the row itself may hold.
pub const NOTE: &str = "sentinel-note-in-a-row";

pub const DUMP: &str = "con_dump";
pub const SNAPSHOT: &str = "2026-12-18T02:00:00Z";

/// The dump as a person set it up. `file` is the one it leads to.
pub fn dump_seed(file: &str) -> ConnectionSeed {
    ConnectionSeed {
        connection_id: DUMP.into(),
        name: DUMP.into(),
        snapshot_at: Some(SNAPSHOT.into()),
        ..seed(file, Environment::ProductionDump, false)
    }
}

pub struct Bench {
    pub h: Harness,
    pub files: Arc<FileConnector>,
    pub _dir: tempfile::TempDir,
}

impl Bench {
    pub async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let files = FileConnector::new(dir.path());
        for id in [LOCAL, SANDBOX, PROD, OTHER] {
            Sqlite::open(files.path(id))
                .unwrap()
                .execute_batch(&format!(
                    "CREATE TABLE accounts (id INTEGER PRIMARY KEY, status TEXT NOT NULL,
                       note TEXT, recovery_code TEXT);
                     INSERT INTO accounts VALUES (104, 'active', '{NOTE}', 'c1'),
                       (118, 'active', NULL, 'c2'), (203, 'active', 'x', 'c3'),
                       (300, 'inactive', 'y', 'c4');
                     CREATE TABLE keyless (a TEXT);
                     INSERT INTO keyless VALUES ('x');"
                ))
                .unwrap();
        }
        let connector = Arc::clone(&files);
        let h = Harness::build(None, move |options| options.connector = connector, false).await;
        Self {
            h,
            files,
            _dir: dir,
        }
    }

    pub async fn restart(self) -> Self {
        let connector = Arc::clone(&self.files);
        *connector.fault.lock().unwrap() = None;
        let h = self
            .h
            .restart_with(move |options| options.connector = connector)
            .await;
        Self { h, ..self }
    }

    pub fn sql(&self, id: &str, text: &str) {
        Sqlite::open(self.files.path(id))
            .unwrap()
            .execute_batch(text)
            .unwrap();
    }

    /// Every row of `accounts`, exactly.
    pub fn rows(&self, id: &str) -> Vec<String> {
        let db = Sqlite::open(self.files.path(id)).unwrap();
        let mut statement = db
            .prepare("SELECT id || quote(status) || quote(note) || quote(recovery_code) FROM accounts ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    pub fn breaks(&self, fault: Fault) {
        *self.files.fault.lock().unwrap() = Some(fault);
    }

    pub async fn draft(&self, connection: &str, sql: &str) -> Proposal {
        let request = Request::DraftChange {
            connection_id: connection.into(),
            title: "Disable the test accounts".into(),
            sql: sql.into(),
        };
        match self.h.req(request).await.unwrap() {
            Response::DraftChange { proposal } => proposal,
            other => panic!("{other:?}"),
        }
    }

    pub async fn preview(&self, proposal: &Proposal) -> Result<ReviewSubject, ServiceError> {
        let proposal_id = proposal.id.clone();
        match self
            .h
            .review(ReviewRequest::Preview { proposal_id })
            .await?
        {
            ReviewResponse::Preview { subject } => Ok(subject),
            other => panic!("{other:?}"),
        }
    }

    pub async fn approve(
        &self,
        proposal: &ProposalId,
        preview: &PreviewId,
    ) -> Result<(ReviewSubject, bool), ServiceError> {
        let request = ReviewRequest::AskApproval {
            proposal_id: proposal.clone(),
            preview_id: preview.clone(),
        };
        match self.h.review(request).await? {
            ReviewResponse::AskApproval { subject, approved } => Ok((subject, approved)),
            other => panic!("{other:?}"),
        }
    }

    /// Previews and approves.
    pub async fn apply(&self, proposal: &Proposal) -> ReviewSubject {
        let subject = self.preview(proposal).await.unwrap();
        let (subject, approved) = self
            .approve(&proposal.id, &preview_id(&subject.proposal))
            .await
            .unwrap();
        assert!(approved);
        subject
    }

    pub async fn proposal(&self, id: &ProposalId) -> Proposal {
        let request = Request::GetProposal {
            proposal_id: id.clone(),
        };
        match self.h.req(request).await.unwrap() {
            Response::GetProposal { proposal } => proposal,
            other => panic!("{other:?}"),
        }
    }

    pub async fn receipts(&self) -> Vec<Receipt> {
        let request = Request::ListReceipts {
            project_id: PROJECT.into(),
        };
        match self.h.req(request).await.unwrap() {
            Response::ListReceipts { receipts } => receipts,
            other => panic!("{other:?}"),
        }
    }

    /// Adds a production dump: a file of its own with the rows production has now.
    pub async fn add_dump(&self) {
        std::fs::copy(self.files.path(PROD), self.files.path(DUMP)).unwrap();
        self.h
            .service
            .update_connection(dump_seed(DUMP))
            .await
            .unwrap();
    }

    pub async fn test_on(
        &self,
        proposal: &ProposalId,
        connection: &str,
    ) -> Result<Proposal, ServiceError> {
        let request = Request::TestOnDump {
            proposal_id: proposal.clone(),
            connection_id: connection.into(),
        };
        match self.h.req(request).await? {
            Response::TestOnDump { proposal } => Ok(proposal),
            other => panic!("{other:?}"),
        }
    }

    pub async fn revert(&self, receipt: &ReceiptId) -> Result<Proposal, ServiceError> {
        let request = Request::RevertReceipt {
            receipt_id: receipt.clone(),
        };
        match self.h.req(request).await? {
            Response::RevertReceipt { proposal } => Ok(proposal),
            other => panic!("{other:?}"),
        }
    }

    /// Runs a query to its end, as the person, and returns the result.
    pub async fn read(&mut self, connection: &str, sql: &str) -> ResultSummary {
        let artifact = self.h.artifact(connection).await;
        let (query, _) = self.h.run(&artifact.id, sql).await.unwrap();
        let seen = watch_query(&mut self.h.rx, Some(&self.h.session), &query, true).await;
        match seen.terminals.into_iter().next().unwrap() {
            QueryEvent::Finished { summary, .. } => summary,
            other => panic!("{other:?}"),
        }
    }

    pub async fn editing(&self, result: &ResultId) -> Result<ResultEditing, ServiceError> {
        let result_id = result.clone();
        match self.h.req(Request::GetEditing { result_id }).await? {
            Response::GetEditing { editing, .. } => Ok(editing),
            other => panic!("{other:?}"),
        }
    }

    pub async fn edit(
        &self,
        result: &ResultId,
        edits: Vec<CellEdit>,
    ) -> Result<Proposal, ServiceError> {
        let result_id = result.clone();
        match self.h.req(Request::DraftEdits { result_id, edits }).await? {
            Response::DraftEdits { proposal } => Ok(proposal),
            other => panic!("{other:?}"),
        }
    }

    pub async fn add_row(
        &self,
        result: &ResultId,
        values: &[(&str, Option<&str>)],
    ) -> Result<Proposal, ServiceError> {
        let request = Request::DraftNewRow {
            result_id: result.clone(),
            values: values
                .iter()
                .map(|(column, value)| NewValue {
                    column: (*column).to_owned(),
                    value: value.map(str::to_owned),
                })
                .collect(),
        };
        match self.h.req(request).await? {
            Response::DraftNewRow { proposal } => Ok(proposal),
            other => panic!("{other:?}"),
        }
    }

    pub async fn delete_rows(
        &self,
        result: &ResultId,
        rows: &[u32],
    ) -> Result<Proposal, ServiceError> {
        let request = Request::DraftDeletion {
            result_id: result.clone(),
            rows: rows.to_vec(),
        };
        match self.h.req(request).await? {
            Response::DraftDeletion { proposal } => Ok(proposal),
            other => panic!("{other:?}"),
        }
    }
}

pub fn preview_id(proposal: &Proposal) -> PreviewId {
    match &proposal.state {
        ProposalState::Previewed { preview_id, .. } => preview_id.clone(),
        other => panic!("{other:?}"),
    }
}

pub fn receipt(subject: &ReviewSubject) -> Receipt {
    subject
        .receipt
        .clone()
        .unwrap_or_else(|| panic!("{:?}", subject.proposal.state))
}

pub fn failure(state: &ProposalState) -> &ServiceError {
    match state {
        ProposalState::Failed { error } => error,
        other => panic!("{other:?}"),
    }
}
