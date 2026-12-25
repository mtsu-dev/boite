//! The instruction files that Claude Code would read twice. It reads those of every folder from the one it works in up
//! to the root, and a worktree is often below its project, which has the same files as another branch has them.

use crate::order;
use std::{
    fs,
    path::{Path, PathBuf},
};

const FILES: [&str; 4] = ["AGENTS.md", "CLAUDE.md", "CLAUDE.local.md", ".claude/CLAUDE.md"];
const RULES: &str = ".claude/rules";
/// How many rules of a project are looked at.
const MOST: usize = 200;

/// Those of the project, when `folder` is in one of its worktrees and that one has them too. One that only the project
/// has is read there.
pub fn repeated(folder: &Path) -> Vec<String> {
    let Some((worktree, project)) = project_of(folder) else { return vec![] };
    let mut files = FILES.map(PathBuf::from).to_vec();
    rules(&project, Path::new(RULES), &mut files);
    let is_in_both = |file: &PathBuf| project.join(file).is_file() && worktree.join(file).is_file();
    files.into_iter().filter(is_in_both).map(|file| project.join(file).display().to_string()).collect()
}

/// The worktree that `folder` is in and the project it was made from, when it is below that one.
fn project_of(folder: &Path) -> Option<(PathBuf, PathBuf)> {
    let worktree = folder.ancestors().find(|folder| folder.join(".git").exists())?;
    // A project has a folder there, and a worktree a file that names its place in it.
    let link = fs::read_to_string(worktree.join(".git")).ok()?;
    let place = worktree.join(link.lines().find_map(|line| line.strip_prefix("gitdir:"))?.trim());
    let worktrees = place.parent().filter(|folder| folder.ends_with(".git/worktrees"))?;
    let project = worktrees.parent()?.parent()?;
    let (inside, outside) = (host::real(worktree).ok()?, host::real(project).ok()?);
    (inside != outside && inside.starts_with(outside)).then(|| (worktree.into(), project.into()))
}

/// The rules below a folder of the project, by name. A link is not followed: the walk ends.
fn rules(project: &Path, folder: &Path, found: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(project.join(folder)).into_iter().flatten().flatten();
    let mut entries =
        entries.filter_map(|entry| Some((entry.file_name(), entry.file_type().ok()?))).collect::<Vec<_>>();
    order::by(&mut entries, |(one, _), (other, _)| one.cmp(other));
    for (name, kind) in entries {
        let path = folder.join(name);
        if found.len() >= FILES.len() + MOST {
            return;
        } else if kind.is_dir() {
            rules(project, &path, found);
        } else if kind.is_file() && path.extension().is_some_and(|end| end == "md") {
            found.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::repeated;
    use std::{env, fs, path::Path};

    #[test]
    fn a_worktree_below_its_project_leaves_out_what_it_has_itself() {
        let root = env::temp_dir().join(format!("boite-repeated-{}", std::process::id()));
        let project = root.join("project");
        let write = |folder: &Path, files: &[&str]| {
            for file in files {
                fs::create_dir_all(folder.join(file).parent().unwrap()).unwrap();
                fs::write(folder.join(file), file).unwrap();
            }
        };
        write(
            &project,
            &["AGENTS.md", "CLAUDE.local.md", ".claude/rules/a.md", ".claude/rules/deep/b.md", ".git/HEAD"],
        );
        let made = |worktree: &Path| {
            write(worktree, &["AGENTS.md", ".claude/rules/deep/b.md", "src/x"]);
            fs::write(worktree.join(".git"), format!("gitdir: {}/.git/worktrees/one\n", project.display())).unwrap();
        };
        let (inside, outside) = (project.join(".boite/worktrees/one"), root.join("two"));
        for worktree in [&inside, &outside] {
            made(worktree);
        }
        let own = [&["AGENTS.md"][..], &[".claude", "rules", "deep", "b.md"]];
        let own = own.map(|path| path.iter().fold(project.clone(), |at, part| at.join(part)).display().to_string());
        let told = |folder: &Path| {
            repeated(folder).iter().map(|path| path.replace('/', std::path::MAIN_SEPARATOR_STR)).collect::<Vec<_>>()
        };
        assert_eq!(told(&inside.join("src")), own);
        assert!(repeated(&outside).is_empty() && repeated(&project).is_empty());
        fs::remove_dir_all(&root).unwrap();
    }
}
