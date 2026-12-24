//! Reads what the server writes down about a column.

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
