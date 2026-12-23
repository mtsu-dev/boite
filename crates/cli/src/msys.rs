//! What Git Bash did to the folders that were typed. It gives a program of Windows each word that looks like a folder
//! of its own as the folder of Windows that is meant: `/home/ada` arrives as `C:/Program Files/Git/home/ada`. That is
//! right for a folder of this machine, and wrong for one of the machine that `--machine` or `--core` names.

use std::{
    env::{self, split_paths, var_os},
    path::Path,
};

pub fn undone(typed: Vec<String>) -> Vec<String> {
    let is_elsewhere = typed.iter().any(|word| word == "--machine" || word == "--core");
    // Only this shell and those like it set the variable.
    let Some(root) = var_os("MSYSTEM").filter(|_| is_elsewhere).and_then(|_| root()) else { return typed };
    let places = [(root, ""), (slashed(&env::temp_dir()), "/tmp")];
    typed.into_iter().map(|word| as_typed(&word, &places).unwrap_or(word)).collect()
}

/// The folder of Windows that is `/` there: its library is in `/usr/bin`.
fn root() -> Option<String> {
    let mut folders = split_paths(&var_os("PATH")?).collect::<Vec<_>>().into_iter();
    let bin = folders.find(|folder| folder.join("msys-2.0.dll").is_file())?;
    bin.ancestors().nth(2).map(slashed)
}

fn slashed(folder: &Path) -> String {
    folder.to_string_lossy().replace('\\', "/").trim_end_matches('/').into()
}

fn as_typed(word: &str, places: &[(String, &str)]) -> Option<String> {
    places.iter().find_map(|(folder, own)| {
        let (start, rest) = word.split_at_checked(folder.len())?;
        let is_in = start.eq_ignore_ascii_case(folder) && rest.starts_with('/');
        is_in.then(|| format!("{own}{rest}"))
    })
}
