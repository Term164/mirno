use super::{Baseline, Batcher, Collected, Ctx, Worker, stop_error};
use crate::mysql::{
    catalog::{self, Listed},
    errors::Phase,
    grants::Rights,
    guard::engine,
    locks::{self},
    plan, rows,
};
use crate::{DriverError, DriverEvent, ExplainRequest, Plan, QueryStats, ReadQuery};
use mirno_contracts::{CatalogTable, Cell, ErrorCode};
use mysql_async::{Conn, Row, Statement, prelude::Queryable};
use std::time::Duration;
use tokio::sync::mpsc;

impl Worker {
    pub(super) async fn catalog(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        timeout: Duration,
    ) -> Result<Vec<CatalogTable>, DriverError> {
        self.begin(conn, ctx, timeout, true, false).await?;
        let listed = self
            .step(ctx, Phase::Run, catalog::load(conn, &self.database))
            .await?;
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop_error(stop));
        }
        match listed {
            Listed::Complete(tables) => Ok(tables),
            Listed::TooMany => Err(DriverError::new(
                ErrorCode::DatabaseError,
                "This database has more tables and columns than Mirno lists.",
            )),
        }
    }

    pub(super) async fn explain(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        request: &ExplainRequest,
    ) -> Result<Plan, DriverError> {
        let ExplainRequest {
            sql,
            params,
            scope,
            timeout,
            names: _,
        } = request;
        let timeout = *timeout;
        let checked = self.needs_check(scope);
        let baseline = self.begin(conn, ctx, timeout, false, checked).await?;
        // The statement itself must prepare on its own and return rows. This keeps anything that
        // is not a read, and anything that only parses after the EXPLAIN prefix, out.
        let own = self.prepare(conn, ctx, sql, scope).await?;
        let returns_rows = !own.columns().is_empty();
        let _ = conn.close(own).await;
        if !returns_rows {
            return Err(DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only statements that read and return rows are allowed on this connection.",
            ));
        }
        let statement = self
            .prepare(conn, ctx, &format!("EXPLAIN FORMAT=TREE {sql}"), scope)
            .await?;
        let checks = match &baseline {
            Some(base) => match self.precheck(conn, ctx, sql, params, scope, base).await {
                Ok(found) => Some(found),
                Err(error) => {
                    let _ = conn.close(statement).await;
                    return Err(self.mask_failure(conn, scope, base, error).await);
                }
            },
            None => None,
        };
        let bound = Self::bind(&statement, params)?;
        let fetched: Result<Vec<Row>, DriverError> = self
            .step(ctx, Phase::Run, conn.exec(&statement, bound))
            .await;
        let _ = conn.close(statement).await;
        let fetched = match (fetched, &baseline) {
            (Ok(fetched), _) => fetched,
            (Err(error), Some(base)) => {
                return Err(self.mask_failure(conn, scope, base, error).await);
            }
            (Err(error), None) => return Err(error),
        };
        if let (Some(base), Some((rights, own_selects))) = (&baseline, &checks) {
            self.verify(conn, ctx, scope, base, rights, *own_selects)
                .await?;
        }
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop_error(stop));
        }
        let raw = fetched
            .first()
            .map(|row| rows::text(row, 0))
            .filter(|text| !text.is_empty())
            .ok_or_else(|| {
                DriverError::new(
                    ErrorCode::DatabaseError,
                    "The server returned no plan for that statement.",
                )
            })?;
        Ok(Plan {
            nodes: plan::parse_tree(&raw),
            raw,
        })
    }

    pub(super) async fn query(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        query: &ReadQuery,
        sink: &mpsc::Sender<DriverEvent>,
    ) -> Result<QueryStats, DriverError> {
        let checked = self.needs_check(&query.scope);
        let baseline = self.begin(conn, ctx, query.timeout, false, checked).await?;
        let statement = self
            .prepare(conn, ctx, query.sql.as_str(), &query.scope)
            .await?;
        let outcome = self
            .run_statement(conn, ctx, &statement, query, sink, baseline.as_ref())
            .await;
        let _ = conn.close(statement).await;
        outcome
    }

    pub(super) async fn run_statement(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        statement: &Statement,
        query: &ReadQuery,
        sink: &mpsc::Sender<DriverEvent>,
        baseline: Option<&Baseline>,
    ) -> Result<QueryStats, DriverError> {
        let Some(base) = baseline else {
            return self.execute(conn, ctx, statement, query, sink, None).await;
        };
        let (rights, own_selects) = match self
            .precheck(conn, ctx, &query.sql, &query.params, &query.scope, base)
            .await
        {
            Ok(found) => found,
            Err(error) => return Err(self.mask_failure(conn, &query.scope, base, error).await),
        };
        self.execute(
            conn,
            ctx,
            statement,
            query,
            sink,
            Some((base, &rights, own_selects)),
        )
        .await
    }

    pub(super) async fn execute(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        statement: &Statement,
        query: &ReadQuery,
        sink: &mpsc::Sender<DriverEvent>,
        checks: Option<(&Baseline, &Rights, u64)>,
    ) -> Result<QueryStats, DriverError> {
        let baseline = checks.map(|(baseline, _, _)| baseline);
        if statement.columns().is_empty() {
            return Err(DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only statements that read and return rows are allowed on this connection.",
            ));
        }
        // The server names the table behind each output column. A column of a system table is
        // refused before anything runs. This also covers system tables that take no lock.
        for column in statement.columns().iter() {
            let schema = column.schema_str();
            if engine::SYSTEM_SCHEMAS
                .iter()
                .any(|system| crate::mysql::names::maybe_same(system, &schema))
            {
                return Err(
                    locks::Refusal::Table(format!("{schema}.{}", column.org_table_str()))
                        .into_error(),
                );
            }
        }
        let params = Self::bind(statement, &query.params)?;
        // One more row than allowed, so the server stops a large result by itself and the driver
        // can tell a result of exactly the limit from a longer one.
        let limit = format!(
            "SET SESSION sql_select_limit = {}",
            u64::from(query.max_rows) + 1
        );
        let ran = async {
            self.step(ctx, Phase::Run, conn.query_drop(limit)).await?;
            let result = self
                .step(ctx, Phase::Run, conn.exec_iter(statement, params))
                .await?;
            self.stream(ctx, result, query, sink, baseline.is_some())
                .await
        }
        .await;
        let collected = match ran {
            Ok(collected) => collected,
            // A failed statement is judged by its locks before its error is shown.
            Err(error) => {
                return Err(match baseline {
                    Some(base) => self.mask_failure(conn, &query.scope, base, error).await,
                    None => error,
                });
            }
        };
        if let Some((baseline, rights, own_selects)) = checks {
            self.verify(conn, ctx, &query.scope, baseline, rights, own_selects)
                .await?;
        }
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop_error(stop));
        }
        let Collected {
            columns,
            held,
            emitted,
            truncated,
        } = collected;
        if baseline.is_some() {
            self.emit(ctx, sink, DriverEvent::Columns(columns)).await?;
            let mut batcher = Batcher::new(query.batch_rows, query.batch_bytes);
            for cells in held {
                let weight = cells.iter().map(Cell::weight).sum();
                if let Some(batch) = batcher.push(cells, weight) {
                    self.emit(ctx, sink, DriverEvent::Rows(batch)).await?;
                }
            }
            if let Some(batch) = batcher.finish() {
                self.emit(ctx, sink, DriverEvent::Rows(batch)).await?;
            }
        }
        Ok(QueryStats {
            rows: u32::try_from(emitted).unwrap_or(u32::MAX),
            elapsed: ctx.started.elapsed(),
            truncated,
        })
    }
}
