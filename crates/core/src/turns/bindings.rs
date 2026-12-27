//! The parameters of a statement that goes along with a question. They are told to an agent like
//! the statement itself, so the same rules hold for them.

use crate::{restricted::RestrictedColumns, util::model_value};
use mirno_contracts::QueryParam;
use serde_json::{Value, json};

/// What an agent is told about them.
pub(super) fn told(params: &[QueryParam]) -> Vec<Value> {
    params
        .iter()
        .map(|p| json!({ "label": p.label, "value": p.value.as_ref().map(model_value) }))
        .collect()
}

/// How many characters a statement has together with its labels and values.
pub(super) fn length_with(sql: &str, params: &[QueryParam]) -> usize {
    let words = words(params).map(|word| word.chars().count());
    sql.chars().count() + words.sum::<usize>()
}

/// Whether a label or a value has the name of a restricted column in it.
pub(super) fn name_restricted(params: &[QueryParam], restricted: &RestrictedColumns) -> bool {
    words(params).any(|word| restricted.named_in(&word))
}

fn words(params: &[QueryParam]) -> impl Iterator<Item = String> {
    params.iter().flat_map(|p| {
        let value = p.value.as_ref().map(|cell| match model_value(cell) {
            Value::String(text) => text,
            other => other.to_string(),
        });
        std::iter::once(p.label.clone()).chain(value)
    })
}
