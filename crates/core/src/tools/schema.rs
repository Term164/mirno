//! Table definitions, reduced to what the grants of the caller show.

use super::{Done, plural};
use crate::{
    Service,
    access::Authorization,
    runtime::ConnRuntime,
    util::{quote, same_ignoring_case, untrusted},
};
use mirno_contracts::{
    Actor, Catalog, CatalogForeignKey, CatalogTable, ConnectionId, ErrorCode, GrantAction,
    RelationKind, ServiceError, TableRef, ToolOutput, ToolView,
};
use std::sync::Arc;

fn table_text(table: &CatalogTable) -> String {
    let list = |items: &[String]| {
        items
            .iter()
            .map(|i| quote(i))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut out = format!(
        "{}.{} ({})",
        quote(&table.schema),
        quote(&table.name),
        match table.kind {
            RelationKind::Table => "table",
            RelationKind::View => "view",
            RelationKind::MaterializedView => "materialized view",
            RelationKind::ForeignTable => "foreign table",
            RelationKind::Virtual => "virtual table",
        }
    );
    if let Some(rows) = table.approximate_rows {
        out.push_str(&format!(", about {rows} rows"));
    }
    out.push('\n');
    for column in &table.columns {
        out.push_str(&format!(
            "  {} {}",
            quote(&column.name),
            quote(&column.database_type)
        ));
        if let Some(position) = column.primary_key_position {
            out.push_str(&format!(" primary key {position}"));
        }
        if !column.nullable {
            out.push_str(" not null");
        }
        if column.restricted {
            out.push_str(" RESTRICTED: values cannot be read");
        }
        if let Some(comment) = &column.comment {
            out.push_str(&format!(" -- {}", quote(comment)));
        }
        out.push('\n');
    }
    for index in &table.indexes {
        out.push_str(&format!(
            "  index {}{} on ({})\n",
            quote(&index.name),
            if index.unique { " unique" } else { "" },
            list(&index.columns)
        ));
    }
    for fk in &table.foreign_keys {
        out.push_str(&format!(
            "  foreign key ({}) references {} ({})\n",
            list(&fk.columns),
            quote(&fk.referenced_table),
            list(&fk.referenced_columns)
        ));
    }
    if !table.triggers.is_empty() {
        out.push_str(&format!("  triggers: {}\n", list(&table.triggers)));
    }
    if let Some(comment) = &table.comment {
        out.push_str(&format!("  table comment: {}\n", quote(comment)));
    }
    out
}

/// The names of functions and procedures, without their arguments or code.
fn routines_text(catalog: &Catalog, needle: &str, most: usize) -> String {
    let mut names: Vec<String> = catalog
        .objects
        .routines
        .iter()
        .filter(|r| needle.is_empty() || r.name.to_lowercase().contains(needle))
        .map(|r| format!("{}.{}", quote(&r.schema), quote(&r.name)))
        .collect();
    // Functions that differ only in their arguments share a name.
    names.dedup();
    if names.is_empty() {
        return String::new();
    }
    let found = names.len();
    names.truncate(most);
    let more = if found > names.len() {
        format!(" (showing {} of {found})", names.len())
    } else {
        String::new()
    };
    format!(
        "\nFunctions and procedures of this database{more}. A read query cannot call them.\n{}",
        untrusted(&names.join("\n"))
    )
}

/// Whether a foreign key of `from` refers to this table. Definitions name a table in another schema
/// as `schema.table`.
pub(super) fn points_at(
    rt: &ConnRuntime,
    from: &CatalogTable,
    key: &CatalogForeignKey,
    to: &TableRef,
) -> bool {
    if rt.same_name(&to.schema, &from.schema) {
        rt.same_name(&to.name, &key.referenced_table)
    } else {
        rt.same_name(&format!("{}.{}", to.schema, to.name), &key.referenced_table)
    }
}

/// Applies what the grants allow to one table: denied columns disappear, and so do indexes and
/// foreign keys that would name a hidden column or a table outside the grants. A check is free
/// text that can name either, so none of them is shown.
pub(super) fn redact(
    rt: &ConnRuntime,
    table: &CatalogTable,
    visible: &[(TableRef, Authorization)],
    auth: &Authorization,
) -> CatalogTable {
    let hidden = |auth: &Authorization, name: &str| {
        auth.denied_columns
            .iter()
            .any(|denied| same_ignoring_case(denied, name))
    };
    let mut out = table.clone();
    out.checks.clear();
    out.columns.retain(|c| !hidden(auth, &c.name));
    out.indexes
        .retain(|i| !i.columns.iter().any(|c| hidden(auth, c)));
    out.foreign_keys.retain(|fk| {
        let target = visible
            .iter()
            .find(|(candidate, _)| points_at(rt, table, fk, candidate));
        !fk.columns.iter().any(|c| hidden(auth, c))
            && target
                .is_some_and(|(_, theirs)| !fk.referenced_columns.iter().any(|c| hidden(theirs, c)))
    });
    out
}

impl Service {
    /// The tables among the candidates whose definitions the actor may read. Asks a person when
    /// there is none.
    pub(super) async fn some_definitions(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        candidates: &[TableRef],
    ) -> Result<Vec<(TableRef, Authorization)>, ServiceError> {
        const READ: &[GrantAction] = &[GrantAction::ReadMetadata];
        let allowed = self.authorized_tables(actor, rt, READ, candidates).await?;
        if !allowed.is_empty() {
            return Ok(allowed);
        }
        self.ask_access(actor, rt, READ, &[], "read table definitions")
            .await?;
        let allowed = self.authorized_tables(actor, rt, READ, candidates).await?;
        if allowed.is_empty() {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "Access to table definitions was not granted.",
            ));
        }
        Ok(allowed)
    }

    pub(super) async fn search_tables(
        self: &Arc<Self>,
        actor: &Actor,
        connection: &ConnectionId,
        query: &str,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        let catalog = self.catalog(&rt, false).await?;
        let candidates: Vec<TableRef> =
            catalog.tables.iter().map(CatalogTable::reference).collect();
        let allowed = self.some_definitions(actor, &rt, &candidates).await?;
        let needle = query.trim().to_lowercase();
        let mut matches: Vec<CatalogTable> = catalog
            .tables
            .iter()
            .filter_map(|t| {
                let (_, auth) = allowed
                    .iter()
                    .find(|(r, _)| r.schema == t.schema && r.name == t.name)?;
                Some(redact(&rt, t, &allowed, auth))
            })
            .filter(|t| {
                needle.is_empty()
                    || t.name.to_lowercase().contains(&needle)
                    || t.columns
                        .iter()
                        .any(|c| c.name.to_lowercase().contains(&needle))
            })
            .collect();
        let found = matches.len();
        matches.truncate(self.limits.search_result_tables);
        let more = if found > matches.len() {
            format!(
                "\nShowing {} of {found} matching tables. Search for a longer name to narrow it down.",
                matches.len()
            )
        } else {
            String::new()
        };
        let body: String = matches
            .iter()
            .map(table_text)
            .collect::<Vec<_>>()
            .join("\n");
        let routines = if self.sees_every_definition(actor, &rt).await? {
            routines_text(&catalog, &needle, self.limits.search_result_routines)
        } else {
            String::new()
        };
        let mut text = if matches.is_empty() {
            "No table definitions matched.".to_owned()
        } else {
            format!(
                "Table definitions as of {}. Columns marked RESTRICTED cannot be read.\n{}{more}",
                catalog.indexed_at,
                untrusted(&body)
            )
        };
        text.push_str(&routines);
        Ok(Done {
            summary: format!(
                "Read {}",
                plural(matches.len(), "table definition", "table definitions")
            ),
            detail: None,
            output: ToolOutput {
                text,
                view: Some(ToolView::Tables {
                    tables: matches,
                    indexed_at: catalog.indexed_at,
                }),
                ticket: None,
            },
        })
    }

    pub(super) async fn describe_table(
        self: &Arc<Self>,
        actor: &Actor,
        connection: &ConnectionId,
        schema: Option<&str>,
        table: &str,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        let catalog = self.catalog(&rt, false).await?;
        let found = catalog.tables.iter().find(|t| {
            rt.same_name(&t.name, table)
                && rt.same_name(&t.schema, schema.unwrap_or(&rt.default_schema()))
        });
        // The question is the same whether or not the table exists, so a missing answer
        // never reveals a table the grants hide.
        let scope = found.map_or_else(
            || TableRef {
                schema: schema.map_or_else(|| rt.default_schema(), str::to_owned),
                name: table.to_owned(),
            },
            CatalogTable::reference,
        );
        let unavailable = || {
            ServiceError::new(
                ErrorCode::NotFound,
                format!("No table definition named {table} is available to you."),
            )
        };
        let mut allowed = self
            .authorized_tables(
                actor,
                &rt,
                &[GrantAction::ReadMetadata],
                std::slice::from_ref(&scope),
            )
            .await?;
        if allowed.is_empty() {
            // One question per table: the definition and the first read are asked together.
            self.ask_access(
                actor,
                &rt,
                &[GrantAction::ReadMetadata, GrantAction::RunQuery],
                std::slice::from_ref(&scope),
                "read a table definition",
            )
            .await?;
            allowed = self
                .authorized_tables(
                    actor,
                    &rt,
                    &[GrantAction::ReadMetadata],
                    std::slice::from_ref(&scope),
                )
                .await?;
        }
        let (Some(found), Some((_, auth))) = (found, allowed.first()) else {
            return Err(unavailable());
        };
        let all: Vec<TableRef> = catalog.tables.iter().map(CatalogTable::reference).collect();
        let visible = self
            .authorized_tables(actor, &rt, &[GrantAction::ReadMetadata], &all)
            .await?;
        let found = redact(&rt, found, &visible, auth);
        let text = format!(
            "Table definition as of {}. Columns marked RESTRICTED cannot be read.\n{}",
            catalog.indexed_at,
            untrusted(&table_text(&found))
        );
        Ok(Done {
            summary: "Read 1 table definition".to_owned(),
            detail: Some(found.name.clone()),
            output: ToolOutput {
                text,
                view: Some(ToolView::Tables {
                    tables: vec![found],
                    indexed_at: catalog.indexed_at,
                }),
                ticket: None,
            },
        })
    }
}
