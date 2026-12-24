//! Signups for each week and country.

use super::super::data::{SignupSeriesText, data, fill, grouped, join_names};
use super::super::read::{self, ResultData};
use super::super::sql;
use super::super::turn::{Halt, Turn};
use super::dates::{midnight, range_text, short, this_monday};
use super::{accounts, column, dialect, partial, result_of, run_read, show, unreadable};
use chrono::{Days, NaiveDate};
use mirno_contracts::{ChartSpec, ChartType};
use std::collections::BTreeMap;

const QUERY: &str = "The weekly query";

struct Week {
    start: NaiveDate,
    country: String,
    signups: i64,
}

fn weeks_of(result: &ResultData<'_>) -> Option<Vec<Week>> {
    result
        .rows
        .iter()
        .map(|row| {
            let start = read::date_text(result.cell(row, "week_start")?)?;
            Some(Week {
                start: NaiveDate::parse_from_str(start, "%Y-%m-%d").ok()?,
                country: read::text(result.cell(row, "country")?)?.to_owned(),
                signups: read::integer(result.cell(row, "signups")?)?,
            })
        })
        .collect()
}

pub(super) async fn run(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.signup_series;
    let weeks = data().weeks;
    turn.say(&fill(&text.lead, &[("weeks", &weeks.to_string())]))
        .await?;
    let accounts = accounts(turn).await?;

    let end = this_monday(turn);
    let first = end - Days::new(7 * u64::from(weeks));
    let last_day = end - Days::new(1);
    let range = range_text(first, last_day);

    let statement = sql::weekly_signups(
        dialect(turn),
        accounts.shape,
        &accounts.name,
        midnight(first),
        midnight(end),
    );
    let out = run_read(turn, statement, &text.query_title, &text.query_note).await?;
    let result = result_of(&out, QUERY)?;
    let chart = ChartSpec {
        chart: ChartType::Line,
        x_column_id: Some(column(&result, "week_start", QUERY)?.id.clone()),
        y_column_id: column(&result, "signups", QUERY)?.id.clone(),
        series_column_id: Some(column(&result, "country", QUERY)?.id.clone()),
        title: text.chart_title.clone(),
        measure: fill(&text.chart_measure, &[("range", &range)]),
    };
    let rows = weeks_of(&result).ok_or_else(|| unreadable(QUERY))?;
    let scope = fill(&text.scope, &[("end", &short(last_day))]);
    if rows.is_empty() {
        return turn.say_all(&[text.empty.clone(), scope]).await;
    }
    show(turn, result.result_id.clone(), chart).await?;

    let mut paragraphs = vec![fill(&text.summary, &[("range", &range)])];
    if result.complete() {
        paragraphs.push(totals(text, &rows));
        paragraphs.extend(empty_weeks(text, &rows));
    } else {
        paragraphs.push(partial(&text.partial, &result));
    }
    paragraphs.push(scope);
    turn.say_all(&paragraphs).await
}

/// Every country with its sum, the largest first.
fn totals(text: &SignupSeriesText, rows: &[Week]) -> String {
    let mut sums: BTreeMap<&str, i64> = BTreeMap::new();
    for row in rows {
        *sums.entry(&row.country).or_default() += row.signups;
    }
    let mut sums: Vec<(&str, i64)> = sums.into_iter().collect();
    // A stable sort, so countries with the same sum stay in the order of their names.
    sums.sort_by_key(|(_, sum)| std::cmp::Reverse(*sum));
    let totals: Vec<String> = sums
        .iter()
        .map(|(country, sum)| format!("{country} {}", grouped(*sum)))
        .collect();
    fill(&text.totals, &[("totals", &totals.join(", "))])
}

/// Names the weeks without a single signup, if there are any.
fn empty_weeks(text: &SignupSeriesText, rows: &[Week]) -> Option<String> {
    let mut sums: BTreeMap<NaiveDate, i64> = BTreeMap::new();
    for row in rows {
        *sums.entry(row.start).or_default() += row.signups;
    }
    let empty: Vec<String> = sums
        .into_iter()
        .filter(|(_, sum)| *sum == 0)
        .map(|(week, _)| short(week))
        .collect();
    let (weeks, pronoun) = match empty.as_slice() {
        [] => return None,
        [week] => (format!("week of {week}"), "It is"),
        weeks => (format!("weeks of {}", join_names(weeks)), "They are"),
    };
    Some(fill(
        &text.empty_weeks,
        &[("weeks", &weeks), ("pronoun", pronoun)],
    ))
}
