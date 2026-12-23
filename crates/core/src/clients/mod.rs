//! Programs a person paired with Mirno: an editor, an agent of its own, a script.
//!
//! Pairing gives a program a key to the private link and nothing else. Every connection made with
//! it is a caller of its own that starts without access. It sees the connections of one project,
//! asks for the rest like any agent, and loses all of it when it leaves.

mod pair;
mod session;
