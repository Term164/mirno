//! Takes one UPDATE apart, so that the rows and values it means can be read and fixed.
//!
//! The statement itself is never run. Its conditions and its new values are written back out of
//! the parsed tree and read with a SELECT, which goes through the same check as any other read.

use mirno_contracts::{Dialect, ErrorCode, ServiceError, TableRef};
use sqlparser::ast::{
    Assignment, AssignmentTarget, Expr, Statement, TableFactor, TableWithJoins, Update,
    visit_expressions,
};
use std::ops::ControlFlow;

use crate::ChangeStatement;
use crate::names::{echo, ident_name, plain_parts};
use crate::prepare::{Review, not_understood, on_worker, parse_single, review};
use crate::read::classify_read_now;

/// Why a change cannot be reviewed. The draft stays as it is.
fn unsupported(message: impl Into<String>) -> ServiceError {
    ServiceError::new(ErrorCode::CapabilityDisabled, message)
}

/// Refuses what the tokens already show is more than one plain UPDATE with fixed values.
fn precheck(review: &Review) -> Result<(), ServiceError> {
    if review.lead != "UPDATE" {
        return Err(unsupported(
            "Only an UPDATE of one table can be reviewed. This change can be copied and run elsewhere.",
        ));
    }
    if review.parameters > 0 || review.named_parameter {
        return Err(unsupported(
            "The change has open parameters. Write the values into the SQL.",
        ));
    }
    if review.assigns || review.writes_out.is_some() {
        return Err(not_understood("The SQL could not be understood."));
    }
    Ok(())
}

/// The clauses of an UPDATE that this check does not take apart, by the words people know.
fn extra_clause(update: &Update) -> Option<&'static str> {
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
    [
        (!table.joins.is_empty(), "a join"),
        (from.is_some(), "FROM"),
        (returning.is_some() || output.is_some(), "RETURNING"),
        (or.is_some(), "OR with a conflict rule"),
        (!order_by.is_empty(), "ORDER BY"),
        (limit.is_some(), "LIMIT"),
        (
            !optimizer_hints.is_empty() || on_cluster.is_some() || settings.is_some(),
            "a clause of another database",
        ),
    ]
    .into_iter()
    .find_map(|(present, name)| present.then_some(name))
}

/// The one table that is changed, with what the SELECT reads from.
pub(crate) fn changed_table(
    dialect: Dialect,
    table: &TableWithJoins,
) -> Result<(TableRef, String), ServiceError> {
    let unclear = || unsupported("Only a change of one ordinary table can be reviewed.");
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
    let parts: Vec<String> = plain_parts(name)
        .ok_or_else(unclear)?
        .into_iter()
        .map(|ident| ident_name(dialect, ident))
        .collect();
    let table_ref = match parts.as_slice() {
        [name] => TableRef {
            schema: String::new(),
            name: name.clone(),
        },
        [schema, name] => TableRef {
            schema: schema.clone(),
            name: name.clone(),
        },
        _ => return Err(unclear()),
    };
    Ok((table_ref, table.relation.to_string()))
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

fn read_change_now(dialect: Dialect, sql: &str) -> Result<ChangeStatement, ServiceError> {
    let review = review(dialect, sql)?;
    let statement = parse_single(dialect, sql)?;
    precheck(&review)?;
    let Statement::Update(update) = &statement else {
        return Err(unsupported("Only an UPDATE of one table can be reviewed."));
    };
    if let Some(clause) = extra_clause(update) {
        return Err(unsupported(format!(
            "A change with {clause} cannot be reviewed. Write it as one plain UPDATE with a WHERE."
        )));
    }
    // What is read is written out of the tree again, so writing it must lose nothing.
    if parse_single(dialect, &statement.to_string())? != statement {
        return Err(not_understood(
            "The SQL could not be written out exactly as it was read, so it was refused.",
        ));
    }
    let (table, source) = changed_table(dialect, &update.table)?;
    let mut assignments: Vec<(String, Expr)> = Vec::with_capacity(update.assignments.len());
    for item in &update.assignments {
        let (column, value) = assignment(dialect, item)?;
        let folded = column.to_lowercase();
        if assignments
            .iter()
            .any(|(known, _)| known.to_lowercase() == folded)
        {
            return Err(unsupported(format!(
                "Column {} is set more than once.",
                echo(&column)
            )));
        }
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
    let condition = update.selection.as_ref().map(ToString::to_string);
    let change = ChangeStatement {
        table,
        source,
        assignments: assignments
            .into_iter()
            .map(|(column, value)| (column, value.to_string()))
            .collect(),
        condition,
    };
    classify_read_now(dialect, &change.values_query(&[]))?;
    Ok(change)
}

pub(crate) fn read_change(dialect: Dialect, sql: &str) -> Result<ChangeStatement, ServiceError> {
    on_worker(|| read_change_now(dialect, sql))?
}

impl ChangeStatement {
    /// The SELECT that reads `leading` columns, already quoted, and then the new values, for
    /// every row the change would touch.
    ///
    /// Each new value also stands in the condition, where it decides nothing. An aggregate or a
    /// window function is an error there, as it is in an UPDATE. In the list of a SELECT it would
    /// quietly make one row out of many. The form matters: SQLite drops `... OR TRUE` before it
    /// looks at what is inside.
    #[must_use]
    pub fn values_query(&self, leading: &[String]) -> String {
        let values = self
            .assignments
            .iter()
            .map(|(_, value)| format!("({value})"));
        let columns: Vec<String> = leading.iter().cloned().chain(values).collect();
        let conditions: Vec<String> = self
            .condition
            .iter()
            .map(|condition| format!("({condition})"))
            .chain(
                self.assignments
                    .iter()
                    .map(|(_, value)| format!("((({value}) IS NULL) IN (TRUE, FALSE))")),
            )
            .collect();
        format!(
            "SELECT {} FROM {} WHERE {}",
            columns.join(", "),
            self.source,
            conditions.join(" AND ")
        )
    }
}
