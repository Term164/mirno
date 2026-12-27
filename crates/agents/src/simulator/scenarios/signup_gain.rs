//! Which country gained the most signups last week.

use super::super::data::{SignupGainText, data, fill, grouped, join_names, plural};
use super::super::read::{self, ResultData};
use super::super::sql;
use super::super::turn::{Halt, Turn};
use super::dates::{midnight, range_text, this_monday};
use super::{accounts, column, dialect, partial, result_of, run_read, show, unreadable};
use chrono::Days;
use mirno_contracts::{ChartSpec, ChartType};

const QUERY: &str = "The signup query";

struct CountryChange {
    country: String,
    before: i64,
    after: i64,
    change: i64,
}

fn country_changes(result: &ResultData<'_>) -> Option<Vec<CountryChange>> {
    result
        .rows
        .iter()
        .map(|row| {
            Some(CountryChange {
                country: read::text(result.cell(row, "country")?)?.to_owned(),
                before: read::integer(result.cell(row, "previous_week")?)?,
                after: read::integer(result.cell(row, "last_week")?)?,
                change: read::integer(result.cell(row, "absolute_change")?)?,
            })
        })
        .collect()
}

pub(super) async fn run(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.signup_gain;
    turn.say(&text.lead).await?;
    let accounts = accounts(turn).await?;

    let this_week = this_monday(turn);
    let last_start = this_week - Days::new(7);
    let previous_start = last_start - Days::new(7);
    let previous = range_text(previous_start, last_start - Days::new(1));
    let last = range_text(last_start, this_week - Days::new(1));
    let weeks = [("previous", previous.as_str()), ("last", last.as_str())];

    let statement = sql::signup_change(
        dialect(turn),
        accounts.shape,
        &accounts.name,
        midnight(previous_start),
        midnight(last_start),
        midnight(this_week),
    );
    let out = run_read(turn, statement, &text.query_title, &text.query_note).await?;
    let result = result_of(&out, QUERY)?;
    let mut rows = country_changes(&result).ok_or_else(|| unreadable(QUERY))?;
    let chart = ChartSpec {
        chart: ChartType::Bar,
        x_column_id: Some(column(&result, "country", QUERY)?.id.clone()),
        y_column_id: column(&result, "absolute_change", QUERY)?.id.clone(),
        series_column_id: None,
        title: text.chart_title.clone(),
        measure: fill(&text.chart_measure, &weeks),
    };
    let scope = fill(&text.scope, &weeks);
    if rows.is_empty() {
        return turn.say_all(&[text.empty.clone(), scope]).await;
    }
    show(turn, result.result_id.clone(), chart).await?;

    rows.sort_by(|a, b| {
        b.change
            .cmp(&a.change)
            .then_with(|| a.country.cmp(&b.country))
    });
    let mut paragraphs = findings(text, &rows);
    if !result.complete() {
        paragraphs.push(partial(&text.partial, &result));
    }
    paragraphs.push(scope);
    turn.say_all(&paragraphs).await
}

/// Who gained the most, then the others. `ordered` has the largest gain first.
fn findings(text: &SignupGainText, ordered: &[CountryChange]) -> Vec<String> {
    let top = ordered.first().map_or(0, |r| r.change);
    let leaders = ordered.iter().take_while(|r| r.change == top).count();
    let (first, others) = if top <= 0 {
        (text.no_gain.clone(), ordered)
    } else if let ([leader], rest) = ordered.split_at(leaders) {
        let single = fill(
            &text.single,
            &[
                ("country", &leader.country),
                ("change", &grouped(leader.change)),
                ("noun", &plural(leader.change, "signup", "signups")),
                ("before", &grouped(leader.before)),
                ("after", &grouped(leader.after)),
            ],
        );
        (single, rest)
    } else {
        let names: Vec<String> = ordered[..leaders]
            .iter()
            .map(|r| r.country.clone())
            .collect();
        let tie = fill(
            &text.tie,
            &[
                ("countries", &join_names(&names)),
                ("change", &grouped(top)),
                ("noun", &plural(top, "signup", "signups")),
            ],
        );
        (tie, ordered)
    };
    let others: Vec<String> = others
        .iter()
        .map(|r| {
            fill(
                &text.other,
                &[
                    ("country", &r.country),
                    ("before", &grouped(r.before)),
                    ("after", &grouped(r.after)),
                ],
            )
        })
        .collect();
    let mut paragraphs = vec![first];
    if !others.is_empty() {
        paragraphs.push(others.join(" "));
    }
    paragraphs
}
