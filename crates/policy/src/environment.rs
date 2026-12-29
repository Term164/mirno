//! What each environment allows. Every rule that depends on the environment is read from here.

use mirno_contracts::{Environment, Permission};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnvironmentRules {
    /// The label people see. It describes the reading connection. A change is written by a
    /// connection of its own, opened after a person approved it, in every environment.
    pub permission: Permission,
    /// Bound values may stay on disk with the queries they belong to.
    pub keeps_values: bool,
    /// An agent that stays on this device may read without a person being asked.
    pub grants_local_agents: bool,
    /// An agent asks once in a conversation, for reads of every table. Restricted columns and the
    /// end of the grant hold as always.
    pub asks_once_per_conversation: bool,
    /// The person may let agents in Mirno read without a question, also one whose provider gets the
    /// rows. It is chosen for each connection and needs a trusted confirmation.
    pub may_read_without_asking: bool,
    /// Mirno makes its own accounts on the server when the person asks for it. Elsewhere a database
    /// administrator runs the script.
    pub makes_accounts: bool,
    /// The strictest production rules apply. Leaving them needs a trusted confirmation.
    pub production_like: bool,
    /// The person may let a new copy of a database take the place of the known one.
    pub may_follow_replaced: bool,
    /// Mirno adds and deletes rows there. Everywhere else it only updates them, until tests of its
    /// own show the same safety for production.
    pub adds_and_deletes_rows: bool,
    /// A change is looked at in a window of its own before the system dialog asks. Without it the
    /// dialog follows at once. The dialog itself is never left out.
    pub reviews_in_window: bool,
}

impl EnvironmentRules {
    #[must_use]
    pub fn of(environment: Environment) -> Self {
        let open = Self {
            permission: Permission::ReviewChanges,
            keeps_values: true,
            grants_local_agents: false,
            asks_once_per_conversation: false,
            may_read_without_asking: false,
            makes_accounts: true,
            may_follow_replaced: true,
            adds_and_deletes_rows: false,
            production_like: false,
            reviews_in_window: false,
        };
        match environment {
            Environment::Local => Self {
                grants_local_agents: true,
                asks_once_per_conversation: true,
                may_read_without_asking: true,
                adds_and_deletes_rows: true,
                ..open
            },
            Environment::Sandbox => open,
            // The rows are production's, the server is not.
            Environment::ProductionDump => Self {
                keeps_values: false,
                ..open
            },
            Environment::Production => Self {
                permission: Permission::ReadOnly,
                keeps_values: false,
                grants_local_agents: false,
                asks_once_per_conversation: false,
                may_read_without_asking: false,
                makes_accounts: false,
                may_follow_replaced: false,
                adds_and_deletes_rows: false,
                production_like: true,
                reviews_in_window: true,
            },
            Environment::Unclassified => Self {
                permission: Permission::Restricted,
                keeps_values: false,
                grants_local_agents: false,
                asks_once_per_conversation: false,
                may_read_without_asking: false,
                makes_accounts: false,
                may_follow_replaced: false,
                adds_and_deletes_rows: false,
                production_like: true,
                reviews_in_window: true,
            },
        }
    }
}
