//! The scripted flows. Each one calls tools through the host and reports what came back.

use super::data::{ScenarioKind, data, fill, grouped, join_names, plural};
use super::read::{self, ResultData};
use super::sql::{self, AccountsShape, Statement};
use super::turn::{Halt, Turn, classify};
use chrono::{Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime};
use mirno_contracts::{
    CatalogTable, ChartSpec, ChartType, Dialect, ErrorCode, ResultId, ToolCall, ToolOutput,
};

pub async fn run(turn: &mut Turn<'_>, kind: Option<ScenarioKind>) -> Result<(), Halt> {
    match kind {
        Some(ScenarioKind::SignupGain) => signup_gain(turn).await,
        Some(ScenarioKind::SignupSeries) => signup_series(turn).await,
        Some(ScenarioKind::DisableTestAccounts) => disable_test_accounts(turn).await,
        Some(ScenarioKind::SlowCount) => slow_count(turn).await,
        Some(ScenarioKind::FailingQuery) => failing_query(turn).await,
        None => fallback(turn).await,
    }
}

// ---- shared steps -------------------------------------------------------------------------

struct Accounts {
    name: String,
    shape: AccountsShape,
}

fn dialect(turn: &Turn<'_>) -> Dialect {
    turn.connection.dialect
}

async fn describe(turn: &mut Turn<'_>, action: &str, table: &str) -> Result<CatalogTable, Halt> {
    let connection_id = turn.connection.id.clone();
    let out = turn
        .call(
            action,
            ToolCall::DescribeTable {
                connection_id,
                schema: None,
                table: table.to_owned(),
            },
        )
        .await?;
    read::tables(&out)
        .and_then(|tables| read::find_table(tables, table))
        .cloned()
        .ok_or_else(|| Halt::Unreadable {
            what: format!("The {table} table definition"),
        })
}

async fn accounts(turn: &mut Turn<'_>) -> Result<Accounts, Halt> {
    let action = &data().text.actions.describe_accounts;
    let table = describe(turn, action, "accounts").await?;
    if !read::has_columns(
        &table,
        &[
            "id",
            "country",
            "created_at",
            "deleted_at",
            "is_test",
            "status",
        ],
    ) {
        return Err(Halt::Unreadable {
            what: "The accounts table definition".to_owned(),
        });
    }
    let created = read::column_type(&table, "created_at").unwrap_or_default();
    let is_test = read::column_type(&table, "is_test").unwrap_or_default();
    Ok(Accounts {
        name: sql::qualified(dialect(turn), &table.schema, &table.name),
        shape: AccountsShape {
            created_at_zoned: created.contains("timestamptz") || created.contains("with time zone"),
            is_test_boolean: is_test.contains("bool"),
        },
    })
}

async fn run_read(
    turn: &mut Turn<'_>,
    statement: Statement,
    title: &str,
    note: &str,
) -> Result<ToolOutput, Halt> {
    let connection_id = turn.connection.id.clone();
    let action = &data().text.actions.run_query;
    turn.call(
        action,
        ToolCall::RunReadQuery {
            connection_id,
            sql: statement.sql,
            params: statement.params,
            title: title.to_owned(),
            note: Some(note.to_owned()),
        },
    )
    .await
}

async fn show(turn: &mut Turn<'_>, result_id: ResultId, chart: ChartSpec) -> Result<(), Halt> {
    let action = &data().text.actions.show_result;
    turn.call(
        action,
        ToolCall::ShowResult {
            result_id,
            chart: Some(chart),
        },
    )
    .await
    .map(|_| ())
}

fn unreadable(what: &str) -> Halt {
    Halt::Unreadable {
        what: what.to_owned(),
    }
}

// ---- dates --------------------------------------------------------------------------------

/// Monday of the week that contains the prompt time, in UTC.
fn this_monday(turn: &Turn<'_>) -> NaiveDate {
    let today = turn.now.date_naive();
    today - Days::new(u64::from(today.weekday().num_days_from_monday()))
}

fn midnight(day: NaiveDate) -> NaiveDateTime {
    day.and_time(NaiveTime::MIN)
}

fn short(day: NaiveDate) -> String {
    day.format("%-d %b").to_string()
}

/// "14–20 Dec 2026", "28 Dec – 3 Jan 2027" or a range across years.
fn range_text(first: NaiveDate, last: NaiveDate) -> String {
    if first.year() == last.year() && first.month() == last.month() {
        format!("{}\u{2013}{}", first.day(), last.format("%-d %b %Y"))
    } else if first.year() == last.year() {
        format!("{} \u{2013} {}", short(first), last.format("%-d %b %Y"))
    } else {
        format!(
            "{} \u{2013} {}",
            first.format("%-d %b %Y"),
            last.format("%-d %b %Y")
        )
    }
}

// ---- signup change ------------------------------------------------------------------------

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

async fn signup_gain(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.signup_gain;
    turn.say(&text.lead).await?;
    let accounts = accounts(turn).await?;

    let last_start = this_monday(turn) - Days::new(7);
    let previous_start = last_start - Days::new(7);
    let this_week = this_monday(turn);
    let previous = range_text(previous_start, last_start - Days::new(1));
    let last = range_text(last_start, this_week - Days::new(1));

    let statement = sql::signup_change(
        dialect(turn),
        accounts.shape,
        &accounts.name,
        midnight(previous_start),
        midnight(last_start),
        midnight(this_week),
    );
    let out = run_read(turn, statement, &text.query_title, &text.query_note).await?;
    let result = read::result(&out).ok_or_else(|| unreadable("The signup query"))?;
    let rows = country_changes(&result).ok_or_else(|| unreadable("The signup query"))?;
    let (_, country_col) = result
        .column("country")
        .ok_or_else(|| unreadable("The signup query"))?;
    let (_, change_col) = result
        .column("absolute_change")
        .ok_or_else(|| unreadable("The signup query"))?;
    let complete = result.complete();
    let (read_rows, total_rows) = (result.rows.len(), result.summary.rows);
    let scope = fill(&text.scope, &[("previous", &previous), ("last", &last)]);

    if rows.is_empty() {
        return turn.say_all(&[text.empty.clone(), scope]).await;
    }

    let chart = ChartSpec {
        chart: ChartType::Bar,
        x_column_id: country_col.id.clone(),
        y_column_id: change_col.id.clone(),
        series_column_id: None,
        title: text.chart_title.clone(),
        measure: fill(
            &text.chart_measure,
            &[("previous", &previous), ("last", &last)],
        ),
    };
    let result_id = result.result_id.clone();
    show(turn, result_id, chart).await?;

    let mut ordered: Vec<&CountryChange> = rows.iter().collect();
    ordered.sort_by(|a, b| {
        b.change
            .cmp(&a.change)
            .then_with(|| a.country.cmp(&b.country))
    });
    let top = ordered.first().map_or(0, |r| r.change);
    let leaders: Vec<&CountryChange> = ordered
        .iter()
        .copied()
        .filter(|r| r.change == top)
        .collect();

    let mut paragraphs = Vec::new();
    let mut listed: Vec<&CountryChange> = ordered.clone();
    if top <= 0 {
        paragraphs.push(text.no_gain.clone());
    } else if let [leader] = leaders.as_slice() {
        paragraphs.push(fill(
            &text.single,
            &[
                ("country", &leader.country),
                ("change", &grouped(leader.change)),
                ("noun", &plural(leader.change, "signup", "signups")),
                ("before", &grouped(leader.before)),
                ("after", &grouped(leader.after)),
            ],
        ));
        listed.retain(|r| r.country != leader.country);
    } else {
        let names: Vec<String> = leaders.iter().map(|r| r.country.clone()).collect();
        paragraphs.push(fill(
            &text.tie,
            &[
                ("countries", &join_names(&names)),
                ("change", &grouped(top)),
                ("noun", &plural(top, "signup", "signups")),
            ],
        ));
    }
    let others: Vec<String> = listed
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
    if !others.is_empty() {
        paragraphs.push(others.join(" "));
    }
    if !complete {
        paragraphs.push(fill(
            &text.partial,
            &[
                ("read", &grouped(read_rows as i64)),
                ("total", &grouped(i64::from(total_rows))),
            ],
        ));
    }
    paragraphs.push(scope);
    turn.say_all(&paragraphs).await
}

// ---- weekly series ------------------------------------------------------------------------

async fn signup_series(turn: &mut Turn<'_>) -> Result<(), Halt> {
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
    let result = read::result(&out).ok_or_else(|| unreadable("The weekly query"))?;
    let (_, week_col) = result
        .column("week_start")
        .ok_or_else(|| unreadable("The weekly query"))?;
    let (_, signups_col) = result
        .column("signups")
        .ok_or_else(|| unreadable("The weekly query"))?;
    let (_, country_col) = result
        .column("country")
        .ok_or_else(|| unreadable("The weekly query"))?;
    let rows: Vec<(NaiveDate, String, i64)> = result
        .rows
        .iter()
        .map(|row| {
            let week = read::date_text(result.cell(row, "week_start")?)?;
            Some((
                NaiveDate::parse_from_str(week, "%Y-%m-%d").ok()?,
                read::text(result.cell(row, "country")?)?.to_owned(),
                read::integer(result.cell(row, "signups")?)?,
            ))
        })
        .collect::<Option<_>>()
        .ok_or_else(|| unreadable("The weekly query"))?;
    let complete = result.complete();
    let (read_rows, total_rows) = (result.rows.len(), result.summary.rows);
    let scope = fill(&text.scope, &[("end", &short(last_day))]);

    if rows.is_empty() {
        return turn.say_all(&[text.empty.clone(), scope]).await;
    }

    let chart = ChartSpec {
        chart: ChartType::Line,
        x_column_id: week_col.id.clone(),
        y_column_id: signups_col.id.clone(),
        series_column_id: Some(country_col.id.clone()),
        title: text.chart_title.clone(),
        measure: fill(&text.chart_measure, &[("range", &range)]),
    };
    let result_id = result.result_id.clone();
    show(turn, result_id, chart).await?;

    let mut paragraphs = vec![fill(&text.summary, &[("range", &range)])];
    if complete {
        let mut by_week: Vec<(NaiveDate, i64)> = Vec::new();
        let mut by_country: Vec<(String, i64)> = Vec::new();
        for (week, country, signups) in &rows {
            match by_week.iter_mut().find(|(w, _)| w == week) {
                Some((_, sum)) => *sum += signups,
                None => by_week.push((*week, *signups)),
            }
            match by_country.iter_mut().find(|(c, _)| c == country) {
                Some((_, sum)) => *sum += signups,
                None => by_country.push((country.clone(), *signups)),
            }
        }
        by_country.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let totals: Vec<String> = by_country
            .iter()
            .map(|(country, sum)| format!("{country} {}", grouped(*sum)))
            .collect();
        paragraphs.push(fill(&text.totals, &[("totals", &totals.join(", "))]));
        by_week.sort_by_key(|(week, _)| *week);
        let empty: Vec<String> = by_week
            .iter()
            .filter(|(_, sum)| *sum == 0)
            .map(|(week, _)| short(*week))
            .collect();
        if !empty.is_empty() {
            let label = if empty.len() == 1 {
                format!("week of {}", empty[0])
            } else {
                format!("weeks of {}", join_names(&empty))
            };
            let pronoun = if empty.len() == 1 {
                "It is"
            } else {
                "They are"
            };
            paragraphs.push(fill(
                &text.empty_weeks,
                &[("weeks", &label), ("pronoun", pronoun)],
            ));
        }
    } else {
        paragraphs.push(fill(
            &text.partial,
            &[
                ("read", &grouped(read_rows as i64)),
                ("total", &grouped(i64::from(total_rows))),
            ],
        ));
    }
    paragraphs.push(scope);
    turn.say_all(&paragraphs).await
}

// ---- disable test accounts ----------------------------------------------------------------

async fn disable_test_accounts(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.disable_test_accounts;
    turn.say(&text.lead).await?;
    let accounts = accounts(turn).await?;

    let statement = sql::active_test_accounts(accounts.shape, &accounts.name);
    let out = run_read(turn, statement, &text.query_title, &text.query_note).await?;
    let result = read::result(&out).ok_or_else(|| unreadable("The test account query"))?;
    let mut ids: Vec<i64> = result
        .rows
        .iter()
        .map(|row| read::integer(result.cell(row, "id")?))
        .collect::<Option<_>>()
        .ok_or_else(|| unreadable("The test account query"))?;
    let complete = result.complete();
    let (read_rows, total_rows) = (result.rows.len(), result.summary.rows);

    if !complete {
        return turn
            .say_all(&[fill(
                &text.partial,
                &[
                    ("read", &grouped(read_rows as i64)),
                    ("total", &grouped(i64::from(total_rows))),
                ],
            )])
            .await;
    }
    if ids.is_empty() {
        return turn.say_all(std::slice::from_ref(&text.none)).await;
    }
    ids.sort_unstable();
    ids.dedup();

    let count = ids.len() as i64;
    let noun = plural(count, "account", "accounts");
    let id_list = join_names(&ids.iter().map(i64::to_string).collect::<Vec<_>>());
    let vars = [
        ("count", count.to_string()),
        ("noun", noun.clone()),
        ("ids", id_list.clone()),
    ];
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();

    let connection_id = turn.connection.id.clone();
    let action = &data().text.actions.propose_change;
    turn.call(
        action,
        ToolCall::ProposeChange {
            connection_id,
            title: fill(&text.proposal_title, &vars),
            intent: fill(&text.proposal_intent, &vars),
            sql: sql::disable_accounts(&accounts.name, &ids),
        },
    )
    .await?;

    let mut paragraphs = vec![fill(&text.found, &vars)];
    if ids.len() != data().test_accounts as usize {
        paragraphs.push(fill(&text.expected, &vars));
    }
    paragraphs.push(fill(&text.drafted, &vars));
    paragraphs.push(text.unchanged.clone());
    turn.say_all(&paragraphs).await
}

// ---- slow count and error -----------------------------------------------------------------

async fn slow_count(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.slow_count;
    turn.say(&text.lead).await?;

    let connection_id = turn.connection.id.clone();
    let action = &data().text.actions.describe_activity;
    let described = turn
        .try_call(ToolCall::DescribeTable {
            connection_id,
            schema: None,
            table: "activity_samples".to_owned(),
        })
        .await?;
    let table = match described {
        Ok(out) => read::tables(&out)
            .and_then(|tables| read::find_table(tables, "activity_samples"))
            .cloned()
            .ok_or_else(|| unreadable("The activity samples table definition"))?,
        Err(error) if error.code == ErrorCode::NotFound => {
            let target = turn.connection.name.clone();
            return turn
                .say_all(&[fill(&text.missing_table, &[("target", &target)])])
                .await;
        }
        Err(error) => return Err(classify(action, error)),
    };
    let key = table
        .columns
        .iter()
        .find(|c| c.primary_key_position == Some(1))
        .or_else(|| {
            table
                .columns
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case("id"))
        })
        .filter(|c| c.database_type.to_lowercase().contains("int"))
        .ok_or_else(|| unreadable("The activity samples key"))?;
    let name = sql::qualified(dialect(turn), &table.schema, &table.name);
    let statement = sql::slow_pair_count(&name, &sql::identifier(dialect(turn), &key.name));
    let out = run_read(turn, statement, &text.query_title, &text.query_note).await?;
    let result = read::result(&out).ok_or_else(|| unreadable("The count"))?;
    let count = result
        .rows
        .first()
        .and_then(|row| read::integer(result.cell(row, "matching_pairs")?))
        .ok_or_else(|| unreadable("The count"))?;
    turn.say_all(&[fill(&text.answer, &[("count", &grouped(count))])])
        .await
}

async fn failing_query(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.failing_query;
    turn.say(&text.lead).await?;
    let statement = sql::missing_table_read(&text.table);
    run_read(turn, statement, &text.query_title, &text.query_note).await?;
    turn.say_all(std::slice::from_ref(&text.unexpected)).await
}

// ---- fallback -----------------------------------------------------------------------------

async fn fallback(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text;
    let listed = turn
        .call(&text.actions.list_targets, ToolCall::ListTargets {})
        .await?;
    let target_names: Vec<String> = read::targets(&listed)
        .map(|t| t.iter().map(|t| t.name.clone()).collect())
        .unwrap_or_default();

    let connection_id = turn.connection.id.clone();
    let schema = turn
        .try_call(ToolCall::SearchSchema {
            connection_id,
            query: String::new(),
        })
        .await?;
    let table_names: Vec<String> = schema
        .ok()
        .and_then(|out| read::tables(&out).map(|t| t.iter().map(|t| t.name.clone()).collect()))
        .unwrap_or_default();

    let fb = &text.fallback;
    let mut paragraphs = vec![format!("{} {}", text.identity, fb.cannot)];
    if !target_names.is_empty() {
        let count = target_names.len() as i64;
        paragraphs.push(fill(
            &fb.targets,
            &[
                ("count", &count.to_string()),
                ("targetNoun", &plural(count, "target", "targets")),
                ("targets", &join_names(&target_names)),
            ],
        ));
    }
    let target = turn.connection.name.clone();
    if table_names.is_empty() {
        paragraphs.push(fill(&fb.no_tables, &[("target", &target)]));
    } else {
        let count = table_names.len() as i64;
        paragraphs.push(fill(
            &fb.tables,
            &[
                ("target", &target),
                ("count", &count.to_string()),
                ("tableNoun", &plural(count, "table", "tables")),
                ("tables", &join_names(&table_names)),
            ],
        ));
    }
    let examples: Vec<String> = data()
        .examples
        .iter()
        .map(|p| fill(&fb.example, &[("prompt", p)]))
        .collect();
    paragraphs.push(format!("{}\n{}", fb.suggest, examples.join("\n")));
    turn.say_all(&paragraphs).await
}
