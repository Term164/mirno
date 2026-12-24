//! Reads what the server writes down about a column.

use mirno_contracts::ColumnType;

/// What a column declared as this shows in a result, such as `decimal(10,2) unsigned`.
pub(super) fn declared_type(declared: &str) -> ColumnType {
    let declared = declared.to_ascii_lowercase();
    if matches!(declared.as_str(), "tinyint(1)" | "bit(1)") {
        return ColumnType::Bool;
    }
    let end = declared
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(declared.len());
    match &declared[..end] {
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "bit" | "year" => ColumnType::Int,
        "decimal" => ColumnType::Decimal,
        "float" | "double" => ColumnType::Float,
        "char" | "varchar" | "tinytext" | "text" | "mediumtext" | "longtext" | "enum" | "set" => {
            ColumnType::Text
        }
        "json" => ColumnType::Json,
        "date" => ColumnType::Date,
        "time" => ColumnType::Time,
        "datetime" | "timestamp" => ColumnType::Timestamp,
        "binary" | "varbinary" | "tinyblob" | "blob" | "mediumblob" | "longblob" => {
            ColumnType::Bytes
        }
        _ => ColumnType::Unknown,
    }
}

/// The members of a declaration such as `enum('a','it''s')`. `None` when it cannot be read.
pub(super) fn enum_members(declared: &str) -> Option<Vec<String>> {
    let mut rest = declared.strip_prefix("enum(")?.strip_suffix(')')?;
    // The server writes some characters with a backslash, in a way that depends on its version.
    if rest.contains('\\') {
        return None;
    }
    let mut found = Vec::new();
    loop {
        rest = rest.strip_prefix('\'')?;
        let mut member = String::new();
        loop {
            let end = rest.find('\'')?;
            member.push_str(&rest[..end]);
            rest = &rest[end + 1..];
            match rest.strip_prefix('\'') {
                Some(after) => {
                    member.push('\'');
                    rest = after;
                }
                None => break,
            }
        }
        found.push(member);
        if rest.is_empty() {
            return Some(found);
        }
        rest = rest.strip_prefix(',')?;
    }
}

/// The condition of a CHECK as SQL. The information schema puts a backslash before each quote of a
/// text. `None` when there is another backslash, which could stand for more than one thing.
pub(super) fn plain_condition(clause: &str) -> Option<String> {
    let plain = clause.replace("\\'", "'");
    (!plain.contains('\\')).then_some(plain)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    #[test]
    fn a_declared_type_is_the_type_that_its_values_have() {
        for (declared, expected) in [
            ("tinyint(1)", ColumnType::Bool),
            ("tinyint(1) unsigned", ColumnType::Int),
            ("bigint unsigned", ColumnType::Int),
            ("decimal(10,2)", ColumnType::Decimal),
            ("enum('a','b')", ColumnType::Text),
            ("datetime(6)", ColumnType::Timestamp),
            ("varbinary(16)", ColumnType::Bytes),
            ("point", ColumnType::Unknown),
        ] {
            assert_eq!(declared_type(declared), expected, "{declared}");
        }
    }

    #[test]
    fn the_members_of_an_enum_are_read_from_its_declaration() {
        assert_eq!(enum_members("enum('a','b c')").unwrap(), ["a", "b c"]);
        assert_eq!(
            enum_members("enum('it''s',''',','')").unwrap(),
            ["it's", "',", ""]
        );
        for broken in [
            "enum(",
            "enum('a",
            "enum('a' 'b')",
            "set('a')",
            r"enum('a\\b')",
        ] {
            assert_eq!(enum_members(broken), None, "{broken}");
        }
    }

    #[test]
    fn a_condition_loses_the_backslashes_before_its_quotes_and_no_others() {
        assert_eq!(
            plain_condition(r"(`a` in (_utf8mb4\'x\',_utf8mb4\'y\'))").unwrap(),
            "(`a` in (_utf8mb4'x',_utf8mb4'y'))"
        );
        assert_eq!(plain_condition(r"(`a` = _utf8mb4\'x\\y\')"), None);
    }
}
