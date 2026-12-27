//! The restricted columns of a connection. Every place that enforces, shows or fingerprints them
//! asks this type, so they all read a name the same way.

use crate::util::same_ignoring_case;

/// The `(table, column)` pairs a person marked as never readable by an agent or program.
#[derive(Debug, Clone, Default)]
pub(crate) struct RestrictedColumns {
    /// As the person wrote them.
    entries: Vec<(String, String)>,
    /// Folded and sorted, for matching and the fingerprint.
    folded: Vec<(String, String)>,
}

/// Names match without regard to case, in any alphabet: a match too many only refuses more.
fn fold(name: &str) -> String {
    name.to_lowercase()
}

impl RestrictedColumns {
    pub(crate) fn new(entries: &[(String, String)]) -> Self {
        let mut folded: Vec<(String, String)> =
            entries.iter().map(|(t, c)| (fold(t), fold(c))).collect();
        folded.sort();
        Self {
            entries: entries.to_vec(),
            folded,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The pairs as they were written, for what a person reads and what the engine is told.
    pub(crate) fn entries(&self) -> &[(String, String)] {
        &self.entries
    }

    /// Whether `table` is one of the tables that has a restricted column.
    pub(crate) fn has_table(&self, table: &str) -> bool {
        let table = fold(table);
        self.folded.iter().any(|(t, _)| *t == table)
    }

    /// Whether two names of tables, or of columns, are the same one for a restriction.
    pub(crate) fn same_name(a: &str, b: &str) -> bool {
        fold(a) == fold(b)
    }

    pub(crate) fn contains(&self, table: &str, column: &str) -> bool {
        let (table, column) = (fold(table), fold(column));
        self.folded.iter().any(|(t, c)| *t == table && *c == column)
    }

    /// Whether any table has a restricted column of this name. Used where the table of a column
    /// is not known.
    pub(crate) fn has_column_anywhere(&self, column: &str) -> bool {
        let column = fold(column);
        self.folded.iter().any(|(_, c)| *c == column)
    }

    /// Whether text that may not be SQL a parser understands has the name of a restricted column in
    /// it as a word. Names in comments and strings count too: a match too many only refuses more.
    pub(crate) fn named_in(&self, text: &str) -> bool {
        let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        // A quote inside a quoted name is written twice.
        let text = fold(text).replace("\"\"", "\"").replace("``", "`");
        self.folded.iter().any(|(_, column)| {
            !column.is_empty()
                && text.match_indices(column.as_str()).any(|(at, found)| {
                    let before = text[..at].chars().next_back();
                    let after = text[at + found.len()..].chars().next();
                    !before.is_some_and(part) && !after.is_some_and(part)
                })
        })
    }

    /// The restricted columns of one table, folded and in order.
    pub(crate) fn columns_of(&self, table: &str) -> Vec<&str> {
        let table = fold(table);
        self.folded
            .iter()
            .filter(|(t, _)| *t == table)
            .map(|(_, c)| c.as_str())
            .collect()
    }

    /// The first restricted column of `table` that `columns` mention.
    pub(crate) fn mentioned<'a>(&'a self, table: &str, columns: &[String]) -> Option<&'a str> {
        self.columns_of(table)
            .into_iter()
            .find(|restricted| columns.iter().any(|c| same_ignoring_case(c, restricted)))
    }

    /// What a configuration fingerprint holds of these. Order and case change nothing.
    pub(crate) fn fingerprint_part(&self) -> String {
        format!("{:?}", self.folded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(pairs: &[(&str, &str)]) -> RestrictedColumns {
        RestrictedColumns::new(
            &pairs
                .iter()
                .map(|(t, c)| ((*t).to_owned(), (*c).to_owned()))
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn names_match_in_any_case() {
        let restricted = of(&[("Accounts", "SSN")]);
        assert!(restricted.contains("accounts", "ssn"));
        assert!(restricted.has_table("ACCOUNTS"));
        assert!(restricted.has_column_anywhere("Ssn"));
        assert!(!restricted.contains("events", "ssn"));
        assert!(!restricted.has_table("events"));
    }

    #[test]
    fn a_name_is_found_in_text_that_no_parser_reads() {
        let restricted = of(&[("accounts", "ssn"), ("accounts", "home \"street\"")]);
        assert!(restricted.named_in("SELEC a.SSN FRM accounts"));
        assert!(restricted.named_in("SELECT \"ssn\""));
        assert!(restricted.named_in("SELECT \"home \"\"street\"\"\" FROM accounts"));
        assert!(!restricted.named_in("SELECT ssn_hint, lessn FROM accounts"));
        assert!(!of(&[]).named_in("SELECT ssn"));
    }

    #[test]
    fn the_entries_stay_as_written() {
        let restricted = of(&[("Accounts", "SSN")]);
        assert_eq!(
            restricted.entries(),
            [("Accounts".to_owned(), "SSN".to_owned())]
        );
    }

    #[test]
    fn a_table_lists_its_columns_in_order() {
        let restricted = of(&[("a", "z"), ("b", "x"), ("A", "m")]);
        assert_eq!(restricted.columns_of("a"), ["m", "z"]);
        assert!(restricted.columns_of("c").is_empty());
    }

    #[test]
    fn a_mentioned_column_is_found_in_any_case() {
        let restricted = of(&[("a", "ssn"), ("a", "dob")]);
        let columns = ["id".to_owned(), "SSN".to_owned()];
        assert_eq!(restricted.mentioned("A", &columns), Some("ssn"));
        assert_eq!(restricted.mentioned("b", &columns), None);
    }
}
