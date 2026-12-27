use super::{Admitted, Check, Checks, Collected, Ctx, Delivery, Statistics, Worker};
use crate::mysql::{
    catalog::{self, Listed},
    errors::Phase,
    locks::{self},
    objects, plan, rows,
};
use crate::{DriverError, DriverEvent, ExplainRequest, Plan, QueryStats};
use mirno_contracts::{CatalogTable, DatabaseObjects, DefinedObject, ErrorCode, QueryParam};
use mysql_async::{Conn, Row, Statement, prelude::Queryable};
use std::time::Duration;

/// The whole list, or the reason why there is none.
fn whole<T>(listed: Listed<T>) -> Result<T, DriverError> {
    match listed {
        Listed::Complete(found) => Ok(found),
        Listed::TooMany => Err(DriverError::new(
            ErrorCode::DatabaseError,
            "This database has more tables and columns than Mirno lists.",
        )),
    }
}

impl Worker {
    pub(super) async fn catalog(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        timeout: Duration,
    ) -> Result<Vec<CatalogTable>, DriverError> {
        self.begin(conn, ctx, timeout, Statistics::Fresh, Checks::Skipped)
            .await?;
        let listed = self
            .step(ctx, Phase::Run, catalog::load(conn, &self.database))
            .await?;
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop.error());
        }
        whole(listed)
    }

    pub(super) async fn objects(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        timeout: Duration,
    ) -> Result<DatabaseObjects, DriverError> {
        self.begin(conn, ctx, timeout, Statistics::Cached, Checks::Skipped)
            .await?;
        let listed = self
            .step(ctx, Phase::Run, objects::load(conn, &self.database))
            .await?;
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop.error());
        }
        whole(listed)
    }

    pub(super) async fn definition(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        object: &DefinedObject,
        timeout: Duration,
    ) -> Result<Option<String>, DriverError> {
        self.begin(conn, ctx, timeout, Statistics::Cached, Checks::Skipped)
            .await?;
        let found = self
            .step(
                ctx,
                Phase::Run,
                objects::definition(conn, &self.database, object),
            )
            .await?;
        ctx.pending_stop()
            .map_or(Ok(found), |stop| Err(stop.error()))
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
        let checks = self.checks_for(scope);
        let baseline = self
            .begin(conn, ctx, timeout, Statistics::Cached, checks)
            .await?;
        // The statement itself must prepare on its own and return rows. This keeps anything that
        // is not a read, and anything that only parses after the EXPLAIN prefix, out.
        let own = self.prepare(conn, ctx, sql, scope).await?;
        let returns_rows = !own.columns().is_empty();
        let _ = conn.close(own).await;
        if !returns_rows {
            return Err(crate::messages::only_row_reads());
        }
        let statement = self
            .prepare(conn, ctx, &format!("EXPLAIN FORMAT=TREE {sql}"), scope)
            .await?;
        let check = Check::of(scope, baseline.as_ref());
        let (fetched, _) = self
            .collect(conn, ctx, statement, sql, params, check)
            .await?;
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

    /// Runs `statement` and reads all it returns, with the number of warnings. `sql` is the read
    /// that decides which tables it touches. It is judged before and after when there is a check.
    pub(super) async fn collect(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        statement: Statement,
        sql: &str,
        params: &[QueryParam],
        check: Option<Check<'_>>,
    ) -> Result<(Vec<Row>, u16), DriverError> {
        let admitted = match check {
            Some(check) => match self.precheck(conn, ctx, check, sql, params).await {
                Ok(admitted) => Some(admitted),
                Err(error) => {
                    let _ = conn.close(statement).await;
                    return Err(self.mask_failure(conn, check, error).await);
                }
            },
            None => None,
        };
        let bound = Self::bind(&statement, params)?;
        let fetched = self
            .step(ctx, Phase::Run, async {
                let mut result = conn.exec_iter(&statement, bound).await?;
                let rows = result.collect::<Row>().await?;
                Ok((rows, result.warnings()))
            })
            .await;
        let _ = conn.close(statement).await;
        let fetched = match (fetched, check) {
            (Ok(fetched), _) => fetched,
            (Err(error), Some(check)) => {
                return Err(self.mask_failure(conn, check, error).await);
            }
            (Err(error), None) => return Err(error),
        };
        if let Some(admitted) = &admitted {
            self.verify(conn, ctx, admitted).await?;
        }
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop.error());
        }
        Ok(fetched)
    }

    pub(super) async fn query(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        delivery: Delivery<'_>,
    ) -> Result<QueryStats, DriverError> {
        let query = delivery.query;
        let checks = self.checks_for(&query.scope);
        let baseline = self
            .begin(conn, ctx, query.timeout, Statistics::Cached, checks)
            .await?;
        let statement = self
            .prepare(conn, ctx, query.sql.as_str(), &query.scope)
            .await?;
        let check = Check::of(&query.scope, baseline.as_ref());
        let outcome = self
            .run_statement(conn, ctx, &statement, delivery, check)
            .await;
        let _ = conn.close(statement).await;
        outcome
    }

    pub(super) async fn run_statement(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        statement: &Statement,
        delivery: Delivery<'_>,
        check: Option<Check<'_>>,
    ) -> Result<QueryStats, DriverError> {
        let Some(check) = check else {
            return self.execute(conn, ctx, statement, delivery, None).await;
        };
        let query = delivery.query;
        let admitted = match self
            .precheck(conn, ctx, check, &query.sql, &query.params)
            .await
        {
            Ok(admitted) => admitted,
            Err(error) => return Err(self.mask_failure(conn, check, error).await),
        };
        self.execute(conn, ctx, statement, delivery, Some(&admitted))
            .await
    }

    pub(super) async fn execute(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        statement: &Statement,
        delivery: Delivery<'_>,
        admitted: Option<&Admitted<'_>>,
    ) -> Result<QueryStats, DriverError> {
        let Delivery { query, sink } = delivery;
        let check = admitted.map(|admitted| admitted.check);
        if statement.columns().is_empty() {
            return Err(crate::messages::only_row_reads());
        }
        // The server names the table behind each output column. A column of a system table is
        // refused before anything runs. This also covers system tables that take no lock.
        for column in statement.columns().iter() {
            let schema = column.schema_str();
            if crate::mysql::names::is_system_schema(&schema) {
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
            self.stream(ctx, result, delivery, check.is_some()).await
        }
        .await;
        let collected = match ran {
            Ok(collected) => collected,
            // A failed statement is judged by its locks before its error is shown.
            Err(error) => {
                return Err(match check {
                    Some(check) => self.mask_failure(conn, check, error).await,
                    None => error,
                });
            }
        };
        if let Some(admitted) = admitted {
            self.verify(conn, ctx, admitted).await?;
        }
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop.error());
        }
        let Collected {
            columns,
            held,
            emitted,
            truncated,
        } = collected;
        if check.is_some() {
            self.emit(ctx, sink, DriverEvent::Columns(columns)).await?;
            for batch in held {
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
