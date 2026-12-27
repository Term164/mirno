//! The scenario file in `tests/fixtures/agent`, embedded at build time.

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScenarioKind {
    SignupGain,
    SignupSeries,
    DisableTestAccounts,
    Relationships,
    SlowCount,
    FailingQuery,
    /// Has no prompt of its own. It answers any question for a chart of an attached tab.
    AttachedChart,
    /// Has no prompt of its own. It answers a wish to change rows of an attached tab.
    AttachedChange,
    /// Has no prompt of its own. It answers any question about a thing on screen.
    About,
}

#[derive(Debug, Deserialize)]
pub struct ScenarioEntry {
    pub id: ScenarioKind,
    pub prompts: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignupGainText {
    pub lead: String,
    pub query_title: String,
    pub query_note: String,
    pub chart_title: String,
    pub chart_measure: String,
    pub single: String,
    pub tie: String,
    pub no_gain: String,
    pub other: String,
    pub scope: String,
    pub empty: String,
    pub partial: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignupSeriesText {
    pub lead: String,
    pub query_title: String,
    pub query_note: String,
    pub chart_title: String,
    pub chart_measure: String,
    pub summary: String,
    pub totals: String,
    pub empty_weeks: String,
    pub scope: String,
    pub empty: String,
    pub partial: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisableText {
    pub lead: String,
    pub query_title: String,
    pub query_note: String,
    pub proposal_title: String,
    pub proposal_intent: String,
    pub found: String,
    pub expected: String,
    pub drafted: String,
    pub unchanged: String,
    pub none: String,
    pub partial: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RelationshipsText {
    pub table: String,
    pub answer: String,
    pub none: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SlowText {
    pub lead: String,
    pub query_title: String,
    pub query_note: String,
    pub answer: String,
    pub missing_table: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FailingText {
    pub table: String,
    pub lead: String,
    pub query_title: String,
    pub query_note: String,
    pub unexpected: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachedChartText {
    pub lead: String,
    pub sum_title: String,
    pub sum_note: String,
    pub count_title: String,
    pub count_measure: String,
    pub count_note: String,
    pub spread_title: String,
    pub spread_note: String,
    pub by_day: String,
    pub most: String,
    pub first: String,
    pub empty: String,
    pub nothing: String,
    pub no_query: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachedChangeText {
    pub query_title: String,
    pub query_note: String,
    pub title: String,
    pub intent: String,
    pub drafted: String,
    pub none: String,
    pub unknown: String,
    pub no_query: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AboutStatementText {
    pub lead: String,
    pub change: String,
    pub note: String,
    pub title: String,
    pub runs: String,
    pub not_found: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AboutPlanText {
    pub steps: String,
    pub whole: String,
    pub narrow: String,
    pub estimate: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AboutTableText {
    pub columns: String,
    pub key: String,
    pub points: String,
    pub alone: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AboutAreasText {
    pub answer: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AboutChangeText {
    pub updates: String,
    pub deletes: String,
    pub inserts: String,
    pub every_row: String,
    pub rows: String,
    pub no_preview: String,
    pub decide: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FallbackText {
    pub cannot: String,
    pub targets: String,
    pub tables: String,
    pub no_tables: String,
    pub suggest: String,
    pub example: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActionText {
    pub describe_accounts: String,
    pub describe_activity: String,
    pub run_query: String,
    pub show_result: String,
    pub show_relationships: String,
    pub suggest_area_names: String,
    pub propose_change: String,
    pub list_targets: String,
    pub search_schema: String,
    pub describe_table: String,
    pub explain_query: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Text {
    pub identity: String,
    pub signup_gain: SignupGainText,
    pub signup_series: SignupSeriesText,
    pub disable_test_accounts: DisableText,
    pub relationships: RelationshipsText,
    pub slow_count: SlowText,
    pub failing_query: FailingText,
    pub attached_chart: AttachedChartText,
    pub attached_change: AttachedChangeText,
    pub about_statement: AboutStatementText,
    pub about_plan: AboutPlanText,
    pub about_table: AboutTableText,
    pub about_change: AboutChangeText,
    pub about_areas: AboutAreasText,
    pub fallback: FallbackText,
    pub denied: String,
    pub failed: String,
    pub unreadable: String,
    pub actions: ActionText,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Raw {
    scenarios: Vec<ScenarioEntry>,
    weeks: u32,
    test_accounts: u32,
    text: Text,
}

#[derive(Debug)]
pub struct ScenarioData {
    pub text: Text,
    /// Number of complete weeks in the weekly series.
    pub weeks: u32,
    /// How many test accounts the "disable" scenario expects to find.
    pub test_accounts: u32,
    /// Prompt as written in the file, for suggestions.
    pub examples: Vec<String>,
    by_prompt: HashMap<String, ScenarioKind>,
}

impl ScenarioData {
    /// Parses a scenario file and rejects ambiguous or empty prompt lists.
    pub fn parse(json: &str) -> Result<Self, String> {
        let raw: Raw = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if raw.weeks == 0 {
            return Err("weeks must be at least one".to_owned());
        }
        let mut by_prompt = HashMap::new();
        let mut examples = Vec::new();
        for entry in &raw.scenarios {
            if entry.prompts.is_empty() {
                return Err(format!("scenario {:?} has no prompts", entry.id));
            }
            for prompt in &entry.prompts {
                let key = normalise(prompt);
                if key.is_empty() {
                    return Err(format!("scenario {:?} has an empty prompt", entry.id));
                }
                if let Some(other) = by_prompt.insert(key, entry.id)
                    && other != entry.id
                {
                    return Err(format!("prompt {prompt:?} belongs to two scenarios"));
                }
            }
            if let Some(first) = entry.prompts.first() {
                examples.push(first.clone());
            }
        }
        Ok(Self {
            text: raw.text,
            weeks: raw.weeks,
            test_accounts: raw.test_accounts,
            examples,
            by_prompt,
        })
    }

    #[must_use]
    pub fn select(&self, prompt: &str) -> Option<ScenarioKind> {
        self.by_prompt.get(&normalise(prompt)).copied()
    }
}

static DATA: LazyLock<ScenarioData> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "the file is compiled in and covered by a test"
    )]
    ScenarioData::parse(include_str!("scenarios.json")).expect("scenarios.json is valid")
});

#[must_use]
pub fn data() -> &'static ScenarioData {
    &DATA
}

/// Lowercase, letters and digits only, single spaces. Quotes, case and end punctuation do not matter.
#[must_use]
pub fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut gap = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.extend(ch.to_lowercase());
        } else if ch == '\'' || ch == '\u{2019}' {
            // Apostrophes join words: "don't" stays one word.
        } else {
            gap = true;
        }
    }
    out
}

/// Replaces `{name}` markers. Unknown markers stay visible so a test can catch them.
#[must_use]
pub fn fill(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (key, value) in vars {
        out = out.replace(&format!("{{{key}}}"), value);
    }
    out
}

/// "signup" or "signups".
#[must_use]
pub fn plural(count: i64, one: &str, many: &str) -> String {
    (if count.unsigned_abs() == 1 { one } else { many }).to_owned()
}

/// Joins names as "A", "A and B" or "A, B and C".
#[must_use]
pub fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    }
}

/// Groups digits with commas.
#[must_use]
pub fn grouped(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if value < 0 {
        format!("\u{2212}{out}")
    } else {
        out
    }
}
