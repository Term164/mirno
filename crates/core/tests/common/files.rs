//! Real SQLite files behind the connections of a test, with faults at the commit.

use async_trait::async_trait;
use mirno_core::{Connector, DriverConnector};
use mirno_drivers::{
    AccountStatements, ChangeSet, ChangeWriter, CommitOutcome, Credentials, DriverError, Endpoint,
    NotApplied, ServerIdentity, Session, SessionRole, WriteLimits, WriteRights,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tokio::sync::Notify;

/// What goes wrong when a change is committed. `saves` says whether the rows are written first.
#[derive(Debug, Clone, Copy)]
pub enum Fault {
    LosesAnswer {
        saves: bool,
    },
    /// The database takes longer than Mirno waits, until the test lets it go on.
    AnswersLate,
    /// The commit is asked for and nothing comes back, as when the program is killed there.
    NeverReturns {
        saves: bool,
    },
}

/// Finds the file of a connection in one folder, by the id of the connection.
pub struct FileConnector {
    pub dir: PathBuf,
    pub fault: Mutex<Option<Fault>>,
    pub writers: AtomicUsize,
    /// Holds the next look at the rows of a proposal, and says when it is there.
    pub holds_look: AtomicBool,
    pub held: Notify,
    /// Lets a commit that answers late, or a look that is held, go on.
    pub go_on: Arc<Notify>,
}

impl FileConnector {
    pub fn new(dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            dir: dir.to_path_buf(),
            fault: Mutex::new(None),
            writers: AtomicUsize::new(0),
            holds_look: AtomicBool::new(false),
            held: Notify::new(),
            go_on: Arc::default(),
        })
    }

    /// Puts the file of one connection in the place of another. Windows refuses that while Mirno has
    /// the file open, so there is nothing left to detect. Returns whether it is replaced.
    pub fn replace(&self, id: &str, by: &str) -> bool {
        let replaced = std::fs::rename(self.path(by), self.path(id));
        if cfg!(windows) {
            let refused = replaced.unwrap_err().kind();
            assert_eq!(refused, std::io::ErrorKind::PermissionDenied);
            return false;
        }
        replaced.unwrap();
        true
    }

    pub fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.sqlite"))
    }

    fn at(&self, endpoint: &Endpoint) -> Endpoint {
        match endpoint {
            Endpoint::Sqlite { path } => Endpoint::Sqlite {
                path: self.path(&path.to_string_lossy()),
            },
            other => other.clone(),
        }
    }
}

struct FaultyWriter {
    inner: Box<dyn ChangeWriter>,
    fault: Fault,
    go_on: Arc<Notify>,
}

#[async_trait]
impl ChangeWriter for FaultyWriter {
    async fn apply(&mut self) -> Result<ChangeSet, NotApplied> {
        self.inner.apply().await
    }

    async fn commit(&mut self) -> CommitOutcome {
        match self.fault {
            Fault::AnswersLate => return CommitOutcome::Unanswered,
            Fault::LosesAnswer { saves } | Fault::NeverReturns { saves } if saves => {
                assert_eq!(self.inner.commit().await, CommitOutcome::Committed);
            }
            // The writer is dropped with this one, which undoes everything.
            Fault::LosesAnswer { .. } | Fault::NeverReturns { .. } => {}
        }
        if matches!(self.fault, Fault::NeverReturns { .. }) {
            std::future::pending::<()>().await;
        }
        CommitOutcome::Unknown
    }

    async fn last_answer(mut self: Box<Self>) -> CommitOutcome {
        self.go_on.notified().await;
        self.inner.commit().await
    }
}

#[async_trait]
impl Connector for FileConnector {
    async fn connect(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        role: SessionRole,
    ) -> Result<Box<dyn Session>, DriverError> {
        if role == SessionRole::Console && self.holds_look.swap(false, Ordering::SeqCst) {
            self.held.notify_one();
            self.go_on.notified().await;
        }
        DriverConnector
            .connect(&self.at(endpoint), credentials, role)
            .await
    }

    async fn open_writer(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &ServerIdentity,
        rights: WriteRights,
        set: ChangeSet,
        limits: WriteLimits,
    ) -> Result<Box<dyn ChangeWriter>, DriverError> {
        self.writers.fetch_add(1, Ordering::SeqCst);
        let inner = DriverConnector
            .open_writer(
                &self.at(endpoint),
                credentials,
                expected,
                rights,
                set,
                limits,
            )
            .await?;
        Ok(match *self.fault.lock().unwrap() {
            Some(fault) => Box::new(FaultyWriter {
                inner,
                fault,
                go_on: Arc::clone(&self.go_on),
            }),
            None => inner,
        })
    }

    async fn check_writer(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &ServerIdentity,
        rights: WriteRights,
    ) -> Result<(), DriverError> {
        DriverConnector
            .check_writer(&self.at(endpoint), credentials, expected, rights)
            .await
    }

    async fn run_account_statements(
        &self,
        _endpoint: &Endpoint,
        _credentials: &Credentials,
        _expected: &ServerIdentity,
        _statements: &AccountStatements,
    ) -> Result<(), DriverError> {
        panic!("a file has no accounts")
    }

    async fn finish_interrupted_write(&self, endpoint: &Endpoint) -> Result<(), DriverError> {
        DriverConnector
            .finish_interrupted_write(&self.at(endpoint))
            .await
    }
}
