//! A program of a test on Windows: it gives the script that is at the end of its own file to the shell of Git, with
//! its own arguments. The tests build it themselves.

use std::{
    env, fs,
    io::{stderr, stdout},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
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
    // A variable has room for 32 KB, and a test makes a program large with what it does not do.
    let script: Vec<_> = script.lines().filter(|line| !line.trim_start().starts_with("# ")).collect();
    // The tools of a shell first: Windows has a `find` and a `sort` of its own, which do something else.
    let tools = Path::new(SHELL).parent().unwrap().to_path_buf();
    let folders = env::var_os("PATH").unwrap_or_default();
    let folders = env::join_paths([tools].into_iter().chain(env::split_paths(&folders))).unwrap();
    // In the environment nothing of it changes. On its command line the shell of Git takes `/run` for a path and writes
    // another in its place, and `HEAD^{commit}` for a list of one.
    let quoted = |word: std::ffi::OsString| format!("'{}'", word.to_string_lossy().replace('\'', r"'\''"));
    let words: Vec<_> = env::args_os().skip(1).map(quoted).collect();
    let start = r#"eval "set -- $PLAYED_WORDS"; play=$PLAYED; unset PLAYED PLAYED_WORDS; eval "$play""#;
    let mut command = Command::new(SHELL);
    command.arg("-c").arg(start).arg(own.with_extension(""));
    command.env("PLAYED", script.join("\n")).env("PLAYED_WORDS", words.join(" "));
    // What it starts has the same words again.
    command.env("PATH", folders).env("MSYS_NO_PATHCONV", "1").env("MSYS2_ARG_CONV_EXCL", "*");
    // The shell alone has its output, once: as it is given, a second one would come with it that no script can close.
    let given = [stdout().as_raw_handle(), stderr().as_raw_handle()];
    // SAFETY: nothing is said here any more.
    let given = given.map(|handle| unsafe { OwnedHandle::from_raw_handle(handle) });
    let [output, errors] = given.each_ref().map(|handle| handle.try_clone().unwrap());
    drop(given);
    let mut shell = command.stdout(output).stderr(errors).spawn().unwrap();
    drop(command);
    exit(shell.wait().unwrap().code().unwrap_or(1));
}
