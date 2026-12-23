//! Turns the JSON plan of `EXPLAIN (FORMAT JSON)` into plan nodes.
//!
//! The plan comes from the server's planner and is never executed. Only fixed keys are copied out,
//! so a plan cannot smuggle text into the result beyond the expressions the statement itself holds.

use crate::Plan;
use crate::limits::MAX_PLAN_DEPTH;
use mirno_contracts::ExplainNode;
use serde_json::Value;

/// Keys shown as detail, in this order.
const DETAIL_KEYS: &[&str] = &[
    "Join Type",
    "Strategy",
    "Index Cond",
    "Recheck Cond",
    "Filter",
    "Hash Cond",
    "Merge Cond",
    "Join Filter",
    "Sort Key",
    "Group Key",
];

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().filter_map(text).collect();
            (!parts.is_empty()).then(|| parts.join(", "))
        }
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn node(plan: &Value, depth: usize) -> Option<ExplainNode> {
    let object = plan.as_object()?;
    let kind = object.get("Node Type")?.as_str()?;
    let mut label = kind.to_owned();
    if let Some(index) = object.get("Index Name").and_then(Value::as_str) {
        label.push_str(&format!(" using {index}"));
    }
    if let Some(relation) = object.get("Relation Name").and_then(Value::as_str) {
        label.push_str(&format!(" on {relation}"));
    }
    let detail: Vec<String> = DETAIL_KEYS
        .iter()
        .filter_map(|key| {
            let value = object.get(*key).and_then(text)?;
            Some(format!("{key}: {value}"))
        })
        .collect();
    let cost = match (
        object.get("Startup Cost").and_then(Value::as_f64),
        object.get("Total Cost").and_then(Value::as_f64),
    ) {
        (Some(start), Some(total)) => Some(format!("{start:.2}..{total:.2}")),
        _ => None,
    };
    let children = if depth < MAX_PLAN_DEPTH {
        object
            .get("Plans")
            .and_then(Value::as_array)
            .map(|plans| plans.iter().filter_map(|p| node(p, depth + 1)).collect())
            .unwrap_or_default()
    } else if object
        .get("Plans")
        .and_then(Value::as_array)
        .is_some_and(|plans| !plans.is_empty())
    {
        vec![Plan::cut_off()]
    } else {
        Vec::new()
    };
    Some(ExplainNode {
        label,
        detail: (!detail.is_empty()).then(|| detail.join("; ")),
        estimated_cost: cost,
        estimated_rows: object.get("Plan Rows").and_then(Value::as_u64),
        children,
    })
}

/// The plan tree and the plan as indented JSON. `None` when the text is not a plan.
pub(super) fn parse(json: &str) -> Option<Plan> {
    let value: Value = serde_json::from_str(json).ok()?;
    let nodes: Vec<ExplainNode> = value
        .as_array()?
        .iter()
        .filter_map(|entry| node(entry.get("Plan")?, 0))
        .collect();
    if nodes.is_empty() {
        return None;
    }
    Some(Plan {
        nodes,
        raw: serde_json::to_string_pretty(&value).ok()?,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    #[test]
    fn a_plan_becomes_a_tree() {
        let json = r#"[{"Plan": {"Node Type": "Nested Loop", "Join Type": "Inner",
          "Startup Cost": 0.5, "Total Cost": 12.345, "Plan Rows": 7,
          "Plans": [
            {"Node Type": "Seq Scan", "Relation Name": "events", "Filter": "(kind = 'x'::text)", "Plan Rows": 3},
            {"Node Type": "Index Scan", "Index Name": "accounts_pkey", "Relation Name": "accounts",
             "Index Cond": "(id = events.account_id)", "Plan Rows": 1}]}}]"#;
        let Plan { nodes, raw } = parse(json).expect("plan");
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].label, "Nested Loop");
        assert_eq!(nodes[0].detail.as_deref(), Some("Join Type: Inner"));
        assert_eq!(nodes[0].estimated_cost.as_deref(), Some("0.50..12.35"));
        assert_eq!(nodes[0].estimated_rows, Some(7));
        assert_eq!(nodes[0].children[0].label, "Seq Scan on events");
        assert_eq!(
            nodes[0].children[0].detail.as_deref(),
            Some("Filter: (kind = 'x'::text)")
        );
        assert_eq!(
            nodes[0].children[1].label,
            "Index Scan using accounts_pkey on accounts"
        );
        assert!(raw.contains("\n  "), "indented");
    }

    /// The JSON reader stops at 128 levels, which is fewer than the limit here allows, so the tree
    /// is built by hand.
    #[test]
    fn a_plan_deeper_than_the_limit_says_it_was_cut_off() {
        let mut deep = serde_json::json!({"Node Type": "Result"});
        for _ in 0..MAX_PLAN_DEPTH + 5 {
            deep = serde_json::json!({"Node Type": "Result", "Plans": [deep]});
        }
        let top = node(&deep, 0).expect("plan");
        let mut current = &top;
        let mut levels = 1;
        while let Some(child) = current.children.first() {
            current = child;
            levels += 1;
        }
        assert_eq!(levels, MAX_PLAN_DEPTH + 2);
        assert_eq!(current, &Plan::cut_off());
    }

    #[test]
    fn text_that_is_not_a_plan_is_refused_and_depth_is_bounded() {
        assert!(parse("not json").is_none());
        assert!(parse("[]").is_none());
        assert!(parse(r#"[{"Other": 1}]"#).is_none());
        // Deeper than the JSON reader allows is refused, not a panic.
        let mut deep = r#"{"Node Type": "Result"}"#.to_owned();
        for _ in 0..200 {
            deep = format!(r#"{{"Node Type": "Result", "Plans": [{deep}]}}"#);
        }
        assert!(parse(&format!(r#"[{{"Plan": {deep}}}]"#)).is_none());
    }
}
