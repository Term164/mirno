//! Which models Claude Code offers. It says so when a session begins, before any question, so
//! asking uses nothing of a plan.

use mirno_contracts::ProviderModel;
use serde::Deserialize;
use serde_json::json;

/// Between the name of a model and what it is good for.
const DIVIDER: &str = " · ";

/// Only what is needed. The answer also holds the account of the person.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    ControlResponse {
        response: Outer,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Outer {
    response: Inner,
}

#[derive(Deserialize)]
struct Inner {
    models: Vec<Model>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    value: String,
    display_name: String,
    /// The full name of the model that `value` stands for now.
    resolved_model: Option<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    supported_effort_levels: Vec<String>,
}

impl From<Model> for ProviderModel {
    /// The description often begins with the name and the version, which says more than the short
    /// name does.
    fn from(model: Model) -> Self {
        let (name, description) = match model.description.split_once(DIVIDER) {
            Some((name, description)) => (name.to_owned(), description.to_owned()),
            None => (model.display_name, model.description),
        };
        Self {
            id: model.value,
            name,
            description: Some(description).filter(|text| !text.is_empty()),
            efforts: model.supported_effort_levels,
        }
    }
}

/// The line that asks for them.
pub(super) fn question() -> String {
    json!({
        "type": "control_request",
        "request_id": "1",
        "request": { "subtype": "initialize" },
    })
    .to_string()
}

/// The models in what Claude Code printed, with its own choice first. It names that one a second
/// time, which is left out. Empty when there is no list.
pub(super) fn read(printed: &str) -> Vec<ProviderModel> {
    let listed = printed
        .lines()
        .find_map(|line| match serde_json::from_str(line) {
            Ok(Line::ControlResponse { response }) => Some(response.response.models),
            _ => None,
        });
    let mut models = listed.unwrap_or_default().into_iter();
    let Some(own) = models.next() else {
        return Vec::new();
    };
    let same = own.resolved_model.clone();
    let others = models.filter(|model| same.is_none() || model.resolved_model != same);
    std::iter::once(own)
        .chain(others)
        .map(ProviderModel::from)
        .collect()
}
