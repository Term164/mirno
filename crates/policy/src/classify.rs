//! Read, write or refused, for the editor and the change path.

use mirno_contracts::{Classification, Dialect, ErrorCode, ServiceError};
use sqlparser::ast::{SetExpr, Statement};

use crate::prepare::{not_read_only, on_worker, parse_single, review};
use crate::read::{not_a_read, precheck, read_statement, refuse_by_lead};

/// Names the change a statement makes, or `None` for anything that is not a plain data or schema change.
fn write_action(statement: &Statement, lead: &str) -> Option<String> {
    let action = match statement {
        Statement::Insert(insert) if insert.replace_into || lead == "REPLACE" => {
            "replace".to_owned()
        }
        Statement::Insert(_) => "insert".to_owned(),
        Statement::Update(_) => "update".to_owned(),
        Statement::Delete(_) => "delete".to_owned(),
        Statement::Merge(_) => "merge".to_owned(),
        Statement::Truncate(_) => "truncate".to_owned(),
        Statement::CreateTable(_) => "create table".to_owned(),
        Statement::CreateView(_) => "create view".to_owned(),
        Statement::CreateIndex(_) => "create index".to_owned(),
        Statement::AlterTable(_) => "alter table".to_owned(),
        Statement::Drop { object_type, .. } => {
            format!("drop {}", object_type.to_string().to_lowercase())
        }
        _ => return None,
    };
    Some(action)
}

fn rejected(error: ServiceError) -> Classification {
    Classification::Rejected { error }
}

pub(crate) fn classify_now(dialect: Dialect, sql: &str) -> Classification {
    let review = match review(dialect, sql) {
        Ok(review) => review,
        Err(error) => return rejected(error),
    };
    let statement = match parse_single(dialect, sql) {
        Ok(statement) => statement,
        Err(error) if error.code == ErrorCode::SqlMultipleStatements => return rejected(error),
        Err(error) => return rejected(refuse_by_lead(&review).err().unwrap_or(error)),
    };
    if let Statement::Query(query) = &statement {
        // `WITH ... INSERT/UPDATE/DELETE` arrives as a query whose body is the change.
        if let SetExpr::Insert(inner)
        | SetExpr::Update(inner)
        | SetExpr::Delete(inner)
        | SetExpr::Merge(inner) = query.body.as_ref()
        {
            return match write_action(inner, &review.lead) {
                Some(action) => Classification::Write { action },
                None => rejected(not_a_read(&review)),
            };
        }
        if let Err(error) = precheck(&review) {
            return rejected(error);
        }
        return match read_statement(dialect, &review, &statement) {
            Ok(read) => Classification::Read {
                parameters: read.parameters,
            },
            Err(error) => rejected(error),
        };
    }
    if review.lead == "EXPLAIN" {
        return rejected(not_read_only(
            "EXPLAIN is not accepted here because it has its own command.",
        ));
    }
    match write_action(&statement, &review.lead) {
        Some(action) => Classification::Write { action },
        None => rejected(not_a_read(&review)),
    }
}

pub(crate) fn classify(dialect: Dialect, sql: &str) -> Classification {
    on_worker(|| classify_now(dialect, sql)).unwrap_or_else(rejected)
}
