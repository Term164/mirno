use super::JobFlags;
use crate::mysql::{
    account,
    catalog::{self, Listed},
    errors::ends_connection,
    grants::{Rights, Violation},
    guard::engine,
    locks::{ColumnRef, GeneratedColumn, LockRow},
    rows,
};
use crate::{Credentials, ServerEndpoint, net::LocalRoute};
use mysql_async::{Conn, prelude::Queryable};
use std::{
    future::Future,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

pub(super) type ControlWork<'c, T> =
    std::pin::Pin<Box<dyn Future<Output = mysql_async::Result<T>> + Send + 'c>>;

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
            Box::pin(async move { conn.query_drop(format!("KILL QUERY {conn_id}")).await })
        })
        .await
        .is_some()
    }

    /// Runs `work` on the control connection, opening it again once if it is gone. `None` when the
    /// work could not be done in time. The control connection is in autocommit and holds nothing
    /// between calls, and the connection that is judged never sees these statements.
    ///
    /// The connection is taken out of its slot while the work runs and goes back only after a
    /// complete answer. A caller that is dropped, a timeout or a transport error therefore ends
    /// with the connection closed, and the next call opens a new one. A connection that was left
    /// in the middle of an exchange is never used again, so a read cannot be answered with the
    /// result of an earlier one.
    pub(super) async fn on_control<T, F>(&self, work: F) -> Option<T>
    where
        F: for<'c> Fn(&'c mut Conn) -> ControlWork<'c, T>,
    {
        let mut slot = self.control.lock().await;
        for _ in 0..2 {
            let mut control = match slot.take() {
                Some(control) => control,
                None => {
                    let (mut conn, route) = crate::mysql::open(&self.server, &self.credentials)
                        .await
                        .ok()?;
                    // A new connection can land on another server, behind a balancer or after a
                    // failover. What it says about locks and rights would be about that one.
                    let same = account::server_uuid(&mut conn).await.ok()?;
                    if same != self.expected_uuid {
                        let _ = conn.disconnect().await;
                        return None;
                    }
                    Control {
                        conn,
                        _route: route,
                    }
                }
            };
            let attempt = tokio::time::timeout(
                Duration::from_millis(engine::CONTROL_TIMEOUT_MS),
                work(&mut control.conn),
            )
            .await;
            match attempt {
                Ok(Ok(value)) => {
                    *slot = Some(control);
                    return Some(value);
                }
                // The server answered with an error: the connection is fine, the work is not. Unless
                // the error is the end of the connection, as when it was killed while it was idle.
                Ok(Err(mysql_async::Error::Server(failure))) if !ends_connection(failure.code) => {
                    *slot = Some(control);
                    return None;
                }
                // Anything else leaves the connection in an unknown state. It is dropped here.
                _ => drop(control),
            }
        }
        None
    }

    /// The locks held by connection `id`. The control connection takes the roles of that
    /// connection first, because what it may read depends on them.
    pub(super) async fn read_locks(&self, id: u32, roles: &str) -> Option<Vec<LockRow>> {
        let roles = roles.to_owned();
        self.on_control(move |conn| {
            let roles = roles.clone();
            Box::pin(async move {
                account::use_roles(conn, &roles).await?;
                account::read_locks(conn, id).await
            })
        })
        .await
    }

    /// The account's rights as they are now, with the roles that are active on the connection that
    /// runs the statement.
    pub(super) async fn read_rights(
        &self,
        active_roles: &str,
    ) -> Option<(Rights, Option<Violation>)> {
        let active_roles = active_roles.to_owned();
        self.on_control(move |conn| {
            let active_roles = active_roles.clone();
            Box::pin(async move { account::load_rights(conn, Some(&active_roles)).await })
        })
        .await
    }

    /// How many metadata locks the server has failed to record so far.
    pub(super) async fn read_lock_loss(&self) -> Option<u64> {
        self.on_control(|conn| Box::pin(account::read_lock_loss(conn)))
            .await?
    }

    /// Runs a list query on the control connection. The list is bounded, and a list that was cut
    /// short is reported as such.
    pub(super) async fn read_list<T, F>(
        &self,
        sql: &'static str,
        database: &str,
        roles: &str,
        build: F,
    ) -> Option<Listed<T>>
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
    ) -> Option<Listed<Vec<String>>> {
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
    ) -> Option<Listed<Vec<GeneratedColumn>>> {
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
    ) -> Option<Listed<Vec<ColumnRef>>> {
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
                Duration::from_millis(engine::STOP_GRACE_MS),
                control.conn.disconnect(),
            )
            .await;
        }
    }
}
