//! The query plan of a statement, as a tree.

use super::{guard, worker::Ctx};
use crate::limits::MAX_PLAN_DEPTH;
use crate::{DriverError, ExplainRequest, Plan};
use mirno_contracts::ExplainNode;
use rusqlite::Connection;
use std::time::Instant;

impl Ctx {
    pub(super) fn explain(
        &self,
        db: &mut Connection,
        id: u64,
        request: &ExplainRequest,
    ) -> Result<Plan, DriverError> {
        let ExplainRequest {
            sql,
            params,
            scope,
            timeout,
            names: _,
        } = request;
        guard::require_single_statement(sql)?;
        guard::require_read_keyword(sql)?;
        let deadline = Instant::now() + *timeout;
        self.supervised(db, id, deadline, None, Some((scope, sql)), |db| {
            let text = format!("EXPLAIN QUERY PLAN {sql}");
            let mut statement = db
                .prepare(&text)
                .map_err(|error| self.map_prepare(&error))?;
            self.verify_schema(db)?;
            // A plan is asked for with whatever values the caller has, so extra ones are ignored.
            let wanted = params.len().min(statement.parameter_count());
            self.bind(&mut statement, &params[..wanted])?;
            let mut rows = statement.raw_query();
            let mut flat: Vec<(i64, i64, String)> = Vec::new();
            let mut first = true;
            while let Some(row) = rows.next().map_err(|error| self.map_error(&error))? {
                if std::mem::take(&mut first) {
                    self.verify_schema(db)?;
                }
                flat.push((
                    row.get(0).map_err(|error| self.map_error(&error))?,
                    row.get(1).map_err(|error| self.map_error(&error))?,
                    row.get(3).map_err(|error| self.map_error(&error))?,
                ));
            }
            Ok(plan_tree(&flat))
        })
    }
}

fn plan_tree(flat: &[(i64, i64, String)]) -> Plan {
    fn build(flat: &[(i64, i64, String)], parent: i64, depth: usize) -> Vec<ExplainNode> {
        let level: Vec<&(i64, i64, String)> =
            flat.iter().filter(|(_, p, _)| *p == parent).collect();
        if depth > MAX_PLAN_DEPTH {
            return if level.is_empty() {
                Vec::new()
            } else {
                vec![Plan::cut_off()]
            };
        }
        level
            .into_iter()
            .map(|(id, _, detail)| {
                let (label, rest) = split_label(detail);
                ExplainNode {
                    label,
                    detail: rest,
                    estimated_cost: None,
                    estimated_rows: None,
                    children: build(flat, *id, depth + 1),
                }
            })
            .collect()
    }
    fn render(nodes: &[ExplainNode], prefix: &str, out: &mut String) {
        for (index, node) in nodes.iter().enumerate() {
            let last = index + 1 == nodes.len();
            out.push_str(prefix);
            out.push_str(if last { "`--" } else { "|--" });
            out.push_str(&node.label);
            if let Some(detail) = &node.detail {
                out.push(' ');
                out.push_str(detail);
            }
            out.push('\n');
            let next = format!("{prefix}{}", if last { "   " } else { "|  " });
            render(&node.children, &next, out);
        }
    }
    let nodes = build(flat, 0, 0);
    let mut raw = String::from("QUERY PLAN\n");
    render(&nodes, "", &mut raw);
    Plan { nodes, raw }
}

fn split_label(detail: &str) -> (String, Option<String>) {
    let mut words = detail.splitn(3, ' ');
    match (words.next(), words.next(), words.next()) {
        (Some(verb @ ("SCAN" | "SEARCH")), Some(table), rest) => (
            format!("{verb} {table}"),
            rest.map(str::to_owned).filter(|r| !r.is_empty()),
        ),
        _ => (detail.to_owned(), None),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    #[test]
    fn a_plan_deeper_than_the_limit_says_it_was_cut_off() {
        let depth = i64::try_from(MAX_PLAN_DEPTH).expect("small") + 3;
        let flat: Vec<(i64, i64, String)> = (1..=depth)
            .map(|id| (id, id - 1, format!("SCAN t{id}")))
            .collect();
        let Plan { nodes, raw } = plan_tree(&flat);
        let mut node = &nodes[0];
        let mut levels = 1;
        while let Some(child) = node.children.first() {
            node = child;
            levels += 1;
        }
        assert_eq!(levels, MAX_PLAN_DEPTH + 2);
        assert_eq!(node, &Plan::cut_off());
        assert!(raw.contains(&Plan::cut_off().label));
        let shallow = plan_tree(&flat[..MAX_PLAN_DEPTH]);
        assert!(!shallow.raw.contains(&Plan::cut_off().label));
    }

    #[test]
    fn plan_tree_nests_by_parent() {
        let flat = vec![
            (
                2,
                0,
                "SEARCH accounts USING INTEGER PRIMARY KEY (rowid=?)".to_owned(),
            ),
            (5, 2, "SCAN events".to_owned()),
            (9, 0, "USE TEMP B-TREE FOR ORDER BY".to_owned()),
        ];
        let Plan { nodes, raw } = plan_tree(&flat);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].label, "SEARCH accounts");
        assert_eq!(
            nodes[0].detail.as_deref(),
            Some("USING INTEGER PRIMARY KEY (rowid=?)")
        );
        assert_eq!(nodes[0].children[0].label, "SCAN events");
        assert_eq!(nodes[1].label, "USE TEMP B-TREE FOR ORDER BY");
        assert!(raw.starts_with("QUERY PLAN\n|--SEARCH accounts"));
        assert!(raw.contains("|  `--SCAN events"));
    }
}
