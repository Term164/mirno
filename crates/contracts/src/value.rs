use crate::contract;

contract! {
    /// A database value that survives JSON without losing meaning.
    ///
    /// Integers and decimals travel as strings because JavaScript numbers cannot hold
    /// 64-bit integers or arbitrary precision.
    #[derive(Eq)]
    #[serde(tag = "t", rename_all = "camelCase", deny_unknown_fields)]
    pub enum Cell {
        Null,
        Bool { v: bool },
        Int { v: String },
        Decimal { v: String },
        /// Shortest round-trip text, including `NaN`, `Infinity` and `-Infinity`.
        Float { v: String },
        /// `bytes` is the full size when `truncated` is set.
        Text { v: String, #[serde(default)] truncated: bool, #[ts(type = "number")] bytes: u64 },
        Json { v: String },
        Date { v: String },
        Time { v: String },
        /// `zoned` is false for wall-clock values that carry no offset.
        Timestamp { v: String, zoned: bool },
        Uuid { v: String },
        Bytes { #[ts(type = "number")] size: u64 },
        Unsupported { #[serde(rename = "type")] type_name: String },
    }
}

impl Cell {
    #[must_use]
    pub fn text(value: impl Into<String>) -> Self {
        let v = value.into();
        let bytes = v.len() as u64;
        Self::Text {
            v,
            truncated: false,
            bytes,
        }
    }
    #[must_use]
    pub fn int(value: i64) -> Self {
        Self::Int {
            v: value.to_string(),
        }
    }
    /// The text of a value that has one, as far as it is held.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Null | Self::Bool { .. } | Self::Bytes { .. } | Self::Unsupported { .. } => None,
            Self::Int { v }
            | Self::Decimal { v }
            | Self::Float { v }
            | Self::Text { v, .. }
            | Self::Json { v }
            | Self::Date { v }
            | Self::Time { v }
            | Self::Timestamp { v, .. }
            | Self::Uuid { v } => Some(v),
        }
    }
    /// Approximate memory held by the value, used for byte budgets.
    #[must_use]
    pub fn weight(&self) -> usize {
        16 + match self {
            Self::Unsupported { type_name } => type_name.len(),
            other => other.as_text().map_or(0, str::len),
        }
    }
}

contract! {
    #[derive(Eq, Copy, Hash, Default)]
    #[serde(rename_all = "camelCase")]
    pub enum ColumnType { Bool, Int, Decimal, Float, Text, Json, Date, Time, Timestamp, Uuid, Bytes, #[default] Unknown }
}

contract! {
    /// Result columns carry a stable `id` because names may repeat.
    #[derive(Eq)]
    pub struct ResultColumn {
        pub id: String,
        pub name: String,
        #[serde(rename = "type")]
        pub column_type: ColumnType,
        pub database_type: String,
    }
}

contract! {
    /// A positional binding. `value: null` means it still has to be filled in; SQL NULL is `{t: "null"}`.
    #[derive(Eq)]
    pub struct QueryParam {
        pub label: String,
        #[serde(rename = "type")]
        pub param_type: ColumnType,
        pub value: Option<Cell>,
    }
}
