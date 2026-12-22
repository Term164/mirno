//! Reads the text of `EXPLAIN FORMAT=TREE` into nodes.

use mirno_contracts::ExplainNode;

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
