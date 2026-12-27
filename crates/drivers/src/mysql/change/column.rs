//! What a column holds, as a text that the server reads back as the same value.
//!
//! The server writes every text and every mark, for the value a column holds and for the value it
//! would hold, in the same way. So the two are the same exactly when the values are.

use crate::{
    StoredValue,
    cells::{float_text, single_text},
    mysql::{
        declared::enum_members,
        rows::{opt_text, opt_uint, text},
    },
};
use mirno_contracts::ColumnType;
use mysql_async::{Row, Value};

/// The time zone of every session of this driver, at the end of the text of a `TIMESTAMP`. The
/// server takes such a value without it.
const UTC: &str = "+00";
/// The first and the last second that a `TIMESTAMP` can hold.
const TIMESTAMPS: (&str, &str) = ("1970-01-01 00:00:01", "2038-01-19 03:14:07.999999");
/// The years that a `YEAR` can hold, besides 0.
const YEARS: std::ops::RangeInclusive<i128> = 1901..=2155;

/// How much text a column takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Room {
    Characters(u64),
    Bytes(u64),
}

/// The types a change covers: single values that a person can read in full.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Integer {
        least: i128,
        most: i128,
        /// `TINYINT(1)` and `BIT(1)`, which are how MySQL spells a boolean.
        flag: bool,
    },
    Year,
    Decimal {
        precision: u64,
        scale: u64,
        unsigned: bool,
    },
    Float {
        single: bool,
        unsigned: bool,
    },
    Text {
        charset: String,
        room: Room,
        /// `CHAR`, which drops the blanks at the end.
        fixed: bool,
    },
    Enum {
        charset: String,
        members: Vec<String>,
    },
    Json,
    Date,
    Time(u64),
    DateTime(u64),
    Timestamp(u64),
}

/// Why a text is not a value that the column can be given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Misfit {
    /// Longer than a person is shown in full.
    TooLong,
    /// The column would refuse it or keep another value.
    NotTaken,
}

/// How the default of a column reads the clock of the session that adds a row. MySQL keeps such a
/// default in its own words, whichever name the table was made with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Clock {
    Now,
    Day,
    Hour,
    /// Somewhere inside a longer expression.
    Within,
}

impl Clock {
    const NOW: [&str; 3] = ["current_timestamp", "now", "sysdate"];

    fn of(default: &str) -> Option<Self> {
        let default = default.to_ascii_lowercase();
        // `now(3)` and `current_timestamp` alike.
        let name = default
            .trim_end_matches(')')
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end_matches('(');
        if Self::NOW.contains(&name) {
            return Some(Self::Now);
        }
        match name {
            "curdate" => Some(Self::Day),
            "curtime" => Some(Self::Hour),
            _ => [
                "current_timestamp",
                "now(",
                "sysdate(",
                "curdate(",
                "curtime(",
            ]
            .iter()
            .any(|word| default.contains(word))
            .then_some(Self::Within),
        }
    }
}

/// What gives a new row the value that its statement leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FilledInBy {
    /// The default of the column, when the server adds the row.
    Server,
    /// This SQL, because the session of this driver has another time zone than other programs. The
    /// preview then says the value.
    Stamp(String),
    /// Nothing that would be right. A person has to say it.
    Person,
}

/// The time of day where the server is, as other programs see it by default.
fn server_time(digits: u64) -> String {
    format!("CONVERT_TZ(UTC_TIMESTAMP({digits}), '+00:00', @@global.time_zone)")
}

/// One column as the information schema describes it.
pub(super) struct Column {
    pub name: String,
    /// Its type and its rules, in the server's own words.
    pub described: Vec<String>,
    pub nullable: bool,
    /// Whether the connected account may read it.
    pub readable: bool,
    pub generated: bool,
    /// `ON UPDATE CURRENT_TIMESTAMP`: the server sets it whenever another column changes.
    pub stamped: bool,
    /// Whether the server fills it in when a new row leaves it out.
    pub has_default: bool,
    /// `AUTO_INCREMENT`: the server gives the next number and says which.
    pub numbered: bool,
    /// Set when its default reads the clock.
    clock: Option<Clock>,
    data_type: String,
    /// `None` for a type that changes do not cover.
    kind: Option<Kind>,
}

/// The columns of [`Column::read`], in its order.
pub(super) const COLUMNS_SQL: &str = "SELECT COLUMN_NAME, DATA_TYPE, COLUMN_TYPE, IS_NULLABLE, \
     CHARACTER_SET_NAME, COLLATION_NAME, EXTRA, GENERATION_EXPRESSION, PRIVILEGES, \
     CHARACTER_MAXIMUM_LENGTH, NUMERIC_PRECISION, NUMERIC_SCALE, DATETIME_PRECISION, COLUMN_DEFAULT \
     FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
     ORDER BY ORDINAL_POSITION";

impl Column {
    /// A column that changes do not cover, for tests of what does not depend on its type.
    #[cfg(test)]
    pub(super) fn described_as(name: &str, described: &[&str]) -> Self {
        Self {
            name: name.to_owned(),
            described: described.iter().map(|part| (*part).to_owned()).collect(),
            nullable: true,
            readable: true,
            generated: false,
            stamped: false,
            has_default: false,
            numbered: false,
            clock: None,
            data_type: "varchar".to_owned(),
            kind: None,
        }
    }

    pub(super) fn read(row: &Row) -> Self {
        let data_type = text(row, 1).to_ascii_lowercase();
        let extra = text(row, 6).to_ascii_lowercase();
        let default = opt_text(row, 13);
        let numbered = extra.contains("auto_increment");
        Self {
            name: text(row, 0),
            described: (2..=7).map(|at| text(row, at)).collect(),
            nullable: text(row, 3) == "YES",
            readable: text(row, 8).split(',').any(|right| right == "select"),
            generated: !text(row, 7).is_empty(),
            stamped: extra.contains("on update"),
            clock: default
                .as_deref()
                .filter(|_| extra.contains("default_generated"))
                .and_then(Clock::of),
            has_default: default.is_some() || numbered,
            numbered,
            kind: Kind::of(&data_type, row),
            data_type,
        }
    }

    pub(super) fn is_covered(&self) -> bool {
        self.kind.is_some()
    }

    /// Whether a value names one row for certain, so that a condition on it finds that row again.
    pub(super) fn can_be_key(&self) -> bool {
        matches!(
            self.kind,
            Some(
                Kind::Integer { .. }
                    | Kind::Decimal { .. }
                    | Kind::Text { .. }
                    | Kind::Enum { .. }
                    | Kind::Date
                    | Kind::DateTime(_)
                    | Kind::Timestamp(_)
            )
        ) && self.data_type != "bit"
    }

    /// `None` when the column has no default. A `DATETIME`, a `DATE` and a `TIME` have no time zone,
    /// so a default that reads the clock depends on the session that adds the row.
    pub(super) fn filled_in_by(&self) -> Option<FilledInBy> {
        if !self.has_default {
            return None;
        }
        let Some(clock) = self.clock else {
            return Some(FilledInBy::Server);
        };
        let digits = match (clock, &self.kind) {
            (Clock::Now, Some(Kind::Timestamp(_))) => return Some(FilledInBy::Server),
            (Clock::Now, Some(Kind::DateTime(digits) | Kind::Time(digits)))
            | (Clock::Hour, Some(Kind::Time(digits))) => *digits,
            (Clock::Now | Clock::Day, Some(Kind::Date)) | (Clock::Day, Some(Kind::DateTime(_))) => {
                0
            }
            _ => return Some(FilledInBy::Person),
        };
        let time = server_time(digits);
        Some(FilledInBy::Stamp(match clock {
            Clock::Day => format!("DATE({time})"),
            Clock::Hour => format!("TIME({time})"),
            Clock::Now | Clock::Within => time,
        }))
    }

    /// What `ON UPDATE CURRENT_TIMESTAMP` would set the column to.
    pub(super) fn stamp(&self) -> String {
        match self.kind {
            Some(Kind::DateTime(digits)) => server_time(digits),
            Some(Kind::Timestamp(digits)) => format!("CURRENT_TIMESTAMP({digits})"),
            _ => "NULL".to_owned(),
        }
    }

    /// `value` as this column would hold it.
    pub(super) fn settled(&self, value: &str) -> String {
        match &self.kind {
            Some(kind) => kind.settled(value),
            None => value.to_owned(),
        }
    }

    /// The text of `held`, which is this column or a settled value.
    pub(super) fn text_of(&self, held: &str) -> String {
        match &self.kind {
            Some(Kind::Integer { .. } | Kind::Year) => {
                format!("CAST(CAST({held} AS DECIMAL(20,0)) AS CHAR)")
            }
            Some(Kind::Decimal {
                precision, scale, ..
            }) => format!("CAST(CAST({held} AS DECIMAL({precision},{scale})) AS CHAR)"),
            // As JSON the server writes every digit. As text it leaves some out.
            Some(Kind::Float { .. }) => format!("CAST(CAST({held} AS JSON) AS CHAR)"),
            Some(Kind::Text { .. } | Kind::Enum { .. }) => format!("CONVERT({held} USING utf8mb4)"),
            Some(
                Kind::Json | Kind::Date | Kind::Time(_) | Kind::DateTime(_) | Kind::Timestamp(_),
            ) => format!("CAST({held} AS CHAR)"),
            None => held.to_owned(),
        }
    }

    /// Stands for `held`: the SHA-256 of its text, or NULL. The server makes it, so the value
    /// itself is not sent.
    pub(super) fn mark_of(&self, held: &str) -> String {
        match &self.kind {
            // In the character set of the column, so that a long text is not converted first.
            Some(Kind::Text { .. } | Kind::Enum { .. }) => format!("SHA2({held}, 256)"),
            None if matches!(self.data_type.as_str(), "float" | "double") => {
                format!("SHA2(CAST(CAST({held} AS JSON) AS CHAR), 256)")
            }
            None => format!("SHA2({held}, 256)"),
            Some(_) => format!("SHA2({}, 256)", self.text_of(held)),
        }
    }

    /// Whether the text of `held` is read back as the same value. JSON can hold numbers whose text
    /// is read as another one.
    pub(super) fn comes_back(&self, held: &str) -> String {
        match self.kind {
            Some(Kind::Json) => {
                let shown = self.text_of(held);
                let again = self.text_of(&format!("CAST({shown} AS JSON)"));
                same_bytes(&shown, &again)
            }
            _ => "TRUE".to_owned(),
        }
    }

    /// Whether the column takes `value` whole. An assignment is refused where it does not, and the
    /// conversions here would quietly drop what does not fit.
    pub(super) fn takes(&self, value: &str) -> String {
        let settled = self.settled(value);
        let keeps = |charset: &str| {
            if charset == "utf8mb4" {
                "TRUE".to_owned()
            } else {
                same_bytes(
                    &format!("CONVERT({value} USING utf8mb4)"),
                    &format!("CONVERT(CONVERT({value} USING {charset}) USING utf8mb4)"),
                )
            }
        };
        match &self.kind {
            Some(Kind::Text { charset, room, .. }) => {
                let fits = match room {
                    Room::Characters(most) => format!("CHAR_LENGTH({settled}) <= {most}"),
                    Room::Bytes(most) => format!("LENGTH({settled}) <= {most}"),
                };
                format!("({} AND COALESCE({fits}, TRUE))", keeps(charset))
            }
            Some(Kind::Enum { charset, .. }) => keeps(charset),
            _ => self.comes_back(&settled),
        }
    }

    /// The value that a text of [`Self::text_of`] stands for.
    pub(super) fn value(
        &self,
        text: Option<&str>,
        bytes_max: usize,
    ) -> Result<StoredValue, Misfit> {
        match (text, &self.kind) {
            (None, _) => Ok(StoredValue::Null),
            (Some(text), _) if text.len() > bytes_max => Err(Misfit::TooLong),
            (Some(text), Some(kind)) => kind.value(text).ok_or(Misfit::NotTaken),
            (Some(_), None) => Err(Misfit::NotTaken),
        }
    }
}

/// Compares two texts byte by byte, where `=` would follow a collation.
fn same_bytes(one: &str, other: &str) -> String {
    format!("(CAST({one} AS BINARY) <=> CAST({other} AS BINARY))")
}

impl Kind {
    fn of(data_type: &str, row: &Row) -> Option<Self> {
        let declared = text(row, 2);
        let unsigned = declared.contains(" unsigned");
        let digits = opt_uint(row, 12).unwrap_or(0);
        let integer = |bits: u32| {
            let (least, most) = if unsigned {
                (0, (1_i128 << bits) - 1)
            } else {
                (-(1_i128 << (bits - 1)), (1_i128 << (bits - 1)) - 1)
            };
            Kind::Integer {
                least,
                most,
                flag: declared.starts_with("tinyint(1)") && !unsigned,
            }
        };
        // The name goes into SQL text, so it must be one.
        let charset = opt_text(row, 4).filter(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        Some(match data_type {
            "tinyint" => integer(8),
            "smallint" => integer(16),
            "mediumint" => integer(24),
            "int" => integer(32),
            "bigint" => integer(64),
            "bit" => {
                let bits = u32::try_from(opt_uint(row, 10)?)
                    .ok()
                    .filter(|b| *b <= 64)?;
                Kind::Integer {
                    least: 0,
                    most: (1_i128 << bits) - 1,
                    flag: bits == 1,
                }
            }
            "year" => Kind::Year,
            "decimal" => Kind::Decimal {
                precision: opt_uint(row, 10)?,
                scale: opt_uint(row, 11)?,
                unsigned,
            },
            // One with a number of digits rounds in a way of its own.
            "float" | "double" if opt_uint(row, 11).is_none() => Kind::Float {
                single: data_type == "float",
                unsigned,
            },
            "char" | "varchar" => Kind::Text {
                charset: charset?,
                room: Room::Characters(opt_uint(row, 9)?),
                fixed: data_type == "char",
            },
            "tinytext" | "text" | "mediumtext" | "longtext" => Kind::Text {
                charset: charset?,
                room: Room::Bytes(opt_uint(row, 9)?),
                fixed: false,
            },
            "enum" => Kind::Enum {
                charset: charset?,
                members: enum_members(&declared)?,
            },
            "json" => Kind::Json,
            "date" => Kind::Date,
            "time" => Kind::Time(digits),
            "datetime" => Kind::DateTime(digits),
            "timestamp" => Kind::Timestamp(digits),
            _ => return None,
        })
    }

    fn settled(&self, value: &str) -> String {
        match self {
            Self::Integer { .. } | Self::Year => format!("CAST({value} AS DECIMAL(20,0))"),
            Self::Decimal {
                precision, scale, ..
            } => format!("CAST({value} AS DECIMAL({precision},{scale}))"),
            Self::Float { single: true, .. } => format!("CAST({value} AS FLOAT)"),
            Self::Float { single: false, .. } => format!("CAST({value} AS DOUBLE)"),
            Self::Text {
                charset,
                fixed: true,
                ..
            } => format!("RTRIM(CONVERT({value} USING {charset}))"),
            Self::Text { charset, .. } | Self::Enum { charset, .. } => {
                format!("CONVERT({value} USING {charset})")
            }
            Self::Json => format!("CAST({value} AS JSON)"),
            Self::Date => format!("CAST({value} AS DATE)"),
            Self::Time(digits) => format!("CAST({value} AS TIME({digits}))"),
            Self::DateTime(digits) | Self::Timestamp(digits) => {
                format!("CAST({value} AS DATETIME({digits}))")
            }
        }
    }

    /// `None` for what a column of this kind cannot be given.
    fn value(&self, text: &str) -> Option<StoredValue> {
        let typed = |kind, text: &str| {
            Some(StoredValue::Typed {
                kind,
                text: text.to_owned(),
            })
        };
        match self {
            Self::Integer { least, most, flag } => {
                let number: i128 = text.parse().ok()?;
                match number {
                    0 | 1 if *flag => typed(ColumnType::Bool, if number == 1 { "t" } else { "f" }),
                    _ if (*least..=*most).contains(&number) => typed(ColumnType::Int, text),
                    _ => None,
                }
            }
            Self::Year => {
                let year: i128 = text.parse().ok()?;
                (year == 0 || YEARS.contains(&year))
                    .then(|| typed(ColumnType::Int, text))
                    .flatten()
            }
            Self::Decimal { unsigned, .. } => (!unsigned || !text.starts_with('-'))
                .then(|| typed(ColumnType::Decimal, text))
                .flatten(),
            Self::Float { single, unsigned } => {
                let number: f64 = text.parse().ok()?;
                if *unsigned && number < 0.0 {
                    return None;
                }
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "the server widened a single, so nothing is cut"
                )]
                let shown = if *single {
                    single_text(number as f32)
                } else {
                    float_text(number)
                };
                typed(ColumnType::Float, &shown)
            }
            Self::Text { .. } => typed(ColumnType::Text, text),
            Self::Enum { members, .. } => members
                .iter()
                .any(|member| member == text)
                .then(|| typed(ColumnType::Text, text))
                .flatten(),
            Self::Json => typed(ColumnType::Json, text),
            Self::Date => is_a_day(text)
                .then(|| typed(ColumnType::Date, text))
                .flatten(),
            Self::Time(_) => typed(ColumnType::Time, text),
            Self::DateTime(_) => is_a_day(text)
                .then(|| typed(ColumnType::Timestamp, text))
                .flatten(),
            Self::Timestamp(_) => (TIMESTAMPS.0..=TIMESTAMPS.1)
                .contains(&text)
                .then(|| typed(ColumnType::Timestamp, &format!("{text}{UTC}")))
                .flatten(),
        }
    }
}

/// Old servers kept dates such as `2026-00-00`. This session is not allowed to write one.
fn is_a_day(text: &str) -> bool {
    text.get(..10)
        .is_some_and(|day| !day.starts_with("0000") && !day.contains("-00"))
}

/// As the server takes it.
pub(super) fn bound(value: &StoredValue) -> Value {
    let (kind, text) = match value {
        StoredValue::Null => return Value::NULL,
        StoredValue::Integer(v) => return Value::Int(*v),
        StoredValue::Real(bits) => return Value::Double(f64::from_bits(*bits)),
        StoredValue::Text(text) => (ColumnType::Text, text),
        StoredValue::Typed { kind, text } => (*kind, text),
    };
    let plain = |text: &str| Value::Bytes(text.as_bytes().to_vec());
    match kind {
        ColumnType::Bool => Value::Int(i64::from(text == "t")),
        // As numbers, because the server compares a number with a text as two doubles.
        ColumnType::Int => match (text.parse::<i64>(), text.parse::<u64>()) {
            (Ok(v), _) => Value::Int(v),
            (_, Ok(v)) => Value::UInt(v),
            _ => plain(text),
        },
        ColumnType::Float => text.parse().map_or_else(|_| plain(text), Value::Double),
        ColumnType::Timestamp => plain(text.strip_suffix(UTC).unwrap_or(text)),
        _ => plain(text),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    fn shown(kind: &Kind, text: &str) -> Option<(ColumnType, String)> {
        kind.value(text).map(|value| match value {
            StoredValue::Typed { kind, text } => (kind, text),
            other => panic!("{other:?}"),
        })
    }

    #[test]
    fn what_a_column_cannot_hold_is_no_value() {
        let tiny = Kind::Integer {
            least: -128,
            most: 127,
            flag: true,
        };
        assert_eq!(shown(&tiny, "1"), Some((ColumnType::Bool, "t".into())));
        assert_eq!(shown(&tiny, "2"), Some((ColumnType::Int, "2".into())));
        assert_eq!(shown(&tiny, "128"), None);
        assert_eq!(shown(&Kind::Year, "26"), None);
        assert!(shown(&Kind::Year, "2026").is_some() && shown(&Kind::Year, "0").is_some());
        for day in ["0000-00-00", "2026-00-10", "2026-10-00", "0000-01-01"] {
            assert_eq!(shown(&Kind::Date, day), None, "{day}");
            assert_eq!(shown(&Kind::DateTime(0), &format!("{day} 00:00:00")), None);
        }
        assert!(shown(&Kind::DateTime(0), "2026-10-10 00:00:00").is_some());
        for time in [
            "1970-01-01 00:00:00",
            "2038-01-19 03:14:08",
            "0000-00-00 00:00:00",
        ] {
            assert_eq!(shown(&Kind::Timestamp(0), time), None, "{time}");
        }
        let unsigned = Kind::Float {
            single: false,
            unsigned: true,
        };
        assert_eq!(shown(&unsigned, "-1.0"), None);
    }

    /// The server writes a default in its own words, whatever the table was made with.
    #[test]
    fn a_default_that_reads_the_clock_is_known_by_its_words() {
        for (default, clock) in [
            ("CURRENT_TIMESTAMP", Clock::Now),
            ("CURRENT_TIMESTAMP(3)", Clock::Now),
            ("now()", Clock::Now),
            ("now(6)", Clock::Now),
            ("sysdate()", Clock::Now),
            ("curdate()", Clock::Day),
            ("curtime()", Clock::Hour),
            ("curtime(2)", Clock::Hour),
            ("(now() + interval 1 day)", Clock::Within),
            ("date_format(curdate(),_utf8mb4\\'%Y\\')", Clock::Within),
        ] {
            assert_eq!(Clock::of(default), Some(clock), "{default}");
        }
        for default in ["uuid()", "(1 + 2)", "utc_timestamp()", "unix_timestamp()"] {
            assert_eq!(Clock::of(default), None, "{default}");
        }
    }

    #[test]
    fn a_default_from_the_clock_is_that_of_the_server_and_not_of_this_session() {
        let column = |kind, clock| Column {
            has_default: true,
            clock: Some(clock),
            kind: Some(kind),
            ..Column::described_as("c", &[])
        };
        let local = "CONVERT_TZ(UTC_TIMESTAMP(0), '+00:00', @@global.time_zone)";
        for (kind, clock, sql) in [
            (Kind::DateTime(0), Clock::Now, local.to_owned()),
            (Kind::DateTime(3), Clock::Now, local.replace("(0)", "(3)")),
            (Kind::Date, Clock::Day, format!("DATE({local})")),
            (Kind::Date, Clock::Now, local.to_owned()),
            (Kind::DateTime(0), Clock::Day, format!("DATE({local})")),
            (Kind::Time(0), Clock::Hour, format!("TIME({local})")),
        ] {
            let filled = column(kind, clock).filled_in_by();
            assert_eq!(filled, Some(FilledInBy::Stamp(sql)));
        }
        // It has a time zone, so the session does not matter.
        assert_eq!(
            column(Kind::Timestamp(0), Clock::Now).filled_in_by(),
            Some(FilledInBy::Server)
        );
        for (kind, clock) in [
            (Kind::DateTime(0), Clock::Within),
            (Kind::Timestamp(0), Clock::Day),
            (Kind::Year, Clock::Now),
        ] {
            assert_eq!(column(kind, clock).filled_in_by(), Some(FilledInBy::Person));
        }
    }

    #[test]
    fn a_single_is_shown_as_short_as_a_result_shows_it() {
        let single = Kind::Float {
            single: true,
            unsigned: false,
        };
        let value = shown(&single, "0.10000000149011612");
        assert_eq!(value, Some((ColumnType::Float, "0.1".into())));
    }

    #[test]
    fn values_are_bound_as_the_server_takes_them() {
        let typed = |kind, text: &str| {
            bound(&StoredValue::Typed {
                kind,
                text: text.to_owned(),
            })
        };
        assert_eq!(typed(ColumnType::Bool, "t"), Value::Int(1));
        assert_eq!(
            typed(ColumnType::Int, "18446744073709551615"),
            Value::UInt(u64::MAX)
        );
        assert_eq!(typed(ColumnType::Int, "-5"), Value::Int(-5));
        assert_eq!(
            typed(ColumnType::Timestamp, "2026-12-23 09:00:00+00"),
            Value::Bytes(b"2026-12-23 09:00:00".to_vec())
        );
        assert_eq!(bound(&StoredValue::Null), Value::NULL);
    }
}
