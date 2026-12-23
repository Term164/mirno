//! Stdio MCP adapter for agent hosts.
//!
//! Started by Mirno for an agent, or by a program a person paired, it offers the tools of the
//! running app over a private link. Without a key every tool answers `APP_NOT_RUNNING`. `--demo` serves synthetic Lumen
//! data built into the binary, labelled "Sample data", to prove that the view renders in a host.

pub mod backend;
pub mod demo;
pub mod linked;
pub mod payload;
pub mod server;
pub mod source;
pub mod tools;
pub mod view;
