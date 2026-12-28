use super::JobFlags;
use crate::mysql::{
    account::{self, QuestionError},
    catalog::{self, Listed},
    errors::ends_connection,
    grants::{Rights, Violation},
    locks::{ColumnRef, GeneratedColumn, LockRow},
    rows,
};
use crate::{Credentials, ServerEndpoint, limits, net::LocalRoute};
use mysql_async::{Conn, prelude::Queryable};
use std::{
    future::Future,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

pub(super) type ControlWork<'c, T> =
    std::pin::Pin<Box<dyn Future<Output = Result<T, QuestionError>> + Send + 'c>>;

/// Why a question to the control connection went unanswered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::mysql) enum ControlError {
    /// A connection could not be opened.
    Unreachable,
    /// A new connection reached another server than the one this session was made for.
    WrongServer,
    /// The server did not answer in time.
    TimedOut,
    /// The server answered with an error, or the connection broke.
    Failed,
    /// The control connection did not hold the roles of the connection it asks about.
    RolesDiffer,
}

pub(super) struct Control {
    pub(super) conn: Conn,
    pub(super) _route: LocalRoute,
}

pub(super) struct Running {
    pub(super) job: u64,
    pub(super) conn_id: u32,
    pub(super) flags: Arc<JobFlags>,
}

/// State shared by the worker, the session and its cancel handle.
pub(in crate::mysql) struct Shared {
    pub(super) server: ServerEndpoint,
    pub(super) credentials: Credentials,
    /// The server this session was made for. Every control connection must reach it.
    pub(super) expected_uuid: String,
    pub(super) control: tokio::sync::Mutex<Option<Control>>,
    pub(super) running: tokio::sync::Mutex<Option<Running>>,
}

impl Shared {
    pub fn new(
        server: ServerEndpoint,
        credentials: Credentials,
        control: (Conn, LocalRoute),
        expected_uuid: String,
    ) -> Arc<Self> {
        Arc::new(Self {
            server,
            credentials,
            expected_uuid,
            control: tokio::sync::Mutex::new(Some(Control {
                conn: control.0,
                _route: control.1,
            })),
            running: tokio::sync::Mutex::new(None),
        })
    }

    pub(super) async fn begin(&self, job: u64, conn_id: u32, flags: Arc<JobFlags>) {
        *self.running.lock().await = Some(Running {
            job,
            conn_id,
            flags,
        });
    }

    /// Waits for a kill that is in flight, so a kill never lands after the next job has begun.
    pub(super) async fn finish(&self, job: u64) {
        let mut running = self.running.lock().await;
        if running.as_ref().is_some_and(|r| r.job == job) {
            *running = None;
        }
    }

    /// Kills whatever the job's connection is running. True when the server accepted the kill.
    pub(super) async fn kill_running(&self, job: u64) -> bool {
        let running = self.running.lock().await;
        match running.as_ref() {
            Some(r) if r.job == job => self.kill(r.conn_id).await,
            _ => false,
        }
    }

    /// Cancels the running job, if there is one: marks it and kills its statement. The lock on
    /// the running job is held until the server has answered, and a job ends only under the same
    /// lock, so the kill cannot reach a later statement.
    pub async fn cancel(&self) -> bool {
        let running = self.running.lock().await;
        let Some(r) = running.as_ref() else {
            return false;
        };
        r.flags.cancelled.store(true, Ordering::SeqCst);
        r.flags.wake.notify_one();
        self.kill(r.conn_id).await
    }

    pub(super) async fn kill(&self, conn_id: u32) -> bool {
        self.on_control(move |conn| {
            Box::pin(async move { Ok(conn.query_drop(format!("KILL QUERY {conn_id}")).await?) })
        })
        .await
        .is_ok()
    }

    /// Runs `work` on the control connection, opening it again once if it is gone. An error says
    /// why the work could not be done. The control connection is in autocommit and holds nothing
    /// between calls, and the connection that is judged never sees these statements.
    ///
    /// The connection is taken out of its slot while the work runs and goes back only after a
    /// complete answer. A caller that is dropped, a timeout or a transport error therefore ends
    /// with the connection closed, and the next call opens a new one. A connection that was left
    /// in the middle of an exchange is never used again, so a read cannot be answered with the
    /// result of an earlier one.
    pub(super) async fn on_control<T, F>(&self, work: F) -> Result<T, ControlError>
    where
        F: for<'c> Fn(&'c mut Conn) -> ControlWork<'c, T>,
    {
        let mut slot = self.control.lock().await;
        let mut last = ControlError::Failed;
        for _ in 0..2 {
            let mut control = match slot.take() {
                Some(control) => control,
                None => {
                    let (mut conn, route) = crate::mysql::open(&self.server, &self.credentials)
                        .await
                        .map_err(|_| ControlError::Unreachable)?;
                    // A new connection can land on another server, behind a balancer or after a
                    // failover. What it says about locks and rights would be about that one.
                    // A cancel waits for this, so a server that has gone silent may not hold it up.
                    let same = tokio::time::timeout(
                        Duration::from_millis(limits::CHECK_TIMEOUT_MS),
                        account::server_uuid(&mut conn),
                    )
                    .await
                    .map_err(|_| ControlError::TimedOut)?
                    .map_err(|_| ControlError::Failed)?;
                    if same != self.expected_uuid {
                        let _ = tokio::time::timeout(
                            Duration::from_millis(limits::CHECK_TIMEOUT_MS),
                            conn.disconnect(),
                        )
                        .await;
                        return Err(ControlError::WrongServer);
                    }
                    Control {
                        conn,
                        _route: route,
                    }
                }
            };
            let attempt = tokio::time::timeout(
                Duration::from_millis(limits::CHECK_TIMEOUT_MS),
                work(&mut control.conn),
            )
            .await;
            let cause = match attempt {
                Ok(Ok(value)) => {
                    *slot = Some(control);
                    return Ok(value);
                }
                // The server answered with an error: the connection is fine, the work is not. Unless
                // the error is the end of the connection, as when it was killed while it was idle.
                Ok(Err(QuestionError::Server(mysql_async::Error::Server(failure))))
                    if !ends_connection(failure.code) =>
                {
                    *slot = Some(control);
                    return Err(ControlError::Failed);
                }
                Ok(Err(QuestionError::RolesDiffer)) => ControlError::RolesDiffer,
                Ok(Err(QuestionError::Server(_))) => ControlError::Failed,
                Err(_) => ControlError::TimedOut,
            };
            // Anything else leaves the connection in an unknown state. It is dropped here.
            drop(control);
            last = cause;
        }
        Err(last)
    }

    /// The locks held by connection `id`. The control connection takes the roles of that
    /// connection first, because what it may read depends on them.
    pub(super) async fn read_locks(
        &self,
        id: u32,
        roles: &str,
    ) -> Result<Vec<LockRow>, ControlError> {
        let roles = roles.to_owned();
        self.on_control(move |conn| {
            let roles = roles.clone();
            Box::pin(async move {
                account::use_roles(conn, &roles).await?;
                Ok(account::read_locks(conn, id).await?)
            })
        })
        .await
    }

    /// The account's rights as they are now, with the roles that are active on the connection that
    /// runs the statement.
    pub(super) async fn read_rights(
        &self,
        active_roles: &str,
    ) -> Result<(Rights, Option<Violation>), ControlError> {
        let active_roles = active_roles.to_owned();
        self.on_control(move |conn| {
            let active_roles = active_roles.clone();
            Box::pin(async move { Ok(account::load_rights(conn, Some(&active_roles)).await?) })
        })
        .await
    }

    /// How many metadata locks the server has failed to record so far.
    pub(super) async fn read_lock_loss(&self) -> Result<u64, ControlError> {
        self.on_control(|conn| Box::pin(async move { Ok(account::read_lock_loss(conn).await?) }))
            .await?
            .ok_or(ControlError::Failed)
    }

    /// Runs a list query on the control connection. The list is bounded, and a list that was cut
    /// short is reported as such.
    pub(super) async fn read_list<T, F>(
        &self,
        sql: &'static str,
        database: &str,
        roles: &str,
        build: F,
    ) -> Result<Listed<T>, ControlError>
    where
        T: Send + 'static,
        F: Fn(&[mysql_async::Row]) -> T + Send + Sync + Copy + 'static,
    {
        let database = database.to_owned();
        let roles = roles.to_owned();
        self.on_control(move |conn| {
            let database = database.clone();
            let roles = roles.clone();
            Box::pin(async move {
                // The information schema only lists what the connection may see, so the roles
                // must be those of the connection that ran the statement.
                account::use_roles(conn, &roles).await?;
                Ok(match catalog::fetch(conn, sql, &database).await? {
                    Listed::Complete(rows) => Listed::Complete(build(&rows)),
                    Listed::TooMany => Listed::TooMany,
                })
            })
        })
        .await
    }

    pub(super) async fn read_views(
        &self,
        database: &str,
        roles: &str,
    ) -> Result<Listed<Vec<String>>, ControlError> {
        self.read_list(
            "SELECT TABLE_NAME FROM information_schema.TABLES \
             WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = 'VIEW'",
            database,
            roles,
            |rows| rows.iter().map(|r| rows::text(r, 0)).collect(),
        )
        .await
    }

    pub(super) async fn read_generated(
        &self,
        database: &str,
        roles: &str,
    ) -> Result<Listed<Vec<GeneratedColumn>>, ControlError> {
        self.read_list(
            "SELECT TABLE_NAME, COLUMN_NAME, GENERATION_EXPRESSION \
             FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = ? AND GENERATION_EXPRESSION <> ''",
            database,
            roles,
            |rows| {
                rows.iter()
                    .map(|r| GeneratedColumn {
                        table: rows::text(r, 0),
                        column: rows::text(r, 1),
                        expression: rows::text(r, 2),
                    })
                    .collect()
            },
        )
        .await
    }

    pub(super) async fn read_columns(
        &self,
        database: &str,
        roles: &str,
    ) -> Result<Listed<Vec<ColumnRef>>, ControlError> {
        self.read_list(
            "SELECT TABLE_NAME, COLUMN_NAME FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = ?",
            database,
            roles,
            |rows| {
                rows.iter()
                    .map(|r| ColumnRef {
                        table: rows::text(r, 0),
                        column: rows::text(r, 1),
                    })
                    .collect()
            },
        )
        .await
    }

    pub(super) async fn close_control(&self) {
        if let Some(control) = self.control.lock().await.take() {
            let _ = tokio::time::timeout(
                Duration::from_millis(limits::SERVER_STOP_GRACE_MS),
                control.conn.disconnect(),
            )
            .await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use crate::{
        TlsPolicy,
        mysql::fake_server::{OK, answer_login, listener, serve},
    };

    #[tokio::test]
    async fn a_cancel_ends_when_the_server_goes_silent_after_a_new_login() {
        let (listener, port) = listener().await;
        let shared = Shared {
            server: ServerEndpoint {
                host: "127.0.0.1".to_owned(),
                port,
                database: "app".to_owned(),
                schema: None,
                user: "reader".to_owned(),
                tls: TlsPolicy::LoopbackOnly,
                ssh: None,
            },
            credentials: Credentials::default(),
            expected_uuid: "the first server".to_owned(),
            // The connection for cancels was lost.
            control: tokio::sync::Mutex::new(None),
            running: tokio::sync::Mutex::new(Some(Running {
                job: 1,
                conn_id: 7,
                flags: crate::mysql::worker::task::JobFlags::new(),
            })),
        };
        let speaks = async {
            let mut client = answer_login(&listener, OK).await;
            serve(&mut client, Some("server_uuid")).await;
            std::future::pending::<()>().await;
        };
        let limit = Duration::from_millis(limits::CHECK_TIMEOUT_MS) + Duration::from_secs(3);
        tokio::select! {
            ended = tokio::time::timeout(limit, shared.cancel()) => {
                assert!(!ended.expect("the cancel still waits"), "nothing was cancelled");
            }
            () = speaks => {}
        }
        // The next job is not held up either.
        assert!(shared.running.try_lock().is_ok());
    }
}
