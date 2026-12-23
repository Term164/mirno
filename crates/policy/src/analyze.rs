//! Splits a script into statements for the editor.

use mirno_contracts::{Classification, Dialect, ErrorCode, ServiceError, StatementSpan};

use crate::classify::classify_now;
use crate::limits::MAX_SCRIPT_BYTES;
use crate::prepare::on_worker;
use crate::scan::scan;

fn too_large(len: usize) -> Vec<StatementSpan> {
    vec![StatementSpan {
        start: 0,
        end: u32::try_from(len.min(MAX_SCRIPT_BYTES)).unwrap_or(u32::MAX),
        classification: Classification::Rejected {
            error: ServiceError::new(
                ErrorCode::SqlNotUnderstood,
                "The script is too long to check, so it was refused.",
            ),
        },
    }]
}

pub(crate) fn analyze(dialect: Dialect, sql: &str) -> Vec<StatementSpan> {
    if sql.len() > MAX_SCRIPT_BYTES {
        return too_large(sql.len());
    }
    let scanned = scan(dialect, sql);
    let worked = on_worker(|| {
        scanned
            .segments
            .iter()
            .filter_map(|segment| {
                let start = u32::try_from(segment.start).ok()?;
                let end = u32::try_from(segment.end).ok()?;
                let text = sql.get(segment.raw_start..segment.raw_end)?;
                Some(StatementSpan {
                    start,
                    end,
                    classification: classify_now(dialect, text),
                })
            })
            .collect::<Vec<_>>()
    });
    match worked {
        Ok(spans) => spans,
        Err(error) => scanned
            .segments
            .iter()
            .filter_map(|segment| {
                Some(StatementSpan {
                    start: u32::try_from(segment.start).ok()?,
                    end: u32::try_from(segment.end).ok()?,
                    classification: Classification::Rejected {
                        error: error.clone(),
                    },
                })
            })
            .collect(),
    }
}
