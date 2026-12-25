//! Turns what the person typed about secrets into a plan, and runs the plan against the
//! operating system's credential store.
//!
//! A secret exists in three places only: the setup request while it is handled, the credential
//! store, and the in-memory [`Credentials`] of a runtime that needs it to connect. It is never
//! put into a record, a log line, an audit event or an error.

mod keep;
mod plan;

pub(crate) use plan::{SecretPlan, logins, resolve_secrets, states_view};
