use super::*;
use crate::DeniedColumn;

fn info(schema: &str, name: &str, kind: char, direct: bool) -> Info {
    Info {
        schema: schema.to_owned(),
        name: name.to_owned(),
        kind: RelKind::from_char(kind),
        direct,
    }
}

fn table(name: &str) -> mirno_contracts::TableRef {
    mirno_contracts::TableRef {
        schema: "core".to_owned(),
        name: name.to_owned(),
    }
}

/// 1 accounts (table), 2 its index, 3 its toast table, 4 the toast index, 5 events,
/// 6 a view over events, 7 pg_class, 8 pg_locks, 9 a partition of 10, 10 a partitioned table.
fn world(locked: &[i64]) -> Locks {
    let mut locks = Locks::default();
    for (oid, i) in [
        (1, info("core", "accounts", 'r', true)),
        (2, info("core", "accounts_pkey", 'i', true)),
        (3, info("pg_toast", "pg_toast_1", 't', false)),
        (4, info("pg_toast", "pg_toast_1_index", 'i', false)),
        (5, info("core", "events", 'r', false)),
        (6, info("core", "recent_events", 'v', true)),
        (7, info("pg_catalog", "pg_class", 'r', true)),
        (8, info("pg_catalog", "pg_locks", 'v', true)),
        (9, info("core", "metrics_2026", 'r', true)),
        (10, info("core", "metrics", 'p', true)),
    ] {
        locks.info.insert(oid, i);
    }
    for (child, parent, edge) in [
        (2, 1, Edge::Index),
        (3, 1, Edge::Toast),
        (4, 3, Edge::Index),
        (9, 10, Edge::Partition),
    ] {
        locks.parents.entry(child).or_default().push((parent, edge));
    }
    locks.locked = locked.to_vec();
    locks
}

fn scope(tables: Option<&[&str]>) -> ReadScope {
    ReadScope {
        tables: tables.map(|t| t.iter().map(|n| table(n)).collect()),
        denied_columns: Vec::new(),
    }
}

fn refused(locks: &Locks, scope: &ReadScope) -> Option<(String, bool)> {
    match compare(locks, scope) {
        Ok(()) => None,
        Err(Failure::Refused {
            error,
            only_catalogs,
        }) => Some((error.message, only_catalogs)),
        Err(Failure::Unavailable(error)) => panic!("{error}"),
    }
}

#[test]
fn an_open_scope_allows_ordinary_relations_and_their_indexes_and_toast() {
    let open = scope(None);
    assert!(refused(&world(&[1, 2, 3, 4, 5, 6]), &open).is_none());
    assert!(refused(&world(&[]), &open).is_none());
}

#[test]
fn system_catalogs_are_refused_including_the_lock_list() {
    let open = scope(None);
    let (message, only) = refused(&world(&[1, 7]), &open).expect("refused");
    assert_eq!(message, "Reading system tables is not allowed here.");
    assert!(only);
    assert!(refused(&world(&[8]), &open).is_some());
}

#[test]
fn a_listed_scope_allows_listed_tables_and_what_belongs_to_them() {
    let only = scope(Some(&["accounts", "metrics"]));
    assert!(refused(&world(&[1, 2, 3, 4]), &only).is_none());
    // A partition is allowed through its parent, and refused without it.
    assert!(refused(&world(&[9, 10]), &only).is_none());
    assert!(refused(&world(&[9]), &only).is_none());
    let narrow = scope(Some(&["accounts"]));
    let (message, only) = refused(&world(&[1, 9]), &narrow).expect("refused");
    assert_eq!(
        message,
        "Reading table core.metrics_2026 is not allowed here."
    );
    assert!(!only);
    let (message, _) = refused(&world(&[5]), &narrow).expect("refused");
    assert!(message.contains("core.events"));
    // An index or TOAST table is judged by its table, so a table outside the list takes its
    // index with it.
    assert!(refused(&world(&[2]), &scope(Some(&["events"]))).is_some());
}

#[test]
fn a_table_behind_a_granted_view_passes_only_when_the_account_cannot_read_it_directly() {
    let granted = scope(Some(&["recent_events"]));
    // events: not readable directly, and the granted view is locked too.
    assert!(refused(&world(&[5, 6]), &granted).is_none());
    // Without the view among the locks the table is a plain outsider.
    assert!(refused(&world(&[5]), &granted).is_some());
    // accounts is readable directly, so the view does not carry it.
    assert!(refused(&world(&[1, 6]), &granted).is_some());
    // An unlisted view carries nothing.
    assert!(refused(&world(&[5, 6]), &scope(Some(&["accounts"]))).is_some());
}

#[test]
fn an_unknown_relation_is_never_a_pass() {
    let mut locks = world(&[1]);
    locks.locked.push(99);
    assert!(matches!(
        compare(&locks, &scope(None)),
        Err(Failure::Unavailable(_))
    ));
    let mut odd = world(&[1]);
    odd.info.insert(1, info("core", "accounts", 'x', true));
    assert!(refused(&odd, &scope(None)).is_some());
}

fn named(table: Option<&str>, column: &str) -> DeniedColumn {
    DeniedColumn {
        table: table.map(self::table),
        column: column.to_owned(),
    }
}

fn scope_with(denied: Vec<DeniedColumn>) -> ReadScope {
    ReadScope {
        tables: None,
        denied_columns: denied,
    }
}

fn pair(relation: i64, column: &str) -> Candidate {
    Candidate {
        relation,
        column: column.to_owned(),
    }
}

#[test]
fn a_denial_with_a_table_covers_that_table_and_its_partitions() {
    let denied = scope_with(vec![
        named(Some("accounts"), "recovery_code"),
        named(Some("metrics"), "secret"),
    ]);
    let found = |locked: &[i64]| candidates(&world(locked), &denied).expect("candidates");
    assert_eq!(found(&[1, 2]), [pair(1, "recovery_code")]);
    // A partition read on its own carries the denial of the table it belongs to, and the
    // table above it is judged too, because that is where PostgreSQL checks privileges.
    assert_eq!(found(&[9]), [pair(9, "secret"), pair(10, "secret")]);
    assert!(found(&[5]).is_empty());
}

#[test]
fn a_denial_without_a_table_covers_every_relation_that_may_have_the_column() {
    let denied = scope_with(vec![named(None, "ssn")]);
    assert_eq!(
        candidates(&world(&[1, 5, 6, 2]), &denied).expect("candidates"),
        [pair(1, "ssn"), pair(5, "ssn"), pair(6, "ssn")],
        "tables and views, never indexes"
    );
}

/// 20 is the top of a chain 21 <- 22 <- 23 of ordinary inheritance, 24 a partition of 22.
fn chain() -> Locks {
    let mut locks = world(&[]);
    for (oid, name, kind) in [
        (20, "top", 'r'),
        (21, "mid", 'r'),
        (22, "leaf", 'r'),
        (23, "part", 'r'),
    ] {
        locks.info.insert(oid, info("core", name, kind, true));
    }
    locks
        .parents
        .entry(21)
        .or_default()
        .push((20, Edge::Inherit));
    locks
        .parents
        .entry(22)
        .or_default()
        .push((21, Edge::Inherit));
    locks
        .parents
        .entry(23)
        .or_default()
        .push((22, Edge::Partition));
    locks
}

#[test]
fn a_denial_on_a_child_is_judged_on_every_table_above_it() {
    let mut locks = chain();
    locks.locked = vec![22];
    let denied = scope_with(vec![named(Some("leaf"), "secret")]);
    assert_eq!(
        candidates(&locks, &denied).expect("candidates"),
        [pair(22, "secret"), pair(21, "secret"), pair(20, "secret")]
    );
    // Through two levels and a partition.
    locks.locked = vec![23];
    let denied = scope_with(vec![named(Some("part"), "secret")]);
    let found = candidates(&locks, &denied).expect("candidates");
    assert_eq!(found.len(), 4, "{found:?}");
    // Inheritance does not widen what a grant allows: only partitions count for that.
    assert_eq!(locks.with_partition_ancestors(23), [23, 22]);
    assert_eq!(
        locks.all_ancestors(23).expect("ancestors"),
        [23, 22, 21, 20]
    );
}

#[test]
fn a_hierarchy_larger_than_the_cap_is_refused_not_cut_short() {
    let mut locks = Locks::default();
    for oid in 1..=(limits::MAX_HIERARCHY as i64 + 5) {
        locks
            .info
            .insert(oid, info("core", &format!("t{oid}"), 'r', true));
        if oid > 1 {
            locks
                .parents
                .entry(oid - 1)
                .or_default()
                .push((oid, Edge::Inherit));
        }
    }
    locks.locked = vec![1];
    let denied = scope_with(vec![named(None, "secret")]);
    assert!(matches!(
        candidates(&locks, &denied),
        Err(Failure::Refused { .. })
    ));
    assert!(locks.all_ancestors(1).is_none());
}

fn attribute(relation: i64, name: &str, number: i32, readable: bool) -> Attribute {
    Attribute {
        relation,
        name: name.to_owned(),
        number,
        readable,
        generated: false,
        depends: vec![],
    }
}

#[test]
fn duplicates_go_only_when_exactly_equal_and_matching_is_done_here() {
    let mut locks = world(&[1]);
    locks.info.insert(1, info("core", "accounts", 'r', true));
    let denied = scope_with(vec![
        named(None, "\u{c9}COLE"),
        named(None, "\u{e9}cole"),
        named(None, "\u{e9}cole"),
    ]);
    let found = candidates(&locks, &denied).expect("candidates");
    assert_eq!(found, [pair(1, "\u{c9}COLE"), pair(1, "\u{e9}cole")]);
    // Whatever the database's locale does to the names, the match is made here.
    let attributes = [
        attribute(1, "\u{e9}cole", 2, false),
        attribute(1, "id", 1, true),
    ];
    let present = match_denied(&found, &attributes);
    assert_eq!(present.len(), 1);
    assert_eq!(present[0].column, "\u{e9}cole");
    assert!(!present[0].readable);
}

#[test]
fn a_generated_column_with_no_recorded_source_counts_as_computed_from_the_denied_one() {
    let mut unknown = attribute(1, "shout", 3, true);
    unknown.generated = true;
    let mut other = attribute(1, "doubled", 4, true);
    other.generated = true;
    other.depends = vec![1];
    let attributes = [attribute(1, "ssn", 2, false), unknown, other];
    let present = match_denied(&[pair(1, "ssn")], &attributes);
    assert_eq!(present[0].generated, ["shout"]);
}

#[test]
fn a_readable_column_computed_from_a_denied_one_is_found() {
    let mut computed = attribute(1, "shout", 3, true);
    computed.generated = true;
    computed.depends = vec![2];
    let attributes = [attribute(1, "ssn", 2, false), computed];
    let present = match_denied(&[pair(1, "SSN")], &attributes);
    assert_eq!(present[0].generated, ["shout"]);
}

#[test]
fn denied_names_match_without_regard_to_case_and_grants_do_not() {
    let mut locks = world(&[1]);
    locks.info.insert(1, info("core", "Accounts", 'r', true));
    let denied = scope_with(vec![DeniedColumn {
        table: Some(mirno_contracts::TableRef {
            schema: "CORE".to_owned(),
            name: "accounts".to_owned(),
        }),
        column: "SSN".to_owned(),
    }]);
    assert_eq!(
        candidates(&locks, &denied).expect("candidates"),
        [pair(1, "SSN")]
    );
    // A grant for "Accounts" is not one for "accounts".
    let granted = scope(Some(&["accounts"]));
    assert!(refused(&locks, &granted).is_some());
    assert!(refused(&locks, &scope(Some(&["Accounts"]))).is_none());
}

fn present(relation: i64, column: &str, readable: bool, generated: &[&str]) -> Present {
    Present {
        relation,
        column: column.to_owned(),
        readable,
        generated: generated.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[test]
fn a_denied_column_that_does_not_exist_on_what_was_touched_refuses_nothing() {
    // The server found no such column on any locked relation, so nothing is "present", not even
    // with a view among the locks.
    assert!(judge(&world(&[1, 6]), &[]).is_ok());
    assert!(judge(&world(&[1]), &[]).is_ok());
}

#[test]
fn a_column_that_exists_and_cannot_be_read_still_counts_for_views() {
    let hidden = [present(1, "recovery_code", false, &[])];
    assert!(judge(&world(&[1]), &hidden).is_ok());
    let error = judge(&world(&[1, 6]), &hidden).expect_err("view");
    let Failure::Refused { error, .. } = error else {
        panic!("refused expected");
    };
    assert!(error.message.contains("view"), "{error:?}");
}

#[test]
fn a_readable_or_derived_denied_column_is_refused() {
    let readable = [present(1, "recovery_code", true, &[])];
    assert!(judge(&world(&[1]), &readable).is_err());
    let derived = [present(1, "recovery_code", false, &["upper_code"])];
    assert!(judge(&world(&[1]), &derived).is_err());
    assert!(judge(&world(&[1]), &[present(1, "recovery_code", false, &[])]).is_ok());
}

/// The first generated column is named whole, even when its name holds a comma.
#[test]
fn a_generated_column_with_a_comma_in_its_name_is_named_whole() {
    let derived = [present(1, "code", false, &["a,b", "c"])];
    let Err(Failure::Refused { error, .. }) = judge(&world(&[1]), &derived) else {
        panic!("a derived column is refused");
    };
    assert!(
        error.message.contains(".a,b that is computed"),
        "{}",
        error.message
    );
}

#[test]
fn matviews_and_foreign_tables_are_refused_while_columns_are_restricted() {
    let mut locks = world(&[5]);
    locks.info.insert(11, info("core", "snapshot", 'm', true));
    locks.locked.push(11);
    assert!(judge(&locks, &[]).is_err());
}
