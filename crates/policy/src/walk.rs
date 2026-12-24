//! Walks a parsed query and collects what it touches, refusing anything not positively approved.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::ops::ControlFlow;
use std::rc::Rc;

use mirno_contracts::{Dialect, ErrorCode, ServiceError, TableRef};
use sqlparser::ast::{
    ArrayElemTypeDef, BinaryOperator, DataType, Expr, Function, FunctionArg, FunctionArgExpr,
    FunctionArguments, Ident, InTarget, JoinConstraint, JoinOperator, ObjectName, OrderByExpr,
    OrderByKind, OrderBySort, Query, Select, SelectItem, SetExpr, TableAlias, TableFactor,
    TableWithJoins, Value, ValueWithSpan, Visit, Visitor,
};

use crate::ast_identity::node_key;
use crate::builders;
use crate::dialect::{DialectRules, is_catalog_type};
use crate::functions::{self, Position};
use crate::names::{echo, ident_name, plain_parts};
use crate::prepare::{assignment_refused, locking_refused, not_read_only, not_understood};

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

/// The names one `WITH` clause defines, shared by every view of it.
struct Frame {
    /// First position of each name as written (after PostgreSQL folding).
    exact: HashMap<String, usize>,
    /// First position of each name ignoring case.
    folded: HashMap<String, usize>,
}

/// What is visible at one point: the first `limit` names of a frame, then the enclosing view.
/// Views are shared, so nesting costs one allocation per query and lookups stay cheap however
/// many names a `WITH` defines.
struct View {
    frame: Rc<Frame>,
    limit: usize,
    parent: Option<Rc<View>>,
}

enum Lookup {
    Hidden,
    CaseOnly,
    Absent,
}

fn lookup(view: Option<&Rc<View>>, key: &str, folded: Option<&str>) -> Lookup {
    let mut found = Lookup::Absent;
    let mut current = view;
    while let Some(view) = current {
        if view.frame.exact.get(key).is_some_and(|&at| at < view.limit) {
            return Lookup::Hidden;
        }
        if let Some(folded) = folded
            && view
                .frame
                .folded
                .get(folded)
                .is_some_and(|&at| at < view.limit)
        {
            found = Lookup::CaseOnly;
        }
        current = view.parent.as_ref();
    }
    found
}

pub(crate) struct Walker {
    dialect: Dialect,
    /// Common table expressions visible at the current query.
    scopes: Vec<Option<Rc<View>>>,
    /// Views for the queries inside `WITH`, keyed by the address of the inner query.
    pending: HashMap<usize, Rc<View>>,
    /// Addresses of the relation names that are table functions, not tables. Each marks one exact
    /// name, because the walk can visit other relations before it.
    function_names: HashSet<usize>,
    /// Addresses of `ORDER BY` terms that name an output of their own query.
    outputs: HashSet<usize>,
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

pub(crate) fn catalog_cast() -> ServiceError {
    not_understood("Casting to a catalog object type such as regclass is not allowed.")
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
            function_names: HashSet::new(),
            outputs: HashSet::new(),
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
                if matches!(self.dialect, Dialect::Postgres | Dialect::Sqlite)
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

    /// Records a column reference given as the parts of a possibly qualified name.
    fn column(&mut self, parts: &[Ident]) -> Flow {
        let Some(last) = parts.last() else {
            return ControlFlow::Continue(());
        };
        if self.dialect == Dialect::Mysql && parts.iter().any(|p| p.value.starts_with("@@")) {
            return stop(ServiceError::new(
                ErrorCode::PermissionDenied,
                "System variables cannot be read through a query.",
            ));
        }
        let name = last.value.to_lowercase();
        // These bare words are calls that reveal the session, not columns. SQLite has none.
        if parts.len() == 1
            && last.quote_style.is_none()
            && DialectRules::of(self.dialect).reveals_session(&name)
        {
            return stop(ServiceError::new(
                ErrorCode::SqlFunctionNotApproved,
                format!(
                    "The word {name} reads the session, which is not allowed. Quote it to name a column."
                ),
            ));
        }
        if name.starts_with('@') {
            return ControlFlow::Continue(());
        }
        // SQLite's row id aliases and the hidden `rank` column of a full-text table read data
        // that no column name stands for.
        if self.dialect == Dialect::Sqlite
            && matches!(name.as_str(), "rowid" | "_rowid_" | "oid" | "rank")
        {
            self.star();
        }
        // PostgreSQL lets `rel.func` call `func(rel)`, which reads the whole row.
        if self.dialect == Dialect::Postgres
            && parts.len() >= 2
            && functions::is_approved(self.dialect, &name)
        {
            self.star();
        }
        self.columns.push(name);
        ControlFlow::Continue(())
    }

    fn data_type(&self, data_type: &DataType) -> Flow {
        let refused = || stop(catalog_cast());
        match data_type {
            DataType::Regclass => refused(),
            DataType::Custom(name, _) => {
                let last = plain_parts(name)
                    .and_then(|parts| parts.last().map(|i| i.value.to_ascii_lowercase()));
                match last {
                    Some(last) if is_catalog_type(&last) => refused(),
                    _ => ControlFlow::Continue(()),
                }
            }
            DataType::Array(ArrayElemTypeDef::AngleBracket(inner))
            | DataType::Array(ArrayElemTypeDef::SquareBracket(inner, _))
            | DataType::Array(ArrayElemTypeDef::Parenthesis(inner))
            | DataType::Array(ArrayElemTypeDef::ParenthesisNotNull(inner))
            | DataType::Array(ArrayElemTypeDef::Qualified(inner, _)) => self.data_type(inner),
            // Types the parser knows by name. It learns new ones, so they are read as text.
            known => {
                let text = known.to_string().to_ascii_lowercase();
                let mut words = text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
                if words.any(is_catalog_type) {
                    refused()
                } else {
                    ControlFlow::Continue(())
                }
            }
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
                if let Err(error) = builders::check_size(self.dialect, &name, &function.args) {
                    return stop(error);
                }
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
                self.called(name);
                ControlFlow::Continue(())
            }
            Err(error) => stop(error),
        }
    }

    /// Records an approved call, written as a function or as an operator.
    fn called(&mut self, name: String) {
        if functions::reads_every_column(self.dialect, &name) {
            self.star();
        }
        self.functions.push(name);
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
                let folded = (self.dialect != Dialect::Postgres).then(|| key.to_lowercase());
                match lookup(
                    self.scopes.last().and_then(Option::as_ref),
                    &key,
                    folded.as_deref(),
                ) {
                    Lookup::Hidden => {
                        self.relations.insert(key.to_lowercase());
                        return ControlFlow::Continue(());
                    }
                    // SQLite and MySQL fold case for these names, PostgreSQL's folding was done above.
                    Lookup::CaseOnly => {
                        return stop(not_understood(format!(
                            "The name {} matches a WITH name only by letter case, which is ambiguous, so the statement was refused.",
                            echo(&key)
                        )));
                    }
                    Lookup::Absent => {}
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
        if DialectRules::of(self.dialect).is_system_relation(&reference.schema, &reference.name) {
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
                self.called(name);
                ControlFlow::Continue(())
            }
            Err(error) => stop(error),
        }
    }

    fn using_columns(&mut self, constraint: &JoinConstraint) -> Flow {
        match constraint {
            JoinConstraint::Using(names) | JoinConstraint::UsingAlias(names, _) => {
                for name in names {
                    if let Some(ident) = plain_parts(name).and_then(|p| p.last().copied()) {
                        self.column(std::slice::from_ref(ident))?;
                    }
                }
            }
            // NATURAL compares every column the two sides share, without naming them.
            JoinConstraint::Natural => self.star(),
            JoinConstraint::On(_) | JoinConstraint::None => {}
        }
        ControlFlow::Continue(())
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
                | JoinOperator::AsOf { constraint: c, .. } => self.using_columns(c)?,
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

    /// Finds sort terms that stand for an output and not for a column. All three servers look at
    /// output names first when a term is nothing but a name, and what the output is made of is
    /// checked where it is written. The spelling has to be the same, because `u` is not `"U"`.
    fn sorted_outputs(&mut self, query: &Query) {
        let (SetExpr::Select(select), Some(order)) = (query.body.as_ref(), &query.order_by) else {
            return;
        };
        let OrderByKind::Expressions(terms) = &order.kind else {
            return;
        };
        for term in terms {
            let Expr::Identifier(name) = &term.expr else {
                continue;
            };
            let wanted = ident_name(self.dialect, name);
            let names_it = |item: &SelectItem| {
                matches!(item, SelectItem::ExprWithAlias { alias, .. }
                    if ident_name(self.dialect, alias) == wanted)
            };
            if select.projection.iter().any(names_it) {
                self.outputs.insert(node_key(&term.expr));
            }
        }
    }

    /// Operators that call a function of the same name run that function, so it is checked and
    /// reported like any other call.
    fn operator_function(&mut self, name: &str) -> Flow {
        if self.dialect == Dialect::Postgres {
            return ControlFlow::Continue(());
        }
        match functions::operator(self.dialect, name) {
            Ok(name) => {
                self.called(name);
                ControlFlow::Continue(())
            }
            Err(error) => stop(error),
        }
    }

    fn operator(&mut self, op: &BinaryOperator) -> Flow {
        match op {
            BinaryOperator::Assignment => stop(assignment_refused()),
            BinaryOperator::Custom(_) | BinaryOperator::PGCustomBinaryOperator(_) => {
                stop(not_understood("Custom operators are not allowed."))
            }
            BinaryOperator::Match => self.operator_function("match"),
            BinaryOperator::Regexp => self.operator_function("regexp"),
            BinaryOperator::Glob => self.operator_function("glob"),
            BinaryOperator::Arrow | BinaryOperator::LongArrow => {
                self.operator_function("json_extract")
            }
            // Built into the engine. Named one by one, so that a new one is looked at first.
            BinaryOperator::Plus
            | BinaryOperator::Minus
            | BinaryOperator::Multiply
            | BinaryOperator::Divide
            | BinaryOperator::Modulo
            | BinaryOperator::StringConcat
            | BinaryOperator::Gt
            | BinaryOperator::Lt
            | BinaryOperator::GtEq
            | BinaryOperator::LtEq
            | BinaryOperator::Spaceship
            | BinaryOperator::Eq
            | BinaryOperator::NotEq
            | BinaryOperator::And
            | BinaryOperator::Or
            | BinaryOperator::Xor
            | BinaryOperator::BitwiseOr
            | BinaryOperator::BitwiseAnd
            | BinaryOperator::BitwiseXor
            | BinaryOperator::DuckIntegerDivide
            | BinaryOperator::MyIntegerDivide
            | BinaryOperator::PGBitwiseXor
            | BinaryOperator::PGBitwiseShiftLeft
            | BinaryOperator::PGBitwiseShiftRight
            | BinaryOperator::PGExp
            | BinaryOperator::PGOverlap
            | BinaryOperator::PGRegexMatch
            | BinaryOperator::PGRegexIMatch
            | BinaryOperator::PGRegexNotMatch
            | BinaryOperator::PGRegexNotIMatch
            | BinaryOperator::PGLikeMatch
            | BinaryOperator::PGILikeMatch
            | BinaryOperator::PGNotLikeMatch
            | BinaryOperator::PGNotILikeMatch
            | BinaryOperator::PGStartsWith
            | BinaryOperator::HashArrow
            | BinaryOperator::HashLongArrow
            | BinaryOperator::AtAt
            | BinaryOperator::AtArrow
            | BinaryOperator::ArrowAt
            | BinaryOperator::HashMinus
            | BinaryOperator::AtQuestion
            | BinaryOperator::Question
            | BinaryOperator::QuestionAnd
            | BinaryOperator::QuestionPipe
            | BinaryOperator::Overlaps
            | BinaryOperator::DoubleHash
            | BinaryOperator::LtDashGt
            | BinaryOperator::AndLt
            | BinaryOperator::AndGt
            | BinaryOperator::LtLtPipe
            | BinaryOperator::PipeGtGt
            | BinaryOperator::AndLtPipe
            | BinaryOperator::PipeAndGt
            | BinaryOperator::LtCaret
            | BinaryOperator::GtCaret
            | BinaryOperator::QuestionHash
            | BinaryOperator::QuestionDash
            | BinaryOperator::QuestionDashPipe
            | BinaryOperator::QuestionDoublePipe
            | BinaryOperator::At
            | BinaryOperator::TildeEq
            | BinaryOperator::Is
            | BinaryOperator::IsNot => ControlFlow::Continue(()),
        }
    }
}

impl Visitor for Walker {
    type Break = ServiceError;

    fn pre_visit_query(&mut self, query: &Query) -> Flow {
        let address = node_key(query);
        let base = self
            .pending
            .remove(&address)
            .or_else(|| self.scopes.last().cloned().flatten());

        // Every clause is named, so a newer parser cannot add one that nobody looked at. What is
        // skipped here holds expressions and queries, which the walk visits.
        let Query {
            with,
            body,
            order_by: _,
            limit_clause: _,
            fetch: _,
            locks,
            for_clause,
            settings,
            format_clause,
            pipe_operators,
        } = query;
        if !locks.is_empty() {
            return stop(locking_refused());
        }
        if for_clause.is_some()
            || settings.is_some()
            || format_clause.is_some()
            || !pipe_operators.is_empty()
        {
            return stop(not_understood(
                "This query uses a clause that is not supported.",
            ));
        }
        Self::set_expr(body)?;
        self.sorted_outputs(query);
        let current = match with {
            None => base,
            Some(with) => {
                let mut exact = HashMap::new();
                let mut folded = HashMap::new();
                for (at, cte) in with.cte_tables.iter().enumerate() {
                    let name = ident_name(self.dialect, &cte.alias.name);
                    self.relations.insert(name.to_lowercase());
                    folded.entry(name.to_lowercase()).or_insert(at);
                    exact.entry(name).or_insert(at);
                }
                let frame = Rc::new(Frame { exact, folded });
                for (at, cte) in with.cte_tables.iter().enumerate() {
                    // A name is in scope for later siblings. With RECURSIVE it is in scope for itself too.
                    let limit = if with.recursive { at + 1 } else { at };
                    let view = View {
                        frame: Rc::clone(&frame),
                        limit,
                        parent: base.clone(),
                    };
                    self.pending
                        .insert(node_key(cte.query.as_ref()), Rc::new(view));
                }
                Some(Rc::new(View {
                    limit: with.cte_tables.len(),
                    frame,
                    parent: base,
                }))
            }
        };
        self.scopes.push(current);
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _query: &Query) -> Flow {
        self.scopes.pop();
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, select: &Select) -> Flow {
        let Select {
            select_token: _,
            optimizer_hints: _, // Refused with the other comments that change a query.
            distinct: _,
            select_modifiers: _,
            top,
            top_before_distinct: _,
            projection,
            exclude,
            into,
            from,
            lateral_views,
            prewhere,
            selection: _,
            connect_by,
            group_by: _,
            cluster_by,
            distribute_by,
            sort_by,
            having: _,
            named_window: _,
            qualify,
            window_before_qualify: _,
            value_table_mode,
            flavor: _,
        } = select;
        if into.is_some() {
            return stop(not_read_only(
                "SELECT INTO writes a new table or variable, so it is not a read.",
            ));
        }
        if top.is_some()
            || exclude.is_some()
            || !lateral_views.is_empty()
            || prewhere.is_some()
            || !connect_by.is_empty()
            || !cluster_by.is_empty()
            || !distribute_by.is_empty()
            || !sort_by.is_empty()
            || qualify.is_some()
            || value_table_mode.is_some()
        {
            return stop(not_understood(
                "This SELECT uses a clause that is not supported.",
            ));
        }
        for item in projection {
            match item {
                SelectItem::UnnamedExpr(_)
                | SelectItem::ExprWithAlias { .. }
                | SelectItem::ExprWithAliases { .. } => {}
                SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(..) => self.star(),
            }
        }
        for from in from {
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
            // The name is checked as a relation when the walk reaches it.
            TableFactor::Table { args: None, .. } => ControlFlow::Continue(()),
            TableFactor::Table {
                name,
                args: Some(_),
                ..
            } => {
                self.function_names.insert(node_key(name));
                self.table_function(name)
            }
            TableFactor::Function { name, .. } => self.table_function(name),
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

    fn pre_visit_relation(&mut self, relation: &ObjectName) -> Flow {
        if self.function_names.remove(&node_key(relation)) {
            return ControlFlow::Continue(());
        }
        self.base_table(relation)
    }

    fn pre_visit_order_by_expr(&mut self, order: &OrderByExpr) -> Flow {
        if matches!(order.options.sort, Some(OrderBySort::Using(_))) || order.with_fill.is_some() {
            return stop(not_understood(
                "ORDER BY with USING or WITH FILL is not supported.",
            ));
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> Flow {
        match expr {
            Expr::Identifier(ident) => {
                let is_output = self.outputs.contains(&node_key(expr));
                let name = ident.value.to_lowercase();
                let is_word = ident.quote_style.is_none()
                    && DialectRules::of(self.dialect).reveals_session(&name);
                if is_output && !is_word {
                    return ControlFlow::Continue(());
                }
                return self.column(std::slice::from_ref(ident));
            }
            Expr::CompoundIdentifier(parts) => return self.column(parts),
            Expr::In {
                target: InTarget::Table { name, args },
                ..
            } => {
                // SQLite reads `x IN table` as a subquery over every column of the table.
                self.star();
                if args.is_some() {
                    self.function_names.insert(node_key(name));
                    return self.table_function(name);
                }
            }
            Expr::In {
                target: InTarget::Unnest(_),
                ..
            } => return stop(not_understood("IN UNNEST is not supported.")),
            Expr::In {
                target: InTarget::List(_) | InTarget::Subquery(_),
                ..
            } => {}
            Expr::MatchAgainst { columns, .. } => {
                for name in columns {
                    let Some(parts) = plain_parts(name) else {
                        return stop(not_understood("A column name is not a plain identifier."));
                    };
                    let parts: Vec<Ident> = parts.into_iter().cloned().collect();
                    self.column(&parts)?;
                }
            }
            Expr::Like { .. } => return self.operator_function("like"),
            Expr::RLike { regexp, .. } => {
                return self.operator_function(if *regexp { "regexp" } else { "rlike" });
            }
            Expr::Wildcard(_) | Expr::QualifiedWildcard(..) => self.star(),
            Expr::Function(function) => return self.function(function),
            Expr::Cast { data_type, .. } => return self.data_type(data_type),
            Expr::Convert {
                data_type: Some(data_type),
                ..
            } => return self.data_type(data_type),
            Expr::TypedString(typed) => return self.data_type(&typed.data_type),
            Expr::BinaryOp { op, .. } => return self.operator(op),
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
            | Expr::Between { .. }
            | Expr::ILike { .. }
            | Expr::SimilarTo { .. }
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
            | Expr::MemberOf(_) => {}
            _ => return stop(not_understood("This expression is not supported.")),
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_value(&mut self, value: &ValueWithSpan) -> Flow {
        let Value::Placeholder(text) = &value.value else {
            return ControlFlow::Continue(());
        };
        if DialectRules::of(self.dialect).is_positional_placeholder(text) {
            ControlFlow::Continue(())
        } else {
            stop(not_understood(
                "Named parameters are not supported. Use positional parameters instead.",
            ))
        }
    }
}
