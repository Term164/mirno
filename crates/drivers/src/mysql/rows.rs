//! Small readers for result rows the driver builds itself.

use mysql_async::{Conn, Error, Params, Row, Value, prelude::Queryable};

/// Runs one of the driver's own questions, and keeps no statement on the server.
pub(crate) async fn ask(
    conn: &mut Conn,
    sql: &str,
    params: impl Into<Params>,
) -> Result<Vec<Row>, Error> {
    let params = params.into();
    let statement = conn.prep(sql).await?;
    let rows = conn.exec(&statement, params).await?;
    conn.close(statement).await?;
    Ok(rows)
}

/// Text of a column. The information schema may report names as binary strings, so bytes are
/// read as UTF-8 whatever the declared character set.
pub(crate) fn text(row: &Row, index: usize) -> String {
    opt_text(row, index).unwrap_or_default()
}

pub(crate) fn opt_text(row: &Row, index: usize) -> Option<String> {
    match row.as_ref(index)? {
        Value::NULL => None,
        Value::Bytes(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        Value::Int(v) => Some(v.to_string()),
        Value::UInt(v) => Some(v.to_string()),
        Value::Float(v) => Some(v.to_string()),
        Value::Double(v) => Some(v.to_string()),
        Value::Date(..) | Value::Time(..) => None,
    }
}

pub(crate) fn opt_uint(row: &Row, index: usize) -> Option<u64> {
    match row.as_ref(index)? {
        Value::Int(v) => u64::try_from(*v).ok(),
        Value::UInt(v) => Some(*v),
        Value::Bytes(bytes) => std::str::from_utf8(bytes).ok()?.trim().parse().ok(),
        _ => None,
    }
}
