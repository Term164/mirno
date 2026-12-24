//! What a live agent is told: standing instructions, and one message with the question.

use crate::{Prompt, Speaker};
use mirno_contracts::defaults;
use std::fmt::{Debug, Write};

const INSTRUCTIONS: &str = include_str!("instructions.md");

/// The name of a contract value as it is written in messages.
fn word(value: impl serde::Serialize + Debug) -> String {
    serde_json::to_value(&value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{value:?}"))
}

/// A name from a person, on one line.
fn on_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn instructions(prompt: &Prompt) -> String {
    let connection = &prompt.connection;
    let charts = &defaults().charts;
    let values = [
        ("product", defaults().product.name.clone()),
        ("connectionId", connection.id.to_string()),
        ("environment", word(connection.environment)),
        ("dialect", word(connection.dialect)),
        ("permission", word(connection.permission)),
        ("now", prompt.now.format("%A %Y-%m-%d %H:%M").to_string()),
        ("categories", charts.categories_max.to_string()),
        ("barSeries", charts.bar_series_max.to_string()),
        ("stackSeries", charts.stack_series_max.to_string()),
        ("lineSeries", charts.line_series_max.to_string()),
        ("scatterPoints", charts.scatter_points_max.to_string()),
        // Last, so that a name cannot stand for one of the others.
        ("connection", on_one_line(&connection.name)),
    ];
    values
        .iter()
        .fold(INSTRUCTIONS.to_owned(), |text, (name, value)| {
            text.replace(&format!("{{{{{name}}}}}"), value)
        })
}

/// One JSON object on one line. An answer can repeat text from a database, and in this form it
/// can neither end the block it stands in nor look like the words of the person.
fn one_line(speaker: &str, text: &str) -> String {
    serde_json::json!({ speaker: text })
        .to_string()
        .replace("</", "<\\/")
}

/// The question, after what was said before and what the person attached.
pub(super) fn message(prompt: &Prompt) -> String {
    let mut text = String::new();
    if !prompt.history.is_empty() {
        text.push_str("<earlier_in_this_conversation>\n");
        for said in &prompt.history {
            let speaker = match said.by {
                Speaker::Person => "person",
                Speaker::Agent => "you",
                Speaker::Summary => "summary",
            };
            let _ = writeln!(text, "{}", one_line(speaker, said.text.trim()));
        }
        text.push_str("</earlier_in_this_conversation>\n\n");
    }
    if !prompt.attached.is_empty() {
        text.push_str("<attached>\n");
        for tab in &prompt.attached {
            let _ = writeln!(text, "- {}", tab.line);
        }
        text.push_str("</attached>\n\n");
    }
    if let Some(about) = &prompt.about {
        let _ = write!(text, "<about>\n{}\n</about>\n\n", about.line);
    }
    text.push_str(&prompt.text);
    text
}
