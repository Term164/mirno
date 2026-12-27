//! Takes one change apart, so that the rows and values it means can be read and fixed.
//!
//! The statement itself is never run. Its conditions and its new values are written back out of
//! the parsed tree and read with a SELECT, which goes through the same check as any other read.

use mirno_contracts::{ChangeAction, Dialect, ErrorCode, ServiceError, TableRef};
use sqlparser::ast::{
    Assignment, AssignmentTarget, Delete, Expr, FromTable, Insert, ObjectName, SetExpr, Statement,
    TableFactor, TableObject, TableWithJoins, Update, visit_expressions,
};
use std::ops::ControlFlow;

use crate::names::{echo, ident_name, plain_parts};
use crate::prepare::{Review, not_understood, on_worker, parse_single, review};
use crate::read::classify_read_now;
use crate::{ChangeStatement, StatedChange};

/// Why a change cannot be reviewed. The draft stays as it is.
fn unsupported(message: impl Into<String>) -> ServiceError {
    ServiceError::new(ErrorCode::CapabilityDisabled, message)
}

const NOT_COVERED: &str = "Only an UPDATE, an INSERT or a DELETE of one table can be reviewed. This change can be copied and run elsewhere.";

/// Refuses what the tokens already show is more than one plain change with fixed values.
fn precheck(review: &Review) -> Result<(), ServiceError> {
    // An INSERT has the word INTO itself. Its values are checked again as a read.
    let own_into = match review.lead.as_str() {
        "UPDATE" | "DELETE" => None,
        "INSERT" => Some("INTO"),
        _ => return Err(unsupported(NOT_COVERED)),
    };
    if review.parameters > 0 || review.named_parameter {
        return Err(unsupported(
            "The change has open parameters. Write the values into the SQL.",
        ));
    }
    if review.assigns || review.writes_out.is_some_and(|word| Some(word) != own_into) {
        return Err(not_understood("The SQL could not be understood."));
    }
    Ok(())
}

const FOREIGN_CLAUSE: &str = "a clause of another database";

/// The first of the clauses that is there, by the words people know.
fn first_present(clauses: &[(bool, &'static str)]) -> Option<&'static str> {
    clauses
        .iter()
        .find_map(|&(present, name)| present.then_some(name))
}

/// The clauses of an UPDATE that this check does not take apart.
fn extra_in_update(update: &Update) -> Option<&'static str> {
    let Update {
        update_token: _,
        optimizer_hints,
        table,
        on_cluster,
        assignments: _,
        from,
        selection: _,
        returning,
        output,
        or,
        order_by,
        limit,
        settings,
    } = update;
    first_present(&[
        (!table.joins.is_empty(), "a join"),
        (from.is_some(), "FROM"),
        (returning.is_some() || output.is_some(), "RETURNING"),
        (or.is_some(), "OR with a conflict rule"),
        (!order_by.is_empty(), "ORDER BY"),
        (limit.is_some(), "LIMIT"),
        (
            !optimizer_hints.is_empty() || on_cluster.is_some() || settings.is_some(),
            FOREIGN_CLAUSE,
        ),
    ])
}

/// The clauses of a DELETE that this check does not take apart.
fn extra_in_delete(delete: &Delete) -> Option<&'static str> {
    let Delete {
        delete_token: _,
        optimizer_hints,
        tables,
        from,
        on_cluster,
        using,
        selection: _,
        returning,
        output,
        order_by,
        limit,
        settings,
    } = delete;
    let (FromTable::WithFromKeyword(from) | FromTable::WithoutKeyword(from)) = from;
    first_present(&[
        (
            !tables.is_empty()
                || from.len() != 1
                || from.iter().any(|table| !table.joins.is_empty()),
            "a join",
        ),
        (using.is_some(), "USING"),
        (returning.is_some() || output.is_some(), "RETURNING"),
        (!order_by.is_empty(), "ORDER BY"),
        (limit.is_some(), "LIMIT"),
        (
            !optimizer_hints.is_empty() || on_cluster.is_some() || settings.is_some(),
            FOREIGN_CLAUSE,
        ),
    ])
}

/// The clauses of an INSERT that this check does not take apart.
fn extra_in_insert(insert: &Insert) -> Option<&'static str> {
    let Insert {
        insert_token: _,
        optimizer_hints,
        or,
        ignore,
        into: _,
        table: _,
        table_alias,
        columns: _,
        by_name,
        overwrite,
        source: _,
        assignments,
        partitioned,
        after_columns,
        overriding,
        has_table_keyword,
        on,
        returning,
        output,
        replace_into,
        priority,
        insert_alias,
        settings,
        format_clause,
        multi_table_insert_type,
        multi_table_into_clauses,
        multi_table_when_clauses,
        multi_table_else_clause,
    } = insert;
    first_present(&[
        (
            or.is_some() || *replace_into || *ignore || on.is_some(),
            "a conflict rule",
        ),
        (returning.is_some() || output.is_some(), "RETURNING"),
        (overriding.is_some(), "OVERRIDING"),
        (!assignments.is_empty(), "SET"),
        (table_alias.is_some() || insert_alias.is_some(), "an alias"),
        (
            !optimizer_hints.is_empty()
                || *by_name
                || *overwrite
                || partitioned.is_some()
                || !after_columns.is_empty()
                || *has_table_keyword
                || priority.is_some()
                || settings.is_some()
                || format_clause.is_some()
                || multi_table_insert_type.is_some()
                || !multi_table_into_clauses.is_empty()
                || !multi_table_when_clauses.is_empty()
                || multi_table_else_clause.is_some(),
            FOREIGN_CLAUSE,
        ),
    ])
}

/// The one table that is changed, with what the SELECT reads from.
pub(crate) fn changed_table(
    dialect: Dialect,
    table: &TableWithJoins,
) -> Result<(TableRef, String), ServiceError> {
    let unclear = || unsupported(ONE_TABLE);
    let TableFactor::Table {
        name,
        alias,
        args: None,
        with_hints,
        version: None,
        with_ordinality: false,
        partitions,
        json_path: None,
        sample: None,
        index_directives,
        inheritance: None,
    } = &table.relation
    else {
        return Err(unclear());
    };
    let plain_alias = alias
        .as_ref()
        .is_none_or(|alias| alias.columns.is_empty() && alias.at.is_none());
    if !(with_hints.is_empty()
        && partitions.is_empty()
        && index_directives.is_empty()
        && plain_alias)
    {
        return Err(unclear());
    }
    Ok((named_table(dialect, name)?, table.relation.to_string()))
}

const ONE_TABLE: &str = "Only a change of one ordinary table can be reviewed.";

fn named_table(dialect: Dialect, name: &ObjectName) -> Result<TableRef, ServiceError> {
    let unclear = || unsupported(ONE_TABLE);
    let parts: Vec<String> = plain_parts(name)
        .ok_or_else(unclear)?
        .into_iter()
        .map(|ident| ident_name(dialect, ident))
        .collect();
    match parts.as_slice() {
        [name] => Ok(TableRef {
            schema: String::new(),
            name: name.clone(),
        }),
        [schema, name] => Ok(TableRef {
            schema: schema.clone(),
            name: name.clone(),
        }),
        _ => Err(unclear()),
    }
}

fn assignment(dialect: Dialect, assignment: &Assignment) -> Result<(String, Expr), ServiceError> {
    let unclear = || unsupported("Each new value must be set on one column by its plain name.");
    let AssignmentTarget::ColumnName(name) = &assignment.target else {
        return Err(unclear());
    };
    match plain_parts(name).ok_or_else(unclear)?.as_slice() {
        [column] => Ok((ident_name(dialect, column), assignment.value.clone())),
        _ => Err(unclear()),
    }
}

/// The column of an earlier assignment that a later value names. MySQL would read its new value
/// there, where the preview reads the old one and every other database does as well.
fn reads_a_new_value(dialect: Dialect, assignments: &[(String, Expr)]) -> Option<String> {
    let mut set: Vec<&str> = Vec::new();
    for (column, value) in assignments {
        let found = visit_expressions(value, |part| {
            let name = match part {
                Expr::Identifier(ident) => Some(ident),
                Expr::CompoundIdentifier(parts) => parts.last(),
                _ => None,
            };
            let name = name.map(|ident| ident_name(dialect, ident).to_lowercase());
            match set.iter().find(|known| Some(known.to_lowercase()) == name) {
                Some(known) => ControlFlow::Break((*known).to_owned()),
                None => ControlFlow::Continue(()),
            }
        });
        if let ControlFlow::Break(known) = found {
            return Some(known);
        }
        set.push(column);
    }
    None
}

/// Adds a column that a change sets, unless it is there already.
fn add_once(known: &mut Vec<String>, column: String) -> Result<(), ServiceError> {
    let folded = column.to_lowercase();
    if known.iter().any(|name| name.to_lowercase() == folded) {
        return Err(unsupported(format!(
            "Column {} is set more than once.",
            echo(&column)
        )));
    }
    known.push(column);
    Ok(())
}

fn beyond(clause: &str, plain: &str) -> ServiceError {
    unsupported(format!(
        "A change with {clause} cannot be reviewed. Write it as {plain}."
    ))
}

fn read_update(dialect: Dialect, update: &Update) -> Result<ChangeStatement, ServiceError> {
    if let Some(clause) = extra_in_update(update) {
        return Err(beyond(clause, "one plain UPDATE with a WHERE"));
    }
    let (table, source) = changed_table(dialect, &update.table)?;
    let mut assignments: Vec<(String, Expr)> = Vec::with_capacity(update.assignments.len());
    let mut columns = Vec::with_capacity(update.assignments.len());
    for item in &update.assignments {
        let (column, value) = assignment(dialect, item)?;
        add_once(&mut columns, column.clone())?;
        assignments.push((column, value));
    }
    if dialect == Dialect::Mysql
        && let Some(column) = reads_a_new_value(dialect, &assignments)
    {
        return Err(unsupported(format!(
            "A later value uses {}, which this change sets first. MySQL would take its new value there. Set that column last, or in a change of its own.",
            echo(&column)
        )));
    }
    Ok(ChangeStatement {
        table,
        source,
        change: StatedChange::Update {
            assignments: assignments
                .into_iter()
                .map(|(column, value)| (column, value.to_string()))
                .collect(),
            condition: update.selection.as_ref().map(ToString::to_string),
        },
    })
}

fn read_delete(dialect: Dialect, delete: &Delete) -> Result<ChangeStatement, ServiceError> {
    if let Some(clause) = extra_in_delete(delete) {
        return Err(beyond(clause, "one plain DELETE with a WHERE"));
    }
    let (FromTable::WithFromKeyword(from) | FromTable::WithoutKeyword(from)) = &delete.from;
    let [table] = from.as_slice() else {
        return Err(unsupported(ONE_TABLE));
    };
    let (table, source) = changed_table(dialect, table)?;
    Ok(ChangeStatement {
        table,
        source,
        change: StatedChange::Delete {
            condition: delete.selection.as_ref().map(ToString::to_string),
        },
    })
}

/// Whether a value of an INSERT is the word DEFAULT, which stands for no value.
fn is_default(value: &Expr) -> bool {
    matches!(value, Expr::Identifier(ident)
        if ident.quote_style.is_none() && ident.value.eq_ignore_ascii_case("default"))
}

fn read_insert(dialect: Dialect, insert: &Insert) -> Result<ChangeStatement, ServiceError> {
    const PLAIN: &str = "one plain INSERT with a column list and VALUES";
    if let Some(clause) = extra_in_insert(insert) {
        return Err(beyond(clause, PLAIN));
    }
    let TableObject::TableName(name) = &insert.table else {
        return Err(unsupported(ONE_TABLE));
    };
    if insert.columns.is_empty() {
        return Err(beyond("no column list", PLAIN));
    }
    let mut columns = Vec::with_capacity(insert.columns.len());
    for column in &insert.columns {
        match plain_parts(column).as_deref() {
            Some([ident]) => add_once(&mut columns, ident_name(dialect, ident))?,
            _ => {
                return Err(unsupported(
                    "Each new value must be set on one column by its plain name.",
                ));
            }
        }
    }
    let source = insert.source.as_deref();
    let values = source.and_then(|query| match query.body.as_ref() {
        // Written out again it is only the list, so the query around it holds nothing else.
        SetExpr::Values(values)
            if !values.explicit_row && query.to_string() == values.to_string() =>
        {
            Some(values)
        }
        _ => None,
    });
    let Some(values) = values else {
        return Err(beyond("rows from a query", PLAIN));
    };
    let mut rows = Vec::with_capacity(values.rows.len());
    for row in &values.rows {
        if row.len() != columns.len() {
            return Err(unsupported(
                "A row has another number of values than there are columns.",
            ));
        }
        if row.iter().any(is_default) {
            return Err(unsupported(
                "DEFAULT cannot be reviewed as a value. Leave the column out, and the database fills it in.",
            ));
        }
        rows.push(row.iter().map(ToString::to_string).collect());
    }
    Ok(ChangeStatement {
        table: named_table(dialect, name)?,
        source: name.to_string(),
        change: StatedChange::Insert { columns, rows },
    })
}

fn read_change_now(dialect: Dialect, sql: &str) -> Result<ChangeStatement, ServiceError> {
    let review = review(dialect, sql)?;
    let statement = parse_single(dialect, sql)?;
    precheck(&review)?;
    let change = match &statement {
        Statement::Update(update) => read_update(dialect, update),
        Statement::Insert(insert) => read_insert(dialect, insert),
        Statement::Delete(delete) => read_delete(dialect, delete),
        _ => Err(unsupported(NOT_COVERED)),
    }?;
    // What is read is written out of the tree again, so writing it must lose nothing.
    if parse_single(dialect, &statement.to_string())? != statement {
        return Err(not_understood(
            "The SQL could not be written out exactly as it was read, so it was refused.",
        ));
    }
    classify_read_now(dialect, &change.values_query(&[]))?;
    Ok(change)
}

pub(crate) fn read_change(dialect: Dialect, sql: &str) -> Result<ChangeStatement, ServiceError> {
    on_worker(|| read_change_now(dialect, sql))?
}

/// Where a new value decides nothing. An aggregate or a window function is an error there, as it is
/// in an UPDATE. In the list of a SELECT it would quietly make one row out of many. The form
/// matters: SQLite drops `... OR TRUE` before it looks at what is inside.
fn deciding_nothing(value: &str) -> String {
    format!("((({value}) IS NULL) IN (TRUE, FALSE))")
}

fn select(columns: &[String], source: Option<&str>, conditions: &[String]) -> String {
    let mut sql = format!("SELECT {}", columns.join(", "));
    if let Some(source) = source {
        sql.push_str(" FROM ");
        sql.push_str(source);
    }
    if !conditions.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&conditions.join(" AND "));
    }
    sql
}

impl ChangeStatement {
    #[must_use]
    pub const fn action(&self) -> ChangeAction {
        match self.change {
            StatedChange::Update { .. } => ChangeAction::Update,
            StatedChange::Insert { .. } => ChangeAction::Insert,
            StatedChange::Delete { .. } => ChangeAction::Delete,
        }
    }

    /// The columns the statement gives values to, in its order.
    #[must_use]
    pub fn columns(&self) -> Vec<String> {
        match &self.change {
            StatedChange::Update { assignments, .. } => {
                assignments.iter().map(|(name, _)| name.clone()).collect()
            }
            StatedChange::Insert { columns, .. } => columns.clone(),
            StatedChange::Delete { .. } => Vec::new(),
        }
    }

    /// Whether the statement is for every row of the table because it has no condition.
    #[must_use]
    pub const fn is_for_every_row(&self) -> bool {
        matches!(
            self.change,
            StatedChange::Update {
                condition: None,
                ..
            } | StatedChange::Delete { condition: None }
        )
    }

    /// The SELECT that reads `leading` columns, already quoted, and then the new values, for
    /// every row the change would touch. A new row has no columns to read yet: it starts with its
    /// place among the new ones instead, counted from zero.
    #[must_use]
    pub fn values_query(&self, leading: &[String]) -> String {
        let bracketed = |text: &String| format!("({text})");
        match &self.change {
            StatedChange::Update {
                assignments,
                condition,
            } => {
                let values = assignments.iter().map(|(_, value)| bracketed(value));
                let columns: Vec<String> = leading.iter().cloned().chain(values).collect();
                let conditions: Vec<String> = condition
                    .iter()
                    .map(bracketed)
                    .chain(assignments.iter().map(|(_, value)| deciding_nothing(value)))
                    .collect();
                select(&columns, Some(&self.source), &conditions)
            }
            StatedChange::Delete { condition } => {
                let conditions: Vec<String> = condition.iter().map(bracketed).collect();
                let columns = if leading.is_empty() {
                    &["1".to_owned()]
                } else {
                    leading
                };
                select(columns, Some(&self.source), &conditions)
            }
            StatedChange::Insert { rows, .. } => rows
                .iter()
                .enumerate()
                .map(|(at, values)| {
                    let columns: Vec<String> = std::iter::once(at.to_string())
                        .chain(values.iter().map(bracketed))
                        .collect();
                    let conditions: Vec<String> =
                        values.iter().map(|value| deciding_nothing(value)).collect();
                    select(&columns, None, &conditions)
                })
                .collect::<Vec<_>>()
                .join(" UNION ALL "),
        }
    }
}
