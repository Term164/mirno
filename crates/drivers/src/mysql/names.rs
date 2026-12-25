//! How the server compares schema, table and column names.
//!
//! `lower_case_table_names` decides: 0 compares as written, 1 and 2 ignore case. Column names
//! always ignore case. Matching that grants a right uses the server's rule; matching that refuses
//! something ignores case whatever the rule says, so doubt ends in a refusal.

use mirno_policy::MYSQL_SYSTEM_SCHEMAS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Names {
    ignore_case: bool,
}

impl Names {
    /// `None` for a value the server should never report.
    pub fn from_variable(value: u64) -> Option<Self> {
        match value {
            0 => Some(Self { ignore_case: false }),
            1 | 2 => Some(Self { ignore_case: true }),
            _ => None,
        }
    }

    /// The one spelling that stands for every name of the same object on this server.
    pub fn canonical(self, name: &str) -> String {
        if self.ignore_case {
            fold(name)
        } else {
            name.to_owned()
        }
    }

    /// Two names that refer to the same object on this server.
    pub fn same(self, a: &str, b: &str) -> bool {
        self.canonical(a) == self.canonical(b)
    }
}

fn fold(name: &str) -> String {
    name.to_lowercase()
}

/// Names that might refer to the same object. Used where a match refuses.
pub(crate) fn maybe_same(a: &str, b: &str) -> bool {
    fold(a) == fold(b)
}

/// Whether `schema` belongs to the server. Used where a match refuses, so case is ignored.
pub(crate) fn is_system_schema(schema: &str) -> bool {
    MYSQL_SYSTEM_SCHEMAS
        .iter()
        .any(|system| maybe_same(system, schema))
}

/// Column names ignore case on every server.
pub(crate) fn same_column(a: &str, b: &str) -> bool {
    fold(a) == fold(b)
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    #[test]
    fn the_server_rule_decides_what_grants_a_right() {
        let exact = Names::from_variable(0).expect("0");
        assert!(exact.same("events", "events"));
        assert!(!exact.same("events", "Events"));
        for mode in [1, 2] {
            let folded = Names::from_variable(mode).expect("mode");
            assert!(folded.same("events", "EVENTS"));
            assert!(!folded.same("events", "event"));
        }
        assert!(Names::from_variable(3).is_none());
    }

    #[test]
    fn refusals_ignore_case_whatever_the_rule() {
        assert!(maybe_same("Accounts", "accounts"));
        assert!(same_column("Recovery_Code", "recovery_code"));
        assert!(!maybe_same("accounts", "account"));
    }
}
