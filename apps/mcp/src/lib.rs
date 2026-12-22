//! Stdio MCP adapter for agent hosts.
//!
//! In this milestone the desktop service cannot be reached, so every tool answers with
//! `APP_NOT_RUNNING`. `--demo` serves synthetic Lumen data built into the binary, labelled
//! "Sample data", to prove that the view renders in a host.

pub mod backend;
pub mod demo;
pub mod payload;
pub mod server;
pub mod tools;
pub mod view;
