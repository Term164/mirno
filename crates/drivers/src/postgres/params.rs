//! Parameters and raw values on the wire.
//!
//! Statement parameters travel in the text format. The server reads the text with the input
//! function of whatever type the statement expects, so a timestamp, a `numeric` with any number of
//! digits, an enum, a range or an extension type all arrive exactly as written, and a value that
//! does not fit is the server's to refuse.

use crate::DriverError;
use mirno_contracts::{Cell, ErrorCode, QueryParam};
use std::error::Error;
use tokio_postgres::types::{
    Format, FromSql, IsNull, ToSql, Type, private::BytesMut, to_sql_checked,
};

type Failure = Box<dyn Error + Sync + Send>;

/// A value bound as text, or SQL NULL.
#[derive(Debug)]
pub(super) struct TextParam(Option<String>);

impl ToSql for TextParam {
    fn to_sql(&self, _ty: &Type, out: &mut BytesMut) -> Result<IsNull, Failure> {
        match &self.0 {
            None => Ok(IsNull::Yes),
            Some(text) => {
                out.extend_from_slice(text.as_bytes());
                Ok(IsNull::No)
            }
        }
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    fn encode_format(&self, _ty: &Type) -> Format {
        Format::Text
    }

    to_sql_checked!();
}

/// A value in the binary format, passed through untouched.
#[derive(Debug)]
pub(super) struct RawParam<'a>(pub &'a [u8]);

impl ToSql for RawParam<'_> {
    fn to_sql(&self, _ty: &Type, out: &mut BytesMut) -> Result<IsNull, Failure> {
        out.extend_from_slice(self.0);
        Ok(IsNull::No)
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    to_sql_checked!();
}

/// One column of a row, undecoded.
#[derive(Debug)]
pub(super) struct Raw<'a>(pub Option<&'a [u8]>);

impl<'a> FromSql<'a> for Raw<'a> {
    fn from_sql(_ty: &Type, raw: &'a [u8]) -> Result<Self, Failure> {
        Ok(Self(Some(raw)))
    }

    fn from_sql_null(_ty: &Type) -> Result<Self, Failure> {
        Ok(Self(None))
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

fn invalid(message: &str) -> DriverError {
    DriverError::new(ErrorCode::InvalidRequest, message)
}

/// The text a cell is bound as. Binary values carry no bytes in the contract, so they cannot be
/// bound.
fn text_of(cell: &Cell) -> Result<Option<String>, DriverError> {
    Ok(match cell {
        Cell::Null => None,
        Cell::Bool { v } => Some(if *v { "true" } else { "false" }.to_owned()),
        Cell::Int { v }
        | Cell::Decimal { v }
        | Cell::Float { v }
        | Cell::Text { v, .. }
        | Cell::Json { v }
        | Cell::Date { v }
        | Cell::Time { v }
        | Cell::Timestamp { v, .. }
        | Cell::Uuid { v } => Some(v.clone()),
        Cell::Bytes { .. } | Cell::Unsupported { .. } => {
            return Err(invalid(
                "That kind of value cannot be bound to a placeholder.",
            ));
        }
    })
}

/// Checks the values against the placeholders the statement has and prepares them for sending.
///
/// # Errors
/// A placeholder without a value, more values than placeholders, or a value that cannot be bound.
pub(super) fn bind(expected: usize, given: &[QueryParam]) -> Result<Vec<TextParam>, DriverError> {
    if given.len() < expected || given.iter().take(expected).any(|p| p.value.is_none()) {
        return Err(DriverError::new(
            ErrorCode::MissingBinding,
            "Every placeholder needs a value before the query can run.",
        ));
    }
    if given.len() > expected {
        return Err(invalid(
            "More values were given than the statement has placeholders.",
        ));
    }
    given
        .iter()
        .map(|p| match &p.value {
            Some(cell) => text_of(cell).map(TextParam),
            None => Err(invalid("A placeholder has no value.")),
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use mirno_contracts::ColumnType;

    fn param(value: Option<Cell>) -> QueryParam {
        QueryParam {
            label: "x".to_owned(),
            param_type: ColumnType::Unknown,
            value,
        }
    }

    #[test]
    fn values_become_text_and_null_stays_null() {
        let bound = bind(
            4,
            &[
                param(Some(Cell::Null)),
                param(Some(Cell::Bool { v: true })),
                param(Some(Cell::Decimal {
                    v: "12345678901234567890.123456789012345678".to_owned(),
                })),
                param(Some(Cell::Timestamp {
                    v: "2026-12-22T09:00:00Z".to_owned(),
                    zoned: true,
                })),
            ],
        )
        .expect("bind");
        assert!(bound[0].0.is_none());
        assert_eq!(bound[1].0.as_deref(), Some("true"));
        assert_eq!(
            bound[2].0.as_deref(),
            Some("12345678901234567890.123456789012345678")
        );
        assert_eq!(bound[3].0.as_deref(), Some("2026-12-22T09:00:00Z"));
    }

    #[test]
    fn mismatched_counts_and_binary_values_are_refused() {
        assert_eq!(
            bind(1, &[param(None)]).expect_err("missing").code,
            ErrorCode::MissingBinding
        );
        assert_eq!(
            bind(1, &[]).expect_err("none").code,
            ErrorCode::MissingBinding
        );
        assert_eq!(
            bind(0, &[param(Some(Cell::Null))]).expect_err("extra").code,
            ErrorCode::InvalidRequest
        );
        assert!(bind(1, &[param(Some(Cell::Bytes { size: 2 }))]).is_err());
        assert!(bind(0, &[]).expect("none").is_empty());
    }
}
