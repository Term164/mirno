//! The kept rows of a result as text. Every value is written digit for digit, as the database
//! gave it.

use super::{starts_like_formula, starts_with_sign};
use crate::results::KeptPage;
use mirno_contracts::{Cell, ExportFormat, ResultColumn};
use serde::de::IgnoredAny;
use std::{borrow::Cow, collections::HashSet};

/// Says to a spreadsheet that the file is UTF-8. Without it some read it in an older encoding.
const BYTE_ORDER_MARK: &str = "\u{FEFF}";

/// Where a spreadsheet can start a new cell, besides at the comma. Which one it uses depends on the
/// language of the computer. Then the quotes around a value do not hold it together. A comma does
/// need its quotes, and they do hold where the comma is the one in use.
const OTHER_SEPARATORS: [char; 5] = [';', '|', '\t', '\r', '\n'];

pub(super) struct Rendered {
    pub content: Vec<u8>,
    pub rows: u32,
    /// Values that are not in the file as they are in the database.
    pub not_whole: u32,
}

/// What a cell is in a file, and whether that is all of it.
struct Value<'a> {
    text: Cow<'a, str>,
    whole: bool,
}

fn value<'a>(cell: &'a Cell, full: Option<&'a String>) -> Value<'a> {
    let whole = |text: &'a str| Value {
        text: Cow::Borrowed(text),
        whole: true,
    };
    let instead = |text: String| Value {
        text: Cow::Owned(text),
        whole: false,
    };
    match cell {
        Cell::Null => whole(""),
        Cell::Bool { v } => whole(if *v { "true" } else { "false" }),
        Cell::Text { v, truncated, .. } => match full {
            Some(full) => whole(full),
            None => Value {
                text: Cow::Borrowed(v),
                whole: !truncated,
            },
        },
        Cell::Int { v }
        | Cell::Decimal { v }
        | Cell::Float { v }
        | Cell::Json { v }
        | Cell::Date { v }
        | Cell::Time { v }
        | Cell::Timestamp { v, .. }
        | Cell::Uuid { v } => whole(v),
        Cell::Bytes { size } => instead(format!("[binary {size} bytes]")),
        Cell::Unsupported { type_name } => instead(format!("[unsupported {type_name}]")),
    }
}

pub(super) fn render(
    format: ExportFormat,
    columns: &[ResultColumn],
    pages: &[KeptPage],
) -> Rendered {
    match format {
        ExportFormat::Csv => csv(columns, pages, false),
        ExportFormat::SpreadsheetCsv => csv(columns, pages, true),
        ExportFormat::Json => json(columns, pages),
    }
}

/// Goes through every cell in order and counts what is not whole.
fn each_row<'a>(
    pages: &'a [KeptPage],
    mut row: impl FnMut(Vec<(&'a Cell, Cow<'a, str>)>),
) -> (u32, u32) {
    let (mut rows, mut not_whole) = (0, 0);
    for page in pages {
        for (r, cells) in page.rows.iter().enumerate() {
            let values = cells
                .iter()
                .enumerate()
                .map(|(c, cell)| {
                    let Value { text, whole } = value(cell, page.long.get(&(r, c)));
                    not_whole += u32::from(!whole);
                    (cell, text)
                })
                .collect();
            row(values);
            rows += 1;
        }
    }
    (rows, not_whole)
}

fn in_quotes(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// Puts an apostrophe before everything in a text that a spreadsheet could run as a formula: at
/// its start, and wherever the text could be split into another cell.
fn without_formulas(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 1);
    if starts_like_formula(text) {
        out.push('\'');
    }
    for (at, part) in text.split_inclusive(OTHER_SEPARATORS).enumerate() {
        // The quotes that such a cell would start with are taken off when it is read.
        if at > 0 && starts_with_sign(part, |c| c == '"') {
            out.push('\'');
        }
        out.push_str(part);
    }
    out
}

fn quoted(text: &str) -> Cow<'_, str> {
    if text.contains(['"', ',', '\r', '\n']) || text.starts_with(' ') || text.ends_with(' ') {
        Cow::Owned(in_quotes(text))
    } else {
        Cow::Borrowed(text)
    }
}

/// One line for each row, after a line with the names. An empty text is two quotes and NULL is
/// nothing, so the two stay apart. For a spreadsheet every text has quotes, so that none is split
/// by a program that takes more than one separator.
fn csv(columns: &[ResultColumn], pages: &[KeptPage], for_spreadsheet: bool) -> Rendered {
    // Numbers and dates are never touched: only a text could be meant as something else.
    let safe = |text: &str| {
        if for_spreadsheet {
            in_quotes(&without_formulas(text))
        } else {
            quoted(text).into_owned()
        }
    };
    let mut out = String::from(if for_spreadsheet { BYTE_ORDER_MARK } else { "" });
    let mut line = |fields: Vec<String>| {
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    };
    line(columns.iter().map(|column| safe(&column.name)).collect());
    let (rows, not_whole) = each_row(pages, |cells| {
        line(
            cells
                .into_iter()
                .map(|(cell, text)| match cell {
                    Cell::Text { .. } if text.is_empty() => "\"\"".to_owned(),
                    Cell::Text { .. } | Cell::Json { .. } => safe(&text),
                    _ => quoted(&text).into_owned(),
                })
                .collect(),
        );
    });
    Rendered {
        content: out.into_bytes(),
        rows,
        not_whole,
    }
}

/// The names of the columns as keys. A name that was there before gets a number, so no value is
/// lost to another one.
fn keys(columns: &[ResultColumn]) -> Vec<String> {
    let names: HashSet<&str> = columns.iter().map(|column| column.name.as_str()).collect();
    let mut taken: HashSet<String> = HashSet::new();
    columns
        .iter()
        .map(|column| {
            let mut key = column.name.clone();
            let mut number = 2;
            while taken.contains(&key) || (key != column.name && names.contains(key.as_str())) {
                key = format!("{}_{number}", column.name);
                number += 1;
            }
            taken.insert(key.clone());
            json_text(&key)
        })
        .collect()
}

fn json_text(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// A number keeps every digit it has. What JSON has no number for, such as `NaN`, is a text.
fn json_value(cell: &Cell, text: &str) -> String {
    match cell {
        Cell::Null => "null".to_owned(),
        Cell::Bool { .. } => text.to_owned(),
        Cell::Int { .. } | Cell::Decimal { .. } | Cell::Float { .. } | Cell::Json { .. }
            if serde_json::from_str::<IgnoredAny>(text).is_ok() =>
        {
            text.to_owned()
        }
        _ => json_text(text),
    }
}

/// A list with one object for each row, each on a line of its own.
fn json(columns: &[ResultColumn], pages: &[KeptPage]) -> Rendered {
    let keys = keys(columns);
    let mut out = String::from("[");
    let mut between = "\n";
    let (rows, not_whole) = each_row(pages, |cells| {
        let fields: Vec<String> = keys
            .iter()
            .zip(cells)
            .map(|(key, (cell, text))| format!("{key}: {}", json_value(cell, &text)))
            .collect();
        out.push_str(between);
        out.push_str("  {");
        out.push_str(&fields.join(", "));
        out.push('}');
        between = ",\n";
    });
    out.push_str("\n]\n");
    Rendered {
        content: out.into_bytes(),
        rows,
        not_whole,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests")]
mod tests {
    use super::*;
    use mirno_contracts::ColumnType;
    use std::{collections::HashMap, sync::Arc};

    fn columns(names: &[&str]) -> Vec<ResultColumn> {
        names
            .iter()
            .enumerate()
            .map(|(at, name)| ResultColumn {
                id: format!("c{at}"),
                name: (*name).into(),
                column_type: ColumnType::Text,
                database_type: "TEXT".into(),
            })
            .collect()
    }

    fn page(rows: Vec<Vec<Cell>>, long: &[((usize, usize), &str)]) -> KeptPage {
        let long: HashMap<_, _> = long.iter().map(|(at, v)| (*at, (*v).to_owned())).collect();
        KeptPage {
            rows: Arc::new(rows),
            long: Arc::new(long),
        }
    }

    fn cut(v: &str) -> Cell {
        Cell::Text {
            v: v.into(),
            truncated: true,
            bytes: 99,
        }
    }

    fn text(format: ExportFormat, names: &[&str], pages: &[KeptPage]) -> (String, u32, u32) {
        let rendered = render(format, &columns(names), pages);
        let content = String::from_utf8(rendered.content).expect("utf-8");
        (content, rendered.rows, rendered.not_whole)
    }

    #[test]
    fn a_csv_file_keeps_null_and_empty_apart_and_quotes_what_it_must() {
        let pages = [
            page(vec![vec![Cell::Null, Cell::text("")]], &[]),
            page(
                vec![
                    vec![Cell::int(9_007_199_254_740_993), Cell::text("a \"b\", c")],
                    vec![Cell::int(-3), Cell::text("two\nlines")],
                    vec![Cell::int(1), Cell::text("=1+1")],
                ],
                &[],
            ),
        ];
        let (content, rows, not_whole) = text(ExportFormat::Csv, &["id", "a,b"], &pages);
        assert_eq!(
            content,
            "id,\"a,b\"\r\n,\"\"\r\n9007199254740993,\"a \"\"b\"\", c\"\r\n-3,\"two\nlines\"\r\n1,=1+1\r\n"
        );
        assert_eq!((rows, not_whole), (4, 0));
    }

    #[test]
    fn a_spreadsheet_runs_no_text_as_a_formula_and_still_gets_numbers() {
        let risky = ["=1+1", "@home", " +1", "\u{200B}-1", "\u{FF1D}1", "\tx"];
        let mut rows: Vec<Vec<Cell>> = risky.iter().map(|v| vec![Cell::text(*v)]).collect();
        rows.push(vec![Cell::int(-3)]);
        rows.push(vec![Cell::text("a-b")]);
        let (content, ..) = text(ExportFormat::SpreadsheetCsv, &["=name"], &[page(rows, &[])]);
        assert_eq!(
            content,
            "\u{FEFF}\"'=name\"\r\n\"'=1+1\"\r\n\"'@home\"\r\n\"' +1\"\r\n\"'\u{200B}-1\"\r\n\"'\u{FF1D}1\"\r\n\"'\tx\"\r\n-3\r\n\"a-b\"\r\n"
        );
    }

    #[test]
    fn a_spreadsheet_with_another_separator_finds_no_formula_inside_a_text() {
        for (given, written) in [
            ("x;=1+1", "x;'=1+1"),
            ("a,b;=1+1", "a,b;'=1+1"),
            ("x|@y", "x|'@y"),
            ("x\t =1", "x\t' =1"),
            ("x\r\n=1;-2", "x\r\n'=1;'-2"),
            ("x;\"=1\"", "x;'\"\"=1\"\""),
            ("=1;=2", "'=1;'=2"),
            // Nothing here can start a cell with a sign.
            ("a, -b; c=1", "a, -b; c=1"),
        ] {
            let pages = [page(vec![vec![Cell::int(1), Cell::text(given)]], &[])];
            let (content, ..) = text(ExportFormat::SpreadsheetCsv, &["id", "t;=n"], &pages);
            assert_eq!(
                content,
                format!("\u{FEFF}\"id\",\"t;'=n\"\r\n1,\"{written}\"\r\n")
            );
            let (exact, ..) = text(ExportFormat::Csv, &["id", "t"], &pages);
            assert!(!exact.contains('\''), "the exact file changes nothing");
        }
    }

    #[test]
    fn a_long_value_is_written_whole_when_it_is_kept_and_counted_when_not() {
        let rows = vec![
            vec![cut("beg"), Cell::Bytes { size: 4 }],
            vec![
                cut("beg"),
                Cell::Unsupported {
                    type_name: "point".into(),
                },
            ],
        ];
        let pages = [page(rows, &[((0, 0), "beginning")])];
        let (content, _, not_whole) = text(ExportFormat::Csv, &["a", "b"], &pages);
        assert_eq!(
            content,
            "a,b\r\nbeginning,[binary 4 bytes]\r\nbeg,[unsupported point]\r\n"
        );
        assert_eq!(not_whole, 3);
    }

    #[test]
    fn a_json_file_keeps_digits_types_and_every_column() {
        let rows = vec![
            vec![
                Cell::int(9_007_199_254_740_993),
                Cell::Decimal {
                    v: "1.10000000000000000001".into(),
                },
                Cell::Float { v: "NaN".into() },
                Cell::Json {
                    v: "{\"a\":[1]}".into(),
                },
            ],
            vec![
                Cell::Null,
                Cell::Bool { v: true },
                Cell::text("say \"hi\"\n"),
                Cell::text("null"),
            ],
        ];
        let (content, rows, _) = text(
            ExportFormat::Json,
            &["n", "n", "n_2", "x"],
            &[page(rows, &[])],
        );
        assert_eq!(
            content,
            "[\n  {\"n\": 9007199254740993, \"n_3\": 1.10000000000000000001, \"n_2\": \"NaN\", \"x\": {\"a\":[1]}},\n  \
             {\"n\": null, \"n_3\": true, \"n_2\": \"say \\\"hi\\\"\\n\", \"x\": \"null\"}\n]\n"
        );
        assert_eq!(rows, 2);
        assert!(serde_json::from_str::<serde_json::Value>(&content).is_ok());
    }

    #[test]
    fn a_result_without_rows_is_a_file_with_its_names() {
        assert_eq!(text(ExportFormat::Csv, &["a"], &[]).0, "a\r\n");
        assert_eq!(text(ExportFormat::Json, &["a"], &[]).0, "[\n]\n");
    }
}
