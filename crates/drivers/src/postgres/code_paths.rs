//! Code that runs on a plain read without its name being in the statement.
//!
//! The SQL check and the name check in [`super::shadow`] see what the statement spells. Some
//! functions run because of what the statement touches: an operator, a cast, a domain's
//! constraint, a row-level security policy. Which of them a statement
//! uses depends on the types and tables it reaches, and a function that reads a table and undoes
//! its step leaves no lock for the table check. So the whole database is judged: if any of these
//! reaches a function that is neither built in nor part of an extension, it is not a database for
//! agents.
//!
//! What counts as built in is a function in `pg_catalog` or `information_schema`, and functions the
//! server wrote itself for a type, such as the cast from a range type to its multirange type.
//! Extension members are left out because installing an extension needs rights that an agent's
//! account must not have.
//!
//! Covered: operators in the connection's schema (the only schema besides `pg_catalog` that the
//! search path reaches), every cast, domain constraints, row-level security policies, and the canonical and difference functions of range types.
//!
//! Virtual generated columns (PostgreSQL 18) cannot call a user-defined function: the server
//! refuses to create one, so there is nothing to find.
//!
//! Not covered: view bodies, which are as trustworthy as their author (documented in
//! `docs/server-engines.md`); input, output and comparison functions of base types, which only a
//! superuser can create because they are compiled code; column defaults and triggers, which a read
//! does not run; collations, which choose a library and not user code.

/// The reason people are shown.
pub(super) const REASON: &str =
    "This database has operators, casts, domains or policies that run functions of its own.";

fn is_member(class: &str, alias: &str, kinds: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM pg_catalog.pg_depend m WHERE m.classid = '{class}'::pg_catalog.regclass \
         AND m.objid = {alias}.oid AND m.deptype IN ({kinds}))"
    )
}

/// A function of the database's own making.
fn foreign_function(function: &str, namespace: &str) -> String {
    format!(
        "({namespace}.nspname NOT IN ('pg_catalog', 'information_schema') AND NOT {})",
        is_member("pg_proc", function, "'e', 'i'")
    )
}

/// A SQL boolean expression, true when an object calls a function or an operator of the database's
/// own making. The objects are the `owner` rows of `from` that pass `filter`, and what they call is
/// found through the dependencies the server records for them.
pub(super) fn calls_own_code(class: &str, owner: &str, from: &str, filter: &str) -> String {
    format!(
        "(EXISTS (SELECT 1 FROM {from} \
                 JOIN pg_catalog.pg_depend d ON d.classid = '{class}'::pg_catalog.regclass AND d.objid = {owner}.oid \
                 JOIN pg_catalog.pg_proc p ON d.refclassid = 'pg_catalog.pg_proc'::pg_catalog.regclass AND p.oid = d.refobjid \
                 JOIN pg_catalog.pg_namespace f ON f.oid = p.pronamespace \
                 WHERE {filter} AND {}) \
         OR EXISTS (SELECT 1 FROM {from} \
                 JOIN pg_catalog.pg_depend d ON d.classid = '{class}'::pg_catalog.regclass AND d.objid = {owner}.oid \
                 JOIN pg_catalog.pg_operator o ON d.refclassid = 'pg_catalog.pg_operator'::pg_catalog.regclass AND o.oid = d.refobjid \
                 JOIN pg_catalog.pg_proc p ON p.oid = o.oprcode \
                 JOIN pg_catalog.pg_namespace f ON f.oid = p.pronamespace \
                 WHERE {filter} AND {} AND NOT {}))",
        foreign_function("p", "f"),
        foreign_function("p", "f"),
        is_member("pg_operator", "o", "'e'"),
    )
}

/// A SQL boolean expression, true when such code exists. `schema` is the SQL text of the
/// connection's schema name, such as `$1::text`.
pub(super) fn expression(schema: &str) -> String {
    format!(
        "(EXISTS (SELECT 1 FROM pg_catalog.pg_operator o \
                  JOIN pg_catalog.pg_namespace s ON s.oid = o.oprnamespace \
                  JOIN pg_catalog.pg_proc p ON p.oid = o.oprcode \
                  JOIN pg_catalog.pg_namespace f ON f.oid = p.pronamespace \
                  WHERE s.nspname = {schema} AND {} AND NOT {}) \
          OR EXISTS (SELECT 1 FROM pg_catalog.pg_cast c \
                  JOIN pg_catalog.pg_proc p ON p.oid = c.castfunc \
                  JOIN pg_catalog.pg_namespace f ON f.oid = p.pronamespace \
                  WHERE {} AND NOT {}) \
          OR EXISTS (SELECT 1 FROM pg_catalog.pg_range r \
                  JOIN pg_catalog.pg_proc p ON p.oid IN (r.rngcanonical, r.rngsubdiff) \
                  JOIN pg_catalog.pg_namespace f ON f.oid = p.pronamespace \
                  WHERE {}) \
          OR {} OR {})",
        foreign_function("p", "f"),
        is_member("pg_operator", "o", "'e'"),
        foreign_function("p", "f"),
        is_member("pg_cast", "c", "'e'"),
        foreign_function("p", "f"),
        calls_own_code(
            "pg_constraint",
            "c",
            "pg_catalog.pg_constraint c",
            "c.contypid <> 0"
        ),
        calls_own_code("pg_policy", "pol", "pg_catalog.pg_policy pol", "true"),
    )
}
