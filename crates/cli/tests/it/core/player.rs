//! A program of a test on Windows: it gives the script that is at the end of its own file to the shell of Git, with
//! its own arguments. The tests build it themselves.

use std::{
    env, fs,
    path::Path,
    process::{Command, exit},
};

const SHELL: &str = env!("SHELL_OF_GIT");
const START: &[u8] = b"\n#!/bin/sh\n";

fn main() {
    let own = env::current_exe().unwrap();
    let file = fs::read(&own).unwrap();
    let start = file.windows(START.len()).rposition(|bytes| bytes == START).unwrap() + START.len();
    let script = std::str::from_utf8(&file[start..]).unwrap();
    // A command line has room for 32 KB, and a test makes a program large with what it does not do.
    let script: Vec<_> = script.lines().filter(|line| !line.trim_start().starts_with("# ")).collect();
    // The tools of a shell first: Windows has a `find` and a `sort` of its own, which do something else.
    let tools = Path::new(SHELL).parent().unwrap().to_path_buf();
    let folders = env::var_os("PATH").unwrap_or_default();
    let folders = env::join_paths([tools].into_iter().chain(env::split_paths(&folders))).unwrap();
    let mut command = Command::new(SHELL);
    command.arg("-c").arg(script.join("\n")).arg(own.with_extension("")).args(env::args_os().skip(1));
    // It takes an argument such as `/run` for a path, and would write another one in its place. In `HEAD^{commit}` it
    // sees a list of one.
    command.env("PATH", folders).env("MSYS_NO_PATHCONV", "1").env("MSYS2_ARG_CONV_EXCL", "*").env("MSYS", "noglob");
    exit(command.status().unwrap().code().unwrap_or(1));
}
