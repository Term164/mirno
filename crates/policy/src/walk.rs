//! Walks a parsed query and collects what it touches, refusing anything not positively approved.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::ops::ControlFlow;

use mirno_contracts::{Dialect, ErrorCode, ServiceError, TableRef};
use sqlparser::ast::{
    ArrayElemTypeDef, BinaryOperator, DataType, Expr, Function, FunctionArg, FunctionArgExpr,
    FunctionArguments, Ident, JoinConstraint, JoinOperator, ObjectName, Query, Select, SelectItem,
    SetExpr, TableAlias, TableFactor, TableWithJoins, Value, ValueWithSpan, Visit, Visitor,
};

use crate::functions::{self, Position};
use crate::names::{echo, ident_name, plain_parts};
use crate::prepare::{not_read_only, not_understood};

/// Keeps first-seen order and drops repeats.
struct Ordered<T> {
    items: Vec<T>,
    seen: HashSet<T>,
}

impl<T: Hash + Eq + Clone> Ordered<T> {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            seen: HashSet::new(),
        }
    }
    fn push(&mut self, item: T) {
        if self.seen.insert(item.clone()) {
            self.items.push(item);
        }
    }
}

/// What a read touches.
pub(crate) struct Touched {
    pub tables: Vec<TableRef>,
    pub columns: Vec<String>,
    pub functions: Vec<String>,
}

pub(crate) struct Walker {
    dialect: Dialect,
    /// Names of common table expressions visible at the current query.
    scopes: Vec<HashSet<String>>,
    /// Scopes for the queries inside `WITH`, keyed by the address of the inner query.
    pending: HashMap<usize, HashSet<String>>,
    /// Lower-cased names and aliases of every relation in the statement, for whole-row references.
    relations: HashSet<String>,
    tables: Ordered<TableRef>,
    columns: Ordered<String>,
    functions: Ordered<String>,
}

type Flow = ControlFlow<ServiceError>;

fn stop(error: ServiceError) -> Flow {
    ControlFlow::Break(error)
}

/// Types that turn a string into a catalog object, which would hide a table name from the check.
const CATALOG_TYPES: &[&str] = &[
    "regclass",
    "regproc",
    "regprocedure",
    "regoper",
    "regoperator",
    "regtype",
    "regconfig",
    "regdictionary",
    "regnamespace",
    "regrole",
    "regcollation",
];

/// Catalog, statistics and settings relations. They hold sampled values and statement text of
/// restricted columns, and the metadata tools already provide schema information.
fn is_system_relation(dialect: Dialect, schema: &str, name: &str) -> bool {
    let schema = schema.to_lowercase();
    let name = name.to_lowercase();
    match dialect {
        Dialect::Postgres => {
            matches!(schema.as_str(), "information_schema" | "pg_catalog")
                || schema.starts_with("pg_")
                || (schema.is_empty() && name.starts_with("pg_"))
        }
        Dialect::Mysql => matches!(
            schema.as_str(),
            "information_schema" | "mysql" | "performance_schema" | "sys"
        ),
        Dialect::Sqlite => {
            name.starts_with("sqlite_")
                || name.starts_with("pragma_")
                || matches!(name.as_str(), "dbstat")
        }
    }
}

fn alias_of(factor: &TableFactor) -> Option<&TableAlias> {
    match factor {
        TableFactor::Table { alias, .. }
        | TableFactor::Derived { alias, .. }
        | TableFactor::Function { alias, .. }
        | TableFactor::TableFunction { alias, .. }
        | TableFactor::UNNEST { alias, .. }
        | TableFactor::NestedJoin { alias, .. }
        | TableFactor::JsonTable { alias, .. } => alias.as_ref(),
        _ => None,
    }
}

impl Walker {
    pub(crate) fn new(dialect: Dialect) -> Self {
        Self {
            dialect,
            scopes: Vec::new(),
            pending: HashMap::new(),
            relations: HashSet::new(),
            tables: Ordered::new(),
            columns: Ordered::new(),
            functions: Ordered::new(),
        }
    }

    fn star(&mut self) {
        self.columns.push("*".to_owned());
    }

    pub(crate) fn run(mut self, query: &Query) -> Result<Touched, ServiceError> {
        match query.visit(&mut self) {
            ControlFlow::Break(error) => Err(error),
            ControlFlow::Continue(()) => {
                // PostgreSQL lets a relation name or alias stand for its whole row, which reads
                // every column. Scope is not resolved, so any such name counts.
                if self.dialect == Dialect::Postgres
                    && self
                        .columns
                        .items
                        .iter()
                        .any(|c| c != "*" && self.relations.contains(c))
                {
                    self.star();
                }
                Ok(Touched {
                    tables: self.tables.items,
                    columns: self.columns.items,
                    functions: self.functions.items,
                })
            }
        }
    }

    fn column(&mut self, ident: &Ident) {
        let name = ident.value.to_lowercase();
        if !name.starts_with('@') {
            self.columns.push(name);
        }
    }

    fn data_type(&self, data_type: &DataType) -> Flow {
        let refused = || {
            stop(not_understood(
                "Casting text to a catalog object type such as regclass is not allowed.",
            ))
        };
        match data_type {
            DataType::Regclass => refused(),
            DataType::Custom(name, _) => {
                let last = plain_parts(name)
                    .and_then(|parts| parts.last().map(|i| i.value.to_ascii_lowercase()));
                match last {
                    Some(last) if CATALOG_TYPES.contains(&last.as_str()) => refused(),
                    _ => ControlFlow::Continue(()),
                }
            }
            DataType::Array(ArrayElemTypeDef::AngleBracket(inner))
            | DataType::Array(ArrayElemTypeDef::SquareBracket(inner, _))
            | DataType::Array(ArrayElemTypeDef::Parenthesis(inner))
            | DataType::Array(ArrayElemTypeDef::ParenthesisNotNull(inner))
            | DataType::Array(ArrayElemTypeDef::Qualified(inner, _)) => self.data_type(inner),
            _ => ControlFlow::Continue(()),
        }
    }

    fn function(&mut self, function: &Function) -> Flow {
        if function.uses_odbc_syntax || !matches!(function.parameters, FunctionArguments::None) {
            return stop(ServiceError::new(
                ErrorCode::SqlFunctionNotApproved,
                format!(
                    "The call to {} uses syntax that is not allowed.",
                    echo(&function.name.to_string())
                ),
            ));
        }
        match functions::check(self.dialect, &function.name, Position::Scalar) {
            Ok(name) => {
                if let FunctionArguments::List(list) = &function.args {
                    for arg in &list.args {
                        let (FunctionArg::Unnamed(arg)
                        | FunctionArg::Named { arg, .. }
                        | FunctionArg::ExprNamed { arg, .. }) = arg;
                        match arg {
                            FunctionArgExpr::Expr(_) => {}
                            FunctionArgExpr::QualifiedWildcard(_)
                            | FunctionArgExpr::WildcardWithOptions(_) => self.star(),
                            FunctionArgExpr::Wildcard => {
                                if name != "count" {
                                    self.star();
                                }
                            }
                        }
                    }
                }
                self.functions.push(name);
                ControlFlow::Continue(())
            }
            Err(error) => stop(error),
        }
    }

    fn base_table(&mut self, name: &ObjectName) -> Flow {
        let Some(parts) = plain_parts(name) else {
            return stop(not_understood(
                "A table name is not a plain identifier, so the statement was refused.",
            ));
        };
        let reference = match parts.as_slice() {
            [table] => {
                let key = ident_name(self.dialect, table);
                if let Some(visible) = self.scopes.last() {
                    if visible.contains(&key) {
                        self.relations.insert(key.to_lowercase());
                        return ControlFlow::Continue(());
                    }
                    // SQLite and MySQL fold case for these names, PostgreSQL's folding was done above.
                    if self.dialect != Dialect::Postgres
                        && visible
                            .iter()
                            .any(|v| v.to_lowercase() == key.to_lowercase())
                    {
                        return stop(not_understood(format!(
                            "The name {} matches a WITH name only by letter case, which is ambiguous, so the statement was refused.",
                            echo(&key)
                        )));
                    }
                }
                TableRef {
                    schema: String::new(),
                    name: key,
                }
            }
            [schema, table] => TableRef {
                schema: ident_name(self.dialect, schema),
                name: ident_name(self.dialect, table),
            },
            _ => {
                return stop(not_understood(format!(
                    "The table name {} names a database as well as a schema, which is not supported.",
                    echo(&name.to_string())
                )));
            }
        };
        if is_system_relation(self.dialect, &reference.schema, &reference.name) {
            return stop(ServiceError::new(
                ErrorCode::PermissionDenied,
                format!(
                    "The system relation {} cannot be read through a query. Use the schema browser for metadata.",
                    echo(&reference.name)
                ),
            ));
        }
        self.relations.insert(reference.name.to_lowercase());
        self.tables.push(reference);
        ControlFlow::Continue(())
    }

    fn table_function(&mut self, name: &ObjectName) -> Flow {
        match functions::check(self.dialect, name, Position::Table) {
            Ok(name) => {
                self.functions.push(name);
                ControlFlow::Continue(())
            }
            Err(error) => stop(error),
        }
    }

    fn using_columns(&mut self, constraint: &JoinConstraint) {
        match constraint {
            JoinConstraint::Using(names) | JoinConstraint::UsingAlias(names, _) => {
                for name in names {
                    if let Some(ident) = plain_parts(name).and_then(|p| p.last().copied()) {
                        self.column(ident);
                    }
                }
            }
            // NATURAL compares every column the two sides share, without naming them.
            JoinConstraint::Natural => self.star(),
            JoinConstraint::On(_) | JoinConstraint::None => {}
        }
    }

    fn joins(&mut self, from: &TableWithJoins) -> Flow {
        self.nested_joins(&from.relation)?;
        for join in &from.joins {
            self.nested_joins(&join.relation)?;
            match &join.join_operator {
                JoinOperator::Join(c)
                | JoinOperator::Inner(c)
                | JoinOperator::Left(c)
                | JoinOperator::LeftOuter(c)
                | JoinOperator::Right(c)
                | JoinOperator::RightOuter(c)
                | JoinOperator::FullOuter(c)
                | JoinOperator::CrossJoin(c)
                | JoinOperator::Semi(c)
                | JoinOperator::LeftSemi(c)
                | JoinOperator::RightSemi(c)
                | JoinOperator::Anti(c)
                | JoinOperator::LeftAnti(c)
                | JoinOperator::RightAnti(c)
                | JoinOperator::StraightJoin(c)
                | JoinOperator::AsOf { constraint: c, .. } => self.using_columns(c),
                JoinOperator::CrossApply
                | JoinOperator::OuterApply
                | JoinOperator::ArrayJoin
                | JoinOperator::LeftArrayJoin
                | JoinOperator::InnerArrayJoin => {
                    return stop(not_understood("This kind of join is not supported."));
                }
            }
        }
        ControlFlow::Continue(())
    }

    fn nested_joins(&mut self, factor: &TableFactor) -> Flow {
        if let TableFactor::NestedJoin {
            table_with_joins, ..
        } = factor
        {
            return self.joins(table_with_joins);
        }
        ControlFlow::Continue(())
    }

    /// Checks every branch of a set operation. Nested queries are checked when they are visited.
    fn set_expr(body: &SetExpr) -> Flow {
        match body {
            SetExpr::Select(_) | SetExpr::Query(_) | SetExpr::Values(_) => {
                ControlFlow::Continue(())
            }
            SetExpr::SetOperation { left, right, .. } => {
                Self::set_expr(left)?;
                Self::set_expr(right)
            }
            SetExpr::Table(_) => stop(not_understood(
                "TABLE is not accepted. Write SELECT * FROM the table instead.",
            )),
            SetExpr::Insert(_) | SetExpr::Update(_) | SetExpr::Delete(_) | SetExpr::Merge(_) => {
                stop(not_read_only("A query that changes data is not a read."))
            }
        }
    }

    fn operator(op: &BinaryOperator) -> Flow {
        match op {
            BinaryOperator::Assignment => stop(not_read_only(
                "Assigning to a variable with := is not a read.",
            )),
            BinaryOperator::Custom(_) | BinaryOperator::PGCustomBinaryOperator(_) => {
                stop(not_understood("Custom operators are not allowed."))
            }
            _ => ControlFlow::Continue(()),
        }
    }
}

impl Visitor for Walker {
    type Break = ServiceError;

    fn pre_visit_query(&mut self, query: &Query) -> Flow {
        let address = std::ptr::from_ref(query) as usize;
        let mut visible = self
            .pending
            .remove(&address)
            .or_else(|| self.scopes.last().cloned())
            .unwrap_or_default();

        if !query.locks.is_empty() {
            return stop(not_read_only(
                "Reads that lock rows (FOR UPDATE, FOR SHARE) are not allowed.",
            ));
        }
        if query.for_clause.is_some()
            || query.settings.is_some()
            || query.format_clause.is_some()
            || !query.pipe_operators.is_empty()
        {
            return stop(not_understood(
                "This query uses a clause that is not supported.",
            ));
        }
        Self::set_expr(&query.body)?;
        if let Some(with) = &query.with {
            for cte in &with.cte_tables {
                let name = ident_name(self.dialect, &cte.alias.name);
                self.relations.insert(name.to_lowercase());
                // A name is in scope for later siblings. With RECURSIVE it is in scope for itself too.
                if with.recursive {
                    visible.insert(name.clone());
                }
                let for_inner = visible.clone();
                self.pending
                    .insert(std::ptr::from_ref(cte.query.as_ref()) as usize, for_inner);
                visible.insert(name);
            }
        }
        self.scopes.push(visible);
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _query: &Query) -> Flow {
        self.scopes.pop();
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, select: &Select) -> Flow {
        if select.into.is_some() {
            return stop(not_read_only(
                "SELECT INTO writes a new table or variable, so it is not a read.",
            ));
        }
        if select.top.is_some()
            || select.exclude.is_some()
            || !select.lateral_views.is_empty()
            || select.prewhere.is_some()
            || !select.connect_by.is_empty()
            || !select.cluster_by.is_empty()
            || !select.distribute_by.is_empty()
            || !select.sort_by.is_empty()
            || select.qualify.is_some()
            || select.value_table_mode.is_some()
        {
            return stop(not_understood(
                "This SELECT uses a clause that is not supported.",
            ));
        }
        for item in &select.projection {
            match item {
                SelectItem::UnnamedExpr(_)
                | SelectItem::ExprWithAlias { .. }
                | SelectItem::ExprWithAliases { .. } => {}
                SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(..) => self.star(),
            }
        }
        for from in &select.from {
            self.joins(from)?;
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> Flow {
        if let Some(alias) = alias_of(factor) {
            self.relations.insert(alias.name.value.to_lowercase());
            // A column list renames columns by position, which reads all of them.
            if !alias.columns.is_empty() {
                self.star();
            }
        }
        match factor {
            TableFactor::Table {
                name, args: None, ..
            } => self.base_table(name),
            TableFactor::Table {
                name,
                args: Some(_),
                ..
            }
            | TableFactor::Function { name, .. } => self.table_function(name),
            TableFactor::Derived { .. } | TableFactor::NestedJoin { .. } => {
                ControlFlow::Continue(())
            }
            TableFactor::TableFunction {
                expr: Expr::Function(function),
                ..
            } => self.table_function(&function.name),
            TableFactor::UNNEST { .. } if self.dialect == Dialect::Postgres => {
                self.functions.push("unnest".to_owned());
                ControlFlow::Continue(())
            }
            TableFactor::JsonTable { .. } if self.dialect == Dialect::Mysql => {
                self.functions.push("json_table".to_owned());
                ControlFlow::Continue(())
            }
            _ => stop(not_understood(
                "This kind of table source is not supported.",
            )),
        }
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> Flow {
        match expr {
            Expr::Identifier(ident) => self.column(ident),
            Expr::CompoundIdentifier(parts) => {
                if let Some(last) = parts.last() {
                    self.column(last);
                }
            }
            Expr::Wildcard(_) | Expr::QualifiedWildcard(..) => self.star(),
            Expr::Function(function) => return self.function(function),
            Expr::Cast { data_type, .. } => return self.data_type(data_type),
            Expr::Convert {
                data_type: Some(data_type),
                ..
            } => return self.data_type(data_type),
            Expr::TypedString(typed) => return self.data_type(&typed.data_type),
            Expr::BinaryOp { op, .. } => return Self::operator(op),
            Expr::CompoundFieldAccess { .. }
            | Expr::IsFalse(_)
            | Expr::IsNotFalse(_)
            | Expr::IsTrue(_)
            | Expr::IsNotTrue(_)
            | Expr::IsNull(_)
            | Expr::IsNotNull(_)
            | Expr::IsUnknown(_)
            | Expr::IsNotUnknown(_)
            | Expr::IsDistinctFrom(..)
            | Expr::IsNotDistinctFrom(..)
            | Expr::IsJson { .. }
            | Expr::IsNormalized { .. }
            | Expr::In { .. }
            | Expr::Between { .. }
            | Expr::Like { .. }
            | Expr::ILike { .. }
            | Expr::SimilarTo { .. }
            | Expr::RLike { .. }
            | Expr::AnyOp { .. }
            | Expr::AllOp { .. }
            | Expr::UnaryOp { .. }
            | Expr::Convert { .. }
            | Expr::AtTimeZone { .. }
            | Expr::Extract { .. }
            | Expr::Ceil { .. }
            | Expr::Floor { .. }
            | Expr::Position { .. }
            | Expr::Substring { .. }
            | Expr::Trim { .. }
            | Expr::Overlay { .. }
            | Expr::Collate { .. }
            | Expr::Nested(_)
            | Expr::Value(_)
            | Expr::Case { .. }
            | Expr::Exists { .. }
            | Expr::Subquery(_)
            | Expr::GroupingSets(_)
            | Expr::Cube(_)
            | Expr::Rollup(_)
            | Expr::Tuple(_)
            | Expr::Array(_)
            | Expr::Interval(_)
            | Expr::MatchAgainst { .. }
            | Expr::MemberOf(_) => {}
            _ => return stop(not_understood("This expression is not supported.")),
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_value(&mut self, value: &ValueWithSpan) -> Flow {
        let Value::Placeholder(text) = &value.value else {
            return ControlFlow::Continue(());
        };
        let positional = match self.dialect {
            Dialect::Postgres => text
                .strip_prefix('$')
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())),
            Dialect::Sqlite => text
                .strip_prefix('?')
                .is_some_and(|d| d.bytes().all(|b| b.is_ascii_digit())),
            Dialect::Mysql => text == "?",
        };
        if positional {
            ControlFlow::Continue(())
        } else {
            stop(not_understood(
                "Named parameters are not supported. Use positional parameters instead.",
            ))
        }
    }
}
