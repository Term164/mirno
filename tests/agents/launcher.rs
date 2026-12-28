//! Windows starts no script by itself. This program stands in the place of an agent there, and runs
//! the script with its name that lies beside it.

use std::{env, process};

fn main() {
    let script = env::current_exe().unwrap().with_extension("mjs");
    let mut node = process::Command::new(env!("MIRNO_TEST_NODE"));
    let ended = node.arg(script).args(env::args_os().skip(1)).status();
    process::exit(ended.ok().and_then(|ended| ended.code()).unwrap_or(1));
}
