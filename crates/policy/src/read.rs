//! The read classifier.

use mirno_contracts::{Dialect, ServiceError};
use sqlparser::ast::Statement;

use crate::ReadStatement;
use crate::prepare::{Review, not_read_only, not_understood, on_worker, parse_single, review};
use crate::walk::Walker;

/// Words that start a statement which is known not to be a read.
const NOT_A_READ: &[&str] = &[
    "INSERT",
    "UPDATE",
    "DELETE",
    "REPLACE",
    "MERGE",
    "UPSERT",
    "CREATE",
    "DROP",
    "ALTER",
    "TRUNCATE",
    "RENAME",
    "GRANT",
    "REVOKE",
    "COPY",
    "LOAD",
    "ATTACH",
    "DETACH",
    "PRAGMA",
    "SET",
    "RESET",
    "BEGIN",
    "START",
    "COMMIT",
    "END",
    "ROLLBACK",
    "SAVEPOINT",
    "RELEASE",
    "CALL",
    "DO",
    "EXECUTE",
    "PREPARE",
    "DEALLOCATE",
    "VACUUM",
    "ANALYZE",
    "ANALYSE",
    "REINDEX",
    "LOCK",
    "UNLOCK",
    "USE",
    "HANDLER",
    "KILL",
    "FLUSH",
    "INSTALL",
    "IMPORT",
    "DECLARE",
    "FETCH",
    "CLOSE",
    "LISTEN",
    "NOTIFY",
    "UNLISTEN",
    "REFRESH",
    "CLUSTER",
    "COMMENT",
    "REASSIGN",
    "DISCARD",
    "CHECKPOINT",
    "SHOW",
    "DESCRIBE",
    "DESC",
    "OPTIMIZE",
    "REPAIR",
    "CHECK",
    "CHECKSUM",
    "BACKUP",
    "RESTORE",
    "SECURITY",
    "ABORT",
    "TRUNCATE",
    "SHUTDOWN",
];

/// Refuses what the first word already shows is not a read.
pub(crate) fn refuse_by_lead(review: &Review) -> Result<(), ServiceError> {
    let lead = review.lead.as_str();
    if lead == "EXPLAIN" {
        return Err(not_read_only(
            "EXPLAIN is not accepted here because it has its own command.",
        ));
    }
    if NOT_A_READ.contains(&lead) {
        return Err(not_read_only(format!(
            "{lead} statements are not reads, so the statement was refused."
        )));
    }
    Ok(())
}

/// Refuses what the token stream shows before the text is parsed.
pub(crate) fn precheck(review: &Review) -> Result<(), ServiceError> {
    refuse_by_lead(review)?;
    if review.locks {
        return Err(not_read_only(
            "Reads that lock rows (FOR UPDATE, FOR SHARE) are not allowed.",
        ));
    }
    if review.assigns {
        return Err(not_read_only(
            "Assigning to a variable with := is not a read.",
        ));
    }
    if let Some(keyword) = review.writes_out {
        return Err(not_read_only(format!(
            "{keyword} sends a result into a table, variable or file, so it is not a read."
        )));
    }
    if review.named_parameter {
        return Err(not_understood(
            "Named parameters are not supported. Use positional parameters instead.",
        ));
    }
    Ok(())
}

pub(crate) fn not_a_read(review: &Review) -> ServiceError {
    if NOT_A_READ.contains(&review.lead.as_str()) {
        not_read_only(format!(
            "{} statements are not reads, so the statement was refused.",
            review.lead
        ))
    } else {
        not_read_only("This statement changes data or settings, so it is not a read.")
    }
}

/// Walks a parsed statement already known to have passed `precheck`.
pub(crate) fn read_statement(
    dialect: Dialect,
    review: &Review,
    statement: &Statement,
) -> Result<ReadStatement, ServiceError> {
    let Statement::Query(query) = statement else {
        return Err(not_a_read(review));
    };
    let touched = Walker::new(dialect).run(query)?;
    Ok(ReadStatement {
        parameters: review.parameters,
        tables: touched.tables,
        columns: touched.columns,
        functions: touched.functions,
        identifiers: review.identifiers.clone(),
        after_dot: review.after_dot.clone(),
    })
}

pub(crate) fn classify_read_now(
    dialect: Dialect,
    sql: &str,
) -> Result<ReadStatement, ServiceError> {
    let review = review(dialect, sql)?;
    precheck(&review)?;
    let statement = parse_single(dialect, sql)?;
    read_statement(dialect, &review, &statement)
}

pub(crate) fn classify_read(dialect: Dialect, sql: &str) -> Result<ReadStatement, ServiceError> {
    on_worker(|| classify_read_now(dialect, sql))?
}
