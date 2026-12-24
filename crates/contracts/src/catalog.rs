use crate::{Target, contract};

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
    /// `virtual` covers relations backed by a module, whose real sources cannot be traced.
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum RelationKind { Table, View, Virtual }
}

contract! {
    #[derive(Eq)]
    pub struct CatalogTable {
        pub schema: String,
        pub name: String,
        pub kind: RelationKind,
        pub columns: Vec<CatalogColumn>,
        pub indexes: Vec<CatalogIndex>,
        pub foreign_keys: Vec<CatalogForeignKey>,
        pub triggers: Vec<String>,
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
    #[derive(Eq)]
    pub struct Catalog {
        pub target: Target,
        pub indexed_at: String,
        pub tables: Vec<CatalogTable>,
    }
}
