use crate::{ColumnType, Target, contract};

contract! {
    #[derive(Eq)]
    pub struct CatalogColumn {
        pub name: String,
        pub database_type: String,
        pub nullable: bool,
        /// One-based position in the primary key.
        pub primary_key_position: Option<u32>,
        pub generated: bool,
        /// Values are masked before leaving the service.
        pub restricted: bool,
        pub comment: Option<String>,
        /// The only values the column can hold, as a person would type them: the members of an enum,
        /// or the list of a CHECK. Empty when it takes others, or when they are not known.
        #[serde(default)]
        pub choices: Vec<String>,
        #[serde(default)]
        pub column_type: ColumnType,
        /// Whether the database fills the column in when a new row leaves it out: a default, or the
        /// next number of a key.
        #[serde(default)]
        pub has_default: bool,
    }
}

contract! {
    #[derive(Eq)]
    pub struct CatalogIndex { pub name: String, pub columns: Vec<String>, pub unique: bool }
}

contract! {
    #[derive(Eq)]
    pub struct CatalogForeignKey { pub columns: Vec<String>, pub referenced_table: String, pub referenced_columns: Vec<String> }
}

contract! {
    /// A condition that every row has to meet.
    #[derive(Eq)]
    pub struct CatalogCheck { pub name: Option<String>, pub condition: String }
}

contract! {
    /// Only the rows of a `table` are its own and can be changed. A materialized view, a foreign
    /// table and a `virtual` one, which a module provides, hide where their rows come from.
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum RelationKind { Table, View, MaterializedView, ForeignTable, Virtual }
}

contract! {
    #[derive(Eq)]
    pub struct CatalogTable {
        pub schema: String,
        pub name: String,
        pub kind: RelationKind,
        pub columns: Vec<CatalogColumn>,
        /// Also true when the database leaves the column out of `columns`, because the account has
        /// no right to it. Then only a statement that names its columns can be read.
        #[serde(default)]
        pub has_restricted_columns: bool,
        pub indexes: Vec<CatalogIndex>,
        pub foreign_keys: Vec<CatalogForeignKey>,
        pub triggers: Vec<String>,
        #[serde(default)]
        pub checks: Vec<CatalogCheck>,
        #[ts(type = "number | null")]
        pub approximate_rows: Option<u64>,
        /// Untrusted text from the database. Display as inert data only.
        pub comment: Option<String>,
    }
}

impl CatalogTable {
    /// The table as grants and statements name it.
    #[must_use]
    pub fn reference(&self) -> crate::TableRef {
        crate::TableRef {
            schema: self.schema.clone(),
            name: self.name.clone(),
        }
    }
}

contract! {
    /// What a person calls an area of the map. `table` is one of the tables in it.
    #[derive(Eq)]
    pub struct AreaName { pub table: crate::TableRef, pub name: String }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum RoutineKind { Function, Procedure, Aggregate }
}

contract! {
    #[derive(Eq)]
    pub struct CatalogRoutine {
        pub schema: String,
        pub name: String,
        pub kind: RoutineKind,
        /// As the database writes them. Two functions of one name differ only here.
        pub arguments: String,
        pub returns: Option<String>,
        pub language: Option<String>,
        /// Untrusted text from the database. Display as inert data only.
        pub comment: Option<String>,
    }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum TypeShape {
        /// `complete` is false when it has more members than are listed.
        Enum { values: Vec<String>, complete: bool },
        Domain { base: String },
    }
}

contract! {
    #[derive(Eq)]
    pub struct CatalogType { pub schema: String, pub name: String, pub shape: TypeShape }
}

contract! {
    #[derive(Eq)]
    pub struct CatalogSequence {
        pub schema: String,
        pub name: String,
        /// The column it numbers, as `table.column`.
        pub owner: Option<String>,
    }
}

contract! {
    /// What a database defines besides its tables.
    #[derive(Eq, Default)]
    pub struct DatabaseObjects {
        pub routines: Vec<CatalogRoutine>,
        pub types: Vec<CatalogType>,
        pub sequences: Vec<CatalogSequence>,
        /// Why something may be missing from these lists. A sentence for people.
        pub incomplete: Option<String>,
    }
}

contract! {
    #[derive(Eq)]
    pub struct Catalog {
        pub target: Target,
        pub indexed_at: String,
        pub tables: Vec<CatalogTable>,
        pub objects: DatabaseObjects,
    }
}

contract! {
    /// Something whose definition a person can read.
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum DefinedObject {
        View { schema: String, name: String },
        Routine { schema: String, name: String, routine: RoutineKind, arguments: String },
        Trigger { schema: String, table: String, name: String },
    }
}

contract! {
    #[derive(Eq)]
    pub struct ObjectDefinition {
        /// Untrusted text from the database. None when it did not give it to this account.
        pub sql: Option<String>,
        /// The rest was left out, because it is very long.
        pub truncated: bool,
    }
}
