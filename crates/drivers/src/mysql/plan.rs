//! Reads the text of `EXPLAIN FORMAT=TREE` into nodes, and judges the tables of `EXPLAIN
//! FORMAT=JSON`.

use mirno_contracts::ExplainNode;
use serde_json::{Map, Value};

const INDENT: usize = 4;

struct Flat {
    depth: usize,
    node: ExplainNode,
}

/// Splits `label: detail`. A line without a colon is all label.
fn split_label(text: &str) -> (String, Option<String>) {
    match text.split_once(": ") {
        Some((label, detail)) if !label.is_empty() => {
            (label.to_owned(), Some(detail.trim().to_owned()))
        }
        _ => (text.trim().to_owned(), None),
    }
}

/// Cuts `(cost=1.5 rows=10)` off the end of a node line.
fn split_estimate(text: &str) -> (&str, Option<String>, Option<u64>) {
    let trimmed = text.trim_end();
    let Some(start) = trimmed.rfind("  (") else {
        return (trimmed, None, None);
    };
    let inner = &trimmed[start + 3..];
    let Some(inner) = inner.strip_suffix(')') else {
        return (trimmed, None, None);
    };
    if !inner.starts_with("cost=") {
        return (trimmed, None, None);
    }
    let mut cost = None;
    let mut rows = None;
    for part in inner.split(' ') {
        if let Some(value) = part.strip_prefix("cost=") {
            cost = Some(value.to_owned());
        } else if let Some(value) = part.strip_prefix("rows=") {
            rows = value
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| v.round() as u64);
        }
    }
    (&trimmed[..start], cost, rows)
}

/// A node of the plan that names a table is an engine table when it carries the storage engine's
/// statistics. The tables of the information schema that take no lock are filled by the server
/// itself, have no engine and carry none, whatever alias they were given. A node that stands for a
/// subquery that was materialised carries the plan of that subquery, whose own nodes are judged in
/// turn. A node with no name is a message, such as "no matching row in const table".
fn is_engine_table(table: &Map<String, Value>) -> bool {
    if !table.contains_key("table_name") || table.contains_key("materialized_from_subquery") {
        return true;
    }
    table.contains_key("rows_examined_per_scan") && table.contains_key("cost_info")
}

fn only_engine_nodes(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            let own = match map.get("table") {
                Some(Value::Object(table)) => is_engine_table(table),
                _ => true,
            };
            own && map.values().all(only_engine_nodes)
        }
        Value::Array(items) => items.iter().all(only_engine_nodes),
        _ => true,
    }
}

/// True when every table node of an `EXPLAIN FORMAT=JSON` plan is an engine table, so each of them
/// took a metadata lock that the lock list shows. A plan that cannot be read is not accepted.
#[must_use]
pub(crate) fn only_engine_tables(raw: &str) -> bool {
    match serde_json::from_str::<Value>(raw) {
        Ok(plan) => {
            plan.get("query_block").is_some_and(Value::is_object) && only_engine_nodes(&plan)
        }
        Err(_) => false,
    }
}

#[must_use]
pub(crate) fn parse_tree(text: &str) -> Vec<ExplainNode> {
    let mut flat: Vec<Flat> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let body = line.trim_start();
        if let Some(rest) = body.strip_prefix("-> ") {
            let (label_text, estimated_cost, estimated_rows) = split_estimate(rest);
            let (label, detail) = split_label(label_text);
            flat.push(Flat {
                depth: indent / INDENT,
                node: ExplainNode {
                    label,
                    detail,
                    estimated_cost,
                    estimated_rows,
                    children: Vec::new(),
                },
            });
        } else if let Some(last) = flat.last_mut() {
            let more = body.trim();
            last.node.detail = Some(match last.node.detail.take() {
                Some(detail) => format!("{detail} {more}"),
                None => more.to_owned(),
            });
        }
    }
    nest(&mut flat.into_iter().peekable(), 0)
}

fn nest(
    flat: &mut std::iter::Peekable<std::vec::IntoIter<Flat>>,
    depth: usize,
) -> Vec<ExplainNode> {
    let mut nodes = Vec::new();
    while let Some(next) = flat.peek() {
        if next.depth < depth {
            break;
        }
        let Some(Flat {
            mut node,
            depth: own,
        }) = flat.next()
        else {
            break;
        };
        node.children = nest(flat, own + 1);
        nodes.push(node);
    }
    nodes
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    const ENGINE: &str = r#"{"query_block":{"select_id":1,"nested_loop":[{"table":{"table_name":"x",
        "access_type":"ALL","rows_examined_per_scan":2,"filtered":"100.00",
        "cost_info":{"read_cost":"0.25"}}}]}}"#;

    #[test]
    fn a_plan_of_engine_tables_is_accepted() {
        assert!(only_engine_tables(ENGINE));
        // No tables, a constant that was read before execution, and a message in place of a table.
        assert!(only_engine_tables(
            r#"{"query_block":{"select_id":1,"message":"No tables used"}}"#
        ));
        assert!(only_engine_tables(
            r#"{"query_block":{"select_id":1,"message":"no matching row in const table",
            "table":{"materialized_from_subquery":{"query_block":{"select_id":2,"message":"Zero limit"}}}}}"#
        ));
        // A union result is not a table node.
        assert!(only_engine_tables(
            r#"{"query_block":{"union_result":{"table_name":"<union1,2>","access_type":"ALL",
            "query_specifications":[]}}}"#
        ));
    }

    #[test]
    fn a_table_node_without_statistics_is_refused_wherever_it_sits_and_whatever_it_is_called() {
        let bare = r#"{"table_name":"zz","access_type":"ALL","used_columns":["A"]}"#;
        for plan in [
            format!(r#"{{"query_block":{{"select_id":1,"table":{bare}}}}}"#),
            format!(
                r#"{{"query_block":{{"select_id":1,"message":"No tables used",
                "optimized_away_subqueries":[{{"query_block":{{"select_id":2,"table":{bare}}}}}]}}}}"#
            ),
            format!(
                r#"{{"query_block":{{"select_id":1,"table":{{"table_name":"d","access_type":"system",
                "rows_examined_per_scan":1,"cost_info":{{}},
                "materialized_from_subquery":{{"query_block":{{"select_id":2,"table":{bare}}}}}}}}}}}"#
            ),
            // A name made to look like a node the server makes itself.
            r#"{"query_block":{"select_id":1,"table":{"table_name":"<union1,2>","access_type":"ALL"}}}"#
                .to_owned(),
        ] {
            assert!(!only_engine_tables(&plan), "{plan}");
        }
    }

    #[test]
    fn a_plan_that_cannot_be_read_is_not_accepted() {
        for raw in ["", "not json", "[]", "{}", r#"{"query_block":3}"#] {
            assert!(!only_engine_tables(raw), "{raw}");
        }
    }

    #[test]
    fn a_tree_becomes_nested_nodes_with_estimates() {
        let text = "-> Sort: events.id DESC  (cost=263 rows=2614)\n    -> Filter: (events.account_id = 5)  (cost=1.5e+3 rows=261)\n        -> Table scan on events  (cost=263 rows=2614)\n";
        let nodes = parse_tree(text);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].label, "Sort");
        assert_eq!(nodes[0].detail.as_deref(), Some("events.id DESC"));
        assert_eq!(nodes[0].estimated_cost.as_deref(), Some("263"));
        assert_eq!(nodes[0].estimated_rows, Some(2614));
        let filter = &nodes[0].children[0];
        assert_eq!(filter.label, "Filter");
        assert_eq!(filter.estimated_cost.as_deref(), Some("1.5e+3"));
        let scan = &filter.children[0];
        assert_eq!(scan.label, "Table scan on events");
        assert_eq!(scan.detail, None);
        assert!(scan.children.is_empty());
    }

    #[test]
    fn siblings_and_lines_without_estimates_are_kept() {
        let text = "-> Nested loop inner join\n    -> Rows fetched before execution\n    -> Index lookup on t using k (a=1)  (cost=0.35..1.2 rows=1)\n";
        let nodes = parse_tree(text);
        assert_eq!(nodes[0].children.len(), 2);
        assert_eq!(nodes[0].children[0].estimated_rows, None);
        assert_eq!(
            nodes[0].children[1].estimated_cost.as_deref(),
            Some("0.35..1.2")
        );
        assert!(parse_tree("").is_empty());
    }
}
