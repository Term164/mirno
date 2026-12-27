//! A chart of the tab the person attached. The columns come from the tab, and the ones the question
//! names go first.

use super::super::data::{data, fill, grouped, normalise};
use super::super::read;
use super::super::sql::{self, Statement};
use super::super::turn::{Halt, Turn};
use super::{column, dialect, result_of, run_read, show};
use crate::{Attached, AttachedQuery, Prompt};
use mirno_contracts::{ChartSpec, ChartType, ColumnType, ResultColumn};

const QUERY: &str = "The query for the chart";

/// Whether the question is about a chart of a tab that came with it.
pub(in super::super) fn fits(prompt: &Prompt) -> bool {
    !prompt.attached.is_empty() && names(&normalise(&prompt.text), "chart")
}

fn names(question: &str, name: &str) -> bool {
    let name = normalise(name);
    !name.is_empty() && format!(" {question} ").contains(&format!(" {name} "))
}

/// What to draw. Each one reads as much of the tab's data as the database holds.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Picture<'a> {
    /// Adds a number up for each value of another column.
    Sum {
        measure: &'a ResultColumn,
        by: &'a ResultColumn,
    },
    /// Counts the rows for each value of a column.
    Count { by: &'a ResultColumn },
    /// How the values of a number spread.
    Spread { measure: &'a ResultColumn },
}

fn is_time(column: &ResultColumn) -> bool {
    matches!(column.column_type, ColumnType::Date | ColumnType::Timestamp)
}

fn is_label(column: &ResultColumn) -> bool {
    matches!(column.column_type, ColumnType::Text | ColumnType::Bool)
}

fn is_number(column: &ResultColumn) -> bool {
    matches!(
        column.column_type,
        ColumnType::Int | ColumnType::Decimal | ColumnType::Float
    )
}

/// A number that only names a row says nothing when it is added up.
fn is_identifier(column: &ResultColumn) -> bool {
    let name = column.name.to_lowercase();
    ["id", "key", "code", "uuid"]
        .iter()
        .any(|end| name == *end || name.ends_with(&format!("_{end}")))
}

/// Picks from the columns the question names, or from all of them when it names none.
fn picture<'a>(columns: &'a [ResultColumn], question: &str) -> Option<Picture<'a>> {
    let named: Vec<&ResultColumn> = columns
        .iter()
        .filter(|c| names(question, &c.name))
        .collect();
    let from: Vec<&ResultColumn> = if named.is_empty() {
        columns.iter().filter(|c| !is_identifier(c)).collect()
    } else {
        named
    };
    let first = |fits: fn(&ResultColumn) -> bool| from.iter().copied().find(|c| fits(c));
    // SQLite gives a computed column no type. The last of them is the figure and the first names it.
    let untyped: Vec<&ResultColumn> = from
        .iter()
        .copied()
        .filter(|c| c.column_type == ColumnType::Unknown)
        .collect();
    let by = first(is_time)
        .or_else(|| first(is_label))
        .or_else(|| untyped.first().copied());
    let measure = first(is_number).or_else(|| {
        untyped
            .last()
            .copied()
            .filter(|last| by.is_some_and(|by| by.id != last.id))
    });
    match (measure, by) {
        (Some(measure), Some(by)) => Some(Picture::Sum { measure, by }),
        (Some(measure), None) => Some(Picture::Spread { measure }),
        (None, Some(by)) => Some(Picture::Count { by }),
        (None, None) => None,
    }
}

pub(super) async fn run(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.attached_chart;
    let Some(query) = turn
        .attached
        .iter()
        .find_map(|tab: &Attached| tab.query.as_ref())
    else {
        return turn.say_all(std::slice::from_ref(&text.no_query)).await;
    };
    let Some(picture) = picture(&query.columns, &normalise(turn.question)) else {
        return turn.say_all(std::slice::from_ref(&text.nothing)).await;
    };
    turn.say(&text.lead).await?;

    let most = mirno_contracts::defaults().charts.categories_max;
    let words = Words::of(picture, most);
    let statement = statement(turn, query, picture, most);
    let out = run_read(turn, statement, &words.title, &words.note).await?;
    let result = result_of(&out, QUERY)?;
    if result.rows.is_empty() {
        return turn.say_all(std::slice::from_ref(&text.empty)).await;
    }
    let id = |name: &str| column(&result, name, QUERY).map(|c| c.id.clone());
    let chart = ChartSpec {
        chart: match picture {
            Picture::Spread { .. } => ChartType::Histogram,
            Picture::Sum { by, .. } | Picture::Count { by } if is_time(by) => ChartType::Line,
            Picture::Sum { .. } | Picture::Count { .. } => ChartType::Bar,
        },
        x_column_id: match picture {
            Picture::Spread { .. } => None,
            Picture::Sum { .. } | Picture::Count { .. } => Some(id(sql::CHART_LABEL)?),
        },
        y_column_id: id(sql::CHART_VALUE)?,
        series_column_id: None,
        title: words.title,
        measure: words.measure,
    };
    show(turn, result.result_id.clone(), chart).await?;

    let first = result.rows.first().and_then(|row| {
        let label = read::text(result.cell(row, sql::CHART_LABEL)?)?;
        let value = read::integer(result.cell(row, sql::CHART_VALUE)?)?;
        Some(fill(
            &text.first,
            &[("label", label), ("value", &grouped(value))],
        ))
    });
    let mut paragraphs = vec![words.note];
    if !matches!(picture, Picture::Sum { by, .. } | Picture::Count { by } if is_time(by)) {
        paragraphs.extend(first);
    }
    turn.say_all(&paragraphs).await
}

fn statement(
    turn: &Turn<'_>,
    query: &AttachedQuery,
    picture: Picture<'_>,
    most: usize,
) -> Statement {
    let dialect = dialect(turn);
    match picture {
        Picture::Sum { measure, by } => sql::chart_groups(
            dialect,
            query,
            &by.name,
            is_time(by),
            Some(&measure.name),
            most,
        ),
        Picture::Count { by } => {
            sql::chart_groups(dialect, query, &by.name, is_time(by), None, most)
        }
        Picture::Spread { measure } => sql::chart_values(dialect, query, &measure.name),
    }
}

/// What the chart is called and what it says about itself.
struct Words {
    title: String,
    measure: String,
    note: String,
}

impl Words {
    fn of(picture: Picture<'_>, most: usize) -> Self {
        let text = &data().text.attached_chart;
        let (title, measure, note, by) = match picture {
            Picture::Sum { measure, by } => (
                fill(
                    &text.sum_title,
                    &[("measure", &measure.name), ("by", &by.name)],
                ),
                measure.name.clone(),
                fill(
                    &text.sum_note,
                    &[("measure", &measure.name), ("by", &by.name)],
                ),
                Some(by),
            ),
            Picture::Count { by } => (
                fill(&text.count_title, &[("by", &by.name)]),
                text.count_measure.clone(),
                fill(&text.count_note, &[("by", &by.name)]),
                Some(by),
            ),
            Picture::Spread { measure } => (
                fill(&text.spread_title, &[("measure", &measure.name)]),
                measure.name.clone(),
                fill(&text.spread_note, &[("measure", &measure.name)]),
                None,
            ),
        };
        let limit = match by {
            Some(by) if is_time(by) => text.by_day.clone(),
            Some(_) => fill(&text.most, &[("most", &most.to_string())]),
            None => String::new(),
        };
        Self {
            title,
            measure,
            note: format!("{note} {limit}").trim_end().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, column_type: ColumnType) -> ResultColumn {
        ResultColumn {
            id: format!("c_{name}"),
            name: name.to_owned(),
            column_type,
            database_type: String::new(),
        }
    }

    fn pick(columns: &[ResultColumn], question: &str) -> String {
        match picture(columns, &normalise(question)) {
            Some(Picture::Sum { measure, by }) => format!("sum {} by {}", measure.name, by.name),
            Some(Picture::Count { by }) => format!("count by {}", by.name),
            Some(Picture::Spread { measure }) => format!("spread {}", measure.name),
            None => "nothing".to_owned(),
        }
    }

    #[test]
    fn the_columns_the_question_names_go_first() {
        let columns = [
            col("id", ColumnType::Int),
            col("country", ColumnType::Text),
            col("amount", ColumnType::Decimal),
            col("created_at", ColumnType::Timestamp),
        ];
        assert_eq!(pick(&columns, "Pick a chart"), "sum amount by created_at");
        assert_eq!(
            pick(&columns, "Chart amount by country"),
            "sum amount by country"
        );
        assert_eq!(pick(&columns, "Chart rows by country"), "count by country");
        assert_eq!(
            pick(&columns, "Chart rows by created_at"),
            "count by created_at"
        );
        assert_eq!(pick(&columns, "Chart how amount spreads"), "spread amount");
        assert_eq!(pick(&columns[..1], "Pick a chart"), "nothing");
    }

    #[test]
    fn computed_columns_without_a_type_are_read_by_their_place() {
        let columns = [
            col("country", ColumnType::Unknown),
            col("signups", ColumnType::Unknown),
        ];
        assert_eq!(pick(&columns, "Pick a chart"), "sum signups by country");
        assert_eq!(pick(&columns[..1], "Pick a chart"), "count by country");
    }
}
