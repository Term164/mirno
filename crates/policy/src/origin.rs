//! Finds out which column of which table each column of a result shows, so that an edit of a cell
//! can be written as a change of that table.
//!
//! It only reads the text. Whether the names are those of an ordinary table with a key is for the
//! caller to look up, and what a change does is found out again by its review.

use mirno_contracts::{Dialect, TableRef};
use sqlparser::ast::{
    Expr, GroupByExpr, Ident, Query, Select, SelectFlavor, SelectItem,
    SelectItemQualifiedWildcardKind, SetExpr, Statement, TableFactor, WildcardAdditionalOptions,
};

use crate::change::changed_table;
use crate::names::{ident_name, plain_parts};
use crate::prepare::{on_worker, parse_single};
use crate::{RowOrigin, ShownColumn};

const MORE_THAN_ONE: &str =
    "These rows come from more than one table, so an edit has no single row to go to.";
const COMBINED: &str =
    "The query combines or groups rows, so a row here is not one row of a table.";
const UNCLEAR: &str = "Mirno cannot tell which table row each of these rows is.";

/// The one plain SELECT of a query that shows rows of its table as they are.
fn plain_select(query: &Query) -> Result<&Select, &'static str> {
    let Query {
        with,
        body,
        order_by: _,
        limit_clause: _,
        fetch: _,
        locks: _,
        for_clause,
        settings,
        format_clause,
        pipe_operators,
    } = query;
    if with.is_some()
        || for_clause.is_some()
        || settings.is_some()
        || format_clause.is_some()
        || !pipe_operators.is_empty()
    {
        return Err(UNCLEAR);
    }
    let select = match body.as_ref() {
        SetExpr::Select(select) => select,
        SetExpr::SetOperation { .. } => return Err(COMBINED),
        _ => return Err(UNCLEAR),
    };
    let Select {
        select_token: _,
        optimizer_hints: _,
        distinct,
        select_modifiers,
        top,
        top_before_distinct: _,
        projection: _,
        exclude,
        into,
        from: _,
        lateral_views,
        prewhere,
        selection: _,
        connect_by,
        group_by,
        cluster_by,
        distribute_by,
        sort_by,
        having,
        named_window: _,
        qualify,
        window_before_qualify: _,
        value_table_mode,
        flavor,
    } = select.as_ref();
    let grouped =
        !matches!(group_by, GroupByExpr::Expressions(by, with) if by.is_empty() && with.is_empty());
    if distinct.is_some() || grouped || having.is_some() {
        return Err(COMBINED);
    }
    let foreign = select_modifiers.is_some()
        || top.is_some()
        || exclude.is_some()
        || into.is_some()
        || !lateral_views.is_empty()
        || prewhere.is_some()
        || !connect_by.is_empty()
        || !cluster_by.is_empty()
        || !distribute_by.is_empty()
        || !sort_by.is_empty()
        || qualify.is_some()
        || value_table_mode.is_some()
        || *flavor != SelectFlavor::Standard;
    if foreign {
        return Err(UNCLEAR);
    }
    Ok(select)
}

/// The names a column or a `*` can be qualified with: the alias, or else the table itself.
struct Qualifiers {
    dialect: Dialect,
    accepted: Vec<Vec<String>>,
}

impl Qualifiers {
    fn of(dialect: Dialect, table: &TableRef, relation: &TableFactor) -> Self {
        let alias = match relation {
            TableFactor::Table { alias, .. } => alias.as_ref(),
            _ => None,
        };
        let accepted = match alias {
            Some(alias) => vec![vec![ident_name(dialect, &alias.name)]],
            None if table.schema.is_empty() => vec![vec![table.name.clone()]],
            None => vec![
                vec![table.name.clone()],
                vec![table.schema.clone(), table.name.clone()],
            ],
        };
        Self { dialect, accepted }
    }

    fn name_the_table(&self, parts: &[&Ident]) -> bool {
        let named: Vec<String> = parts
            .iter()
            .map(|part| ident_name(self.dialect, part))
            .collect();
        self.accepted.iter().any(|names| {
            names.len() == named.len()
                && names.iter().zip(&named).all(|(a, b)| match self.dialect {
                    Dialect::Postgres => a == b,
                    Dialect::Sqlite | Dialect::Mysql => a.eq_ignore_ascii_case(b),
                })
        })
    }

    fn column(&self, expr: &Expr) -> ShownColumn {
        let name = match expr {
            Expr::Identifier(name) => Some(name),
            Expr::CompoundIdentifier(parts) => parts.split_last().and_then(|(name, table)| {
                self.name_the_table(&table.iter().collect::<Vec<_>>())
                    .then_some(name)
            }),
            _ => None,
        };
        name.map_or(ShownColumn::Computed, |name| {
            ShownColumn::Named(ident_name(self.dialect, name))
        })
    }

    fn shown(&self, item: &SelectItem) -> Result<ShownColumn, &'static str> {
        let all = |options: &WildcardAdditionalOptions| {
            if options.to_string().is_empty() {
                Ok(ShownColumn::Every)
            } else {
                Err(UNCLEAR)
            }
        };
        match item {
            SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } => {
                Ok(self.column(expr))
            }
            SelectItem::Wildcard(options) => all(options),
            SelectItem::QualifiedWildcard(
                SelectItemQualifiedWildcardKind::ObjectName(name),
                options,
            ) if plain_parts(name).is_some_and(|parts| self.name_the_table(&parts)) => all(options),
            SelectItem::QualifiedWildcard(..) | SelectItem::ExprWithAliases { .. } => Err(UNCLEAR),
        }
    }
}

fn row_origin_now(dialect: Dialect, sql: &str) -> Result<RowOrigin, &'static str> {
    let statement = parse_single(dialect, sql).map_err(|_| UNCLEAR)?;
    let Statement::Query(query) = &statement else {
        return Err(UNCLEAR);
    };
    let select = plain_select(query)?;
    let from = match select.from.as_slice() {
        [one] if one.joins.is_empty() => one,
        [] => return Err("These rows do not come from a table."),
        _ => return Err(MORE_THAN_ONE),
    };
    let (table, _) = changed_table(dialect, from).map_err(|_| UNCLEAR)?;
    let qualifiers = Qualifiers::of(dialect, &table, &from.relation);
    let columns = select
        .projection
        .iter()
        .map(|item| qualifiers.shown(item))
        .collect::<Result<_, _>>()?;
    Ok(RowOrigin { table, columns })
}

pub(crate) fn row_origin(dialect: Dialect, sql: &str) -> Result<RowOrigin, &'static str> {
    on_worker(|| row_origin_now(dialect, sql)).map_err(|_| UNCLEAR)?
}
