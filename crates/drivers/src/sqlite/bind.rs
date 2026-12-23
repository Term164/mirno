//! Binds a caller's values to a prepared statement.

use super::worker::Ctx;
use crate::DriverError;
use mirno_contracts::{Cell, ErrorCode, QueryParam};
use rusqlite::types::Value;

impl Ctx {
    pub(super) fn bind(
        &self,
        statement: &mut rusqlite::Statement<'_>,
        params: &[QueryParam],
    ) -> Result<(), DriverError> {
        for (index, param) in params.iter().enumerate() {
            if let Some(cell) = &param.value {
                statement
                    .raw_bind_parameter(index + 1, to_value(cell)?)
                    .map_err(|error| self.map_error(&error))?;
            }
        }
        Ok(())
    }
}

/// Converts a bound cell. Binary values carry no bytes in the contract and cannot be bound.
pub(super) fn to_value(cell: &Cell) -> Result<Value, DriverError> {
    let invalid = |message: &str| DriverError::new(ErrorCode::InvalidRequest, message);
    Ok(match cell {
        Cell::Null => Value::Null,
        Cell::Bool { v } => Value::Integer(i64::from(*v)),
        Cell::Int { v } => Value::Integer(
            v.parse()
                .map_err(|_| invalid("A whole-number value is out of range."))?,
        ),
        Cell::Float { v } => Value::Real(
            v.parse()
                .map_err(|_| invalid("A decimal-number value is not a number."))?,
        ),
        Cell::Decimal { v }
        | Cell::Text { v, .. }
        | Cell::Json { v }
        | Cell::Date { v }
        | Cell::Time { v }
        | Cell::Timestamp { v, .. }
        | Cell::Uuid { v } => Value::Text(v.clone()),
        Cell::Bytes { .. } | Cell::Unsupported { .. } => {
            return Err(crate::binding::unbindable());
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_values_cannot_be_bound() {
        assert!(to_value(&Cell::Bytes { size: 3 }).is_err());
        assert_eq!(to_value(&Cell::int(7)).ok(), Some(Value::Integer(7)));
        assert!(
            to_value(&Cell::Int {
                v: "9223372036854775808".to_owned()
            })
            .is_err()
        );
    }
}
