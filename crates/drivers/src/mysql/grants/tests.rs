use super::*;

fn assess_text(lines: &[&str]) -> (Rights, Option<Violation>) {
    let mut parsed = Vec::new();
    let mut complete = true;
    for line in lines {
        match parse_line(line) {
            Some(line) => parsed.push(line),
            None => complete = false,
        }
    }
    assess(&parsed, complete)
}

const LOCKS: &str = "GRANT SELECT ON `performance_schema`.`metadata_locks` TO `r`@`%`";

#[test]
fn schema_names_in_grants_follow_the_partial_revokes_setting() {
    let names = Names::from_variable(0).expect("names");
    let lines = [
        "GRANT SELECT ON `a\\_b`.* TO `r`@`%`",
        "GRANT SELECT ON `plain`.* TO `r`@`%`",
        "GRANT SELECT ON `c_d`.* TO `r`@`%`",
        LOCKS,
    ];
    let parsed = |setting: Option<bool>| {
        let (rights, _) = assess_text(&lines);
        rights
            .clone()
            .with_active(rights)
            .with_partial_revokes(setting)
            .proven(names)
    };
    // Off: the escape is removed and a bare underscore is a wildcard.
    let off = parsed(Some(false));
    assert!(off.reads_whole_table("a_b", "t"));
    assert!(!off.reads_whole_table("a\\_b", "t"));
    assert!(off.reads_whole_table("plain", "t"));
    assert!(!off.reads_whole_table("c_d", "t"));
    // On: the name is taken as written, so `a\_b` is a schema with a backslash in it.
    let on = parsed(Some(true));
    assert!(!on.reads_whole_table("a_b", "t"));
    assert!(on.reads_whole_table("a\\_b", "t"));
    assert!(on.reads_whole_table("plain", "t"));
    assert!(on.reads_whole_table("c_d", "t"));
    // Not known: anything that either reading could change proves nothing.
    let unknown = parsed(None);
    assert!(!unknown.reads_whole_table("a_b", "t"));
    assert!(!unknown.reads_whole_table("a\\_b", "t"));
    assert!(!unknown.reads_whole_table("c_d", "t"));
    assert!(unknown.reads_whole_table("plain", "t"));
}

#[test]
fn the_lock_list_grant_must_name_the_table_exactly() {
    let (rights, violation) = assess_text(&[LOCKS]);
    assert!(rights.can_read_lock_list());
    assert_eq!(violation, None);
    let (rights, violation) =
        assess_text(&["GRANT SELECT ON `Performance_Schema`.`Metadata_Locks` TO `r`@`%`"]);
    assert!(!rights.can_read_lock_list());
    assert_eq!(violation, Some(Violation::SystemSchema));
}

#[test]
fn an_escaped_schema_name_is_still_a_system_schema() {
    for schema in [
        "performance\\_schema",
        "information\\_schema",
        "PERFORMANCE\\_SCHEMA",
        "mysql",
        "sys",
        "perf%",
        "performance_schem_",
    ] {
        let line = format!("GRANT SELECT ON `{schema}`.* TO `r`@`%`");
        let (_, violation) = assess_text(&[&line, LOCKS]);
        assert_eq!(violation, Some(Violation::SystemSchema), "{schema}");
    }
    // The escape alone is no reason to refuse a schema that is not a system one.
    let (_, violation) = assess_text(&["GRANT SELECT ON `my\\_app`.* TO `r`@`%`", LOCKS]);
    assert_eq!(violation, None);
    // A table-level grant names its schema literally.
    let (_, violation) = assess_text(&[
        "GRANT SELECT ON `performance_schema`.`threads` TO `r`@`%`",
        LOCKS,
    ]);
    assert_eq!(violation, Some(Violation::SystemSchema));
}

#[test]
fn the_fixture_reader_is_verified() {
    let (rights, violation) = assess_text(&[
        "GRANT USAGE ON *.* TO `r`@`%`",
        "GRANT SELECT (`country`, `id`) ON `app`.`accounts` TO `r`@`%`",
        "GRANT SELECT ON `app`.`events` TO `r`@`%`",
        LOCKS,
    ]);
    assert_eq!(violation, None);
    assert!(rights.can_read_lock_list());
    assert_eq!(
        rights.select_access("app", "accounts"),
        Access::Columns(vec!["country".to_owned(), "id".to_owned()])
    );
    assert_eq!(rights.select_access("app", "events"), Access::Full);
    assert_eq!(rights.select_access("app", "other"), Access::None);
}

#[test]
fn each_broken_rule_is_named() {
    let cases = [
        ("GRANT INSERT ON `app`.* TO `r`@`%`", Violation::ChangesData),
        (
            "GRANT SELECT, UPDATE (`a`) ON `app`.`t` TO `r`@`%`",
            Violation::ChangesData,
        ),
        (
            "GRANT ALL PRIVILEGES ON `app`.* TO `r`@`%`",
            Violation::ChangesData,
        ),
        ("GRANT FILE ON *.* TO `r`@`%`", Violation::Administrative),
        (
            "GRANT BINLOG_ADMIN ON *.* TO `r`@`%`",
            Violation::Administrative,
        ),
        ("GRANT SUPER ON *.* TO `r`@`%`", Violation::Administrative),
        ("GRANT SELECT ON *.* TO `r`@`%`", Violation::ReadsEverything),
        ("GRANT EXECUTE ON `app`.* TO `r`@`%`", Violation::RunsCode),
        (
            "GRANT SELECT ON `app`.* TO `r`@`%` WITH GRANT OPTION",
            Violation::GrantOption,
        ),
        (
            "GRANT USAGE ON *.* TO `r`@`%` WITH GRANT OPTION",
            Violation::GrantOption,
        ),
        ("GRANT PROXY ON ''@'' TO `r`@`%`", Violation::Proxy),
        (
            "GRANT SELECT ON `mysql`.* TO `r`@`%`",
            Violation::SystemSchema,
        ),
        (
            "GRANT SELECT ON `MySQL`.`user` TO `r`@`%`",
            Violation::SystemSchema,
        ),
        (
            "GRANT SELECT ON `sys`.* TO `r`@`%`",
            Violation::SystemSchema,
        ),
        (
            "GRANT SELECT ON `performance_schema`.* TO `r`@`%`",
            Violation::SystemSchema,
        ),
        (
            "GRANT SELECT ON `performance_schema`.`threads` TO `r`@`%`",
            Violation::SystemSchema,
        ),
        (
            "GRANT SELECT, INSERT ON `performance_schema`.`metadata_locks` TO `r`@`%`",
            Violation::SystemSchema,
        ),
        ("GRANT SELECT ON `%`.* TO `r`@`%`", Violation::SystemSchema),
        (
            "GRANT SELECT ON `_ysql`.* TO `r`@`%`",
            Violation::SystemSchema,
        ),
        (
            "GRANT SELECT ON `my%`.* TO `r`@`%`",
            Violation::SystemSchema,
        ),
        (
            "GRANT EXECUTE ON FUNCTION `app`.`f` TO `r`@`%`",
            Violation::NotRecognised,
        ),
        (
            "REVOKE SELECT ON `mysql`.* FROM `r`@`%`",
            Violation::NotRecognised,
        ),
        (
            "GRANT SELECT ON `app`.* TO `r`@`%` AS `root`@`%`",
            Violation::NotRecognised,
        ),
        (
            "GRANT SELECT ON `app`.* TO `r`@`%` garbage",
            Violation::NotRecognised,
        ),
        ("something else", Violation::NotRecognised),
        (
            "GRANT SELECT ON `app`.`t` TO `r`@`%` WITH GRANT",
            Violation::NotRecognised,
        ),
        (
            "GRANT `r2`@`%` TO `r`@`%` WITH ADMIN OPTION",
            Violation::GrantOption,
        ),
    ];
    for (line, expected) in cases {
        let (_, violation) = assess_text(&[line, LOCKS]);
        assert_eq!(violation, Some(expected), "{line}");
    }
    let (_, violation) = assess_text(&["GRANT SELECT ON `app`.* TO `r`@`%`"]);
    assert_eq!(violation, Some(Violation::NoLockList));
    let (_, violation) = assess_text(&[
        "GRANT SELECT ON `app`.* TO `r`@`%`",
        "GRANT SELECT (`a`) ON `performance_schema`.`metadata_locks` TO `r`@`%`",
    ]);
    assert!(violation.is_some());
}

#[test]
fn wildcard_schemas_are_allowed_unless_they_could_match_a_system_schema() {
    for line in [
        "GRANT SELECT ON `lumen\\_%`.* TO `r`@`%`",
        "GRANT SELECT, SHOW VIEW ON `app`.* TO `r`@`%`",
        "GRANT SELECT ON `tenant\\_1`.* TO `r`@`%`",
    ] {
        let (_, violation) = assess_text(&[line, LOCKS]);
        assert_eq!(violation, None, "{line}");
    }
    let (rights, _) = assess_text(&["GRANT SELECT ON `lumen\\_%`.* TO `r`@`%`", LOCKS]);
    assert_eq!(rights.select_access("lumen_prod", "t"), Access::Full);
    assert_eq!(rights.select_access("lumenXprod", "t"), Access::None);
    assert_eq!(rights.select_access("other", "t"), Access::None);
}

#[test]
fn identifiers_may_be_quoted_with_either_quote_and_contain_quotes_and_dots() {
    let line = parse_line("GRANT SELECT ON \"a.b\".\"t\"\"x\" TO \"r\"@\"%\"").expect("parse");
    assert_eq!(
        line,
        Line::Grant {
            privileges: vec![Privilege {
                name: "SELECT".to_owned(),
                columns: None
            }],
            object: Object::Table {
                schema: "a.b".to_owned(),
                table: "t\"x".to_owned()
            },
            grant_option: false
        }
    );
    let line = parse_line("GRANT SELECT (`a``b`) ON `d`.`t` TO `r`@`%`").expect("parse");
    assert!(matches!(
        line,
        Line::Grant { privileges, .. } if privileges[0].columns == Some(vec!["a`b".to_owned()])
    ));
}

#[test]
fn roles_are_read_and_unknown_rights_make_every_table_readable() {
    assert_eq!(
        parse_line("GRANT `analyst`@`%`, `ops`@`localhost` TO `r`@`%`"),
        Some(Line::Roles {
            roles: vec![
                Role {
                    name: "analyst".to_owned(),
                    host: "%".to_owned()
                },
                Role {
                    name: "ops".to_owned(),
                    host: "localhost".to_owned()
                }
            ],
            admin_option: false
        })
    );
    let (rights, violation) = assess_text(&["GRANT oops", LOCKS]);
    assert_eq!(violation, Some(Violation::NotRecognised));
    assert_eq!(rights.select_access("any", "table"), Access::Full);
}

#[test]
fn column_and_table_rights_combine_and_ignore_case() {
    let (rights, violation) = assess_text(&[
        "GRANT SELECT (`ID`) ON `App`.`Accounts` TO `r`@`%`",
        "GRANT SELECT (`name`, `id`) ON `app`.`accounts` TO `r`@`%`",
        LOCKS,
    ]);
    assert_eq!(violation, None);
    assert_eq!(
        rights.select_access("APP", "ACCOUNTS"),
        Access::Columns(vec!["ID".to_owned(), "name".to_owned()])
    );
}
