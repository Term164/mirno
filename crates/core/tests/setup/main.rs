//! Adding, checking, changing and removing connections through the setup window's requests.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

mod access_script;
mod accounts_document;
mod agents;
mod change_account;
mod changes;
mod check;
#[path = "../common/mod.rs"]
mod common;
mod contract_document;
mod created_accounts;
mod databases;
mod identity;
mod refusals;
mod removal;
mod replaced;
mod sample;
mod secrets;
mod support;
mod windows;
