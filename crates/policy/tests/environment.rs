use mirno_contracts::{Environment, Permission};
use mirno_policy::EnvironmentRules;

const ALL: [Environment; 5] = [
    Environment::Local,
    Environment::Sandbox,
    Environment::ProductionDump,
    Environment::Production,
    Environment::Unclassified,
];

#[test]
fn only_a_local_database_is_granted_without_asking() {
    for environment in ALL {
        assert_eq!(
            EnvironmentRules::of(environment).grants_local_agents,
            environment == Environment::Local,
            "{environment:?}"
        );
    }
}

#[test]
fn only_a_local_database_may_be_read_without_asking() {
    for environment in ALL {
        assert_eq!(
            EnvironmentRules::of(environment).may_read_without_asking,
            environment == Environment::Local,
            "{environment:?}"
        );
    }
}

#[test]
fn no_account_is_made_where_the_rules_of_production_apply() {
    for environment in ALL {
        let rules = EnvironmentRules::of(environment);
        assert_eq!(
            rules.makes_accounts, !rules.production_like,
            "{environment:?}"
        );
    }
}

#[test]
fn only_a_local_database_is_asked_for_once_in_a_conversation() {
    for environment in ALL {
        assert_eq!(
            EnvironmentRules::of(environment).asks_once_per_conversation,
            environment == Environment::Local,
            "{environment:?}"
        );
    }
}

#[test]
fn values_from_production_never_stay_on_disk() {
    for environment in ALL {
        let holds_real_data = !matches!(environment, Environment::Local | Environment::Sandbox);
        assert_eq!(
            EnvironmentRules::of(environment).keeps_values,
            !holds_real_data,
            "{environment:?}"
        );
    }
}

#[test]
fn an_unclassified_database_is_treated_at_least_as_strictly_as_production() {
    let production = EnvironmentRules::of(Environment::Production);
    let unclassified = EnvironmentRules::of(Environment::Unclassified);
    assert_eq!(production.permission, Permission::ReadOnly);
    assert_eq!(unclassified.permission, Permission::Restricted);
    assert!(production.production_like && unclassified.production_like);
}

/// The windows tell a strict environment by its permission.
#[test]
fn only_strict_environments_are_not_open_for_changes_by_label() {
    for environment in ALL {
        let rules = EnvironmentRules::of(environment);
        let is_open = rules.permission == Permission::ReviewChanges;
        assert_eq!(rules.production_like, !is_open, "{environment:?}");
        assert_eq!(rules.reviews_in_window, !is_open, "{environment:?}");
    }
}
