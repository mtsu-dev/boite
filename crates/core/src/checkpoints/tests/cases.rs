//! What git does during a turn, and what is left of it once the turn is taken back.

/// What was there before the turn, what the turn does, what goes back, and what is then in some files.
pub type Case = (&'static str, &'static str, (usize, usize, &'static [&'static str]), &'static str);

pub const GIT: [(&str, Case); 24] = [
    ("a pull", ("", "printf a > app.ts; printf a > notes.md; PULL", (2, 3, &[]), "initial v2 new")),
    (
        "a pull and an edit of what it brought",
        ("", "PULL; printf a >> shared.ts; printf a > app.ts", (1, 2, &["shared.ts"]), "initial v2a new"),
    ),
    (
        "a commit, then a merge",
        (
            "",
            "printf a > app.ts; git commit -qam a; git pull -q --no-rebase --no-edit $U HEAD",
            (1, 3, &[]),
            "initial v2 new",
        ),
    ),
    (
        "a commit, then a pull that rebases",
        ("", "printf a > app.ts; git commit -qam a; git pull -q --rebase $U HEAD", (1, 3, &[]), "initial v2 new"),
    ),
    (
        "an orphan branch",
        ("", "git checkout -q --orphan fresh; printf a > app.ts; git commit -qam fresh", (1, 0, &[]), "initial v1 -"),
    ),
    (
        "a pull that a soft reset hides",
        (
            "",
            "B=$(git rev-parse HEAD); PULL; git reset -q --soft $B; printf a > app.ts",
            (1, 0, &["added.ts", "gone.ts", "shared.ts"]),
            "initial v2 new",
        ),
    ),
    (
        "two rebases that cancel out",
        (
            "",
            "B=$(git rev-parse HEAD); git fetch -q $U HEAD; git rebase -q FETCH_HEAD; git rebase -q --onto $B FETCH_HEAD; printf a > shared.ts",
            (0, 0, &["shared.ts"]),
            "initial a -",
        ),
    ),
    ("a branch where it was", ("", "git switch -qc topic; printf a > app.ts", (1, 0, &[]), "initial v1 -")),
    // Boite names the branch of a worktree while its first turn runs.
    ("a branch that gets a name", ("", "printf a > app.ts; git branch -m topic", (1, 0, &[]), "initial v1 -")),
    (
        "a branch that gets a name, then a pull",
        ("", "git branch -m topic; PULL; printf a > app.ts", (1, 3, &[]), "initial v2 new"),
    ),
    (
        "a branch in a table that gets a name",
        (
            "rm -rf .git; git init -q --ref-format=reftable; git add .; git commit -qm base",
            "printf a > app.ts; git branch -m topic",
            (1, 0, &[]),
            "initial v1 -",
        ),
    ),
    (
        "other rules of what is ignored",
        (
            "printf '*.env' > .gitignore; git add .; git commit -qm rules; printf secret > a.env; cd $U; git pull -q --rebase ../work HEAD; printf '*.log' > .gitignore; git commit -qam rules",
            "PULL; printf a > app.ts",
            (1, 4, &["a.env"]),
            "initial v2 new",
        ),
    ),
    (
        "a stash",
        (
            "printf stashed > app.ts; printf draft > added.ts; git stash push -qu",
            "git stash pop -q; printf a > notes.md",
            (1, 0, &["added.ts", "app.ts"]),
            "stashed v1 draft",
        ),
    ),
    (
        "a stash that is stored again",
        (
            "printf stashed > app.ts; git stash push -q; printf other > shared.ts; git stash push -q",
            "S=$(git rev-parse stash@{1}); git stash pop -q stash@{1}; git stash store -q -m later $S; printf a > notes.md",
            (1, 0, &["app.ts"]),
            "stashed v1 -",
        ),
    ),
    (
        "subjects that read like a rebase",
        (
            "",
            "printf a > app.ts; git commit -qam 'Service (start): a'; printf a > shared.ts; git commit -qam 'Service (finish): b'",
            (2, 0, &[]),
            "initial v1 -",
        ),
    ),
    (
        "a conflict that is settled",
        (
            "",
            "printf a > app.ts; printf a > shared.ts; git commit -qam a; git pull -q --rebase $U HEAD 2>/dev/null >&2 || true; printf settled > shared.ts; git add .; git commit -q --no-edit; git -c core.editor=true rebase --continue 2>/dev/null >&2",
            (1, 2, &["shared.ts"]),
            "initial settled new",
        ),
    ),
    (
        "a hard reset over an edit",
        ("printf local > app.ts", "git fetch -q $U HEAD; git reset -q --hard FETCH_HEAD", (1, 3, &[]), "local v2 new"),
    ),
    (
        "no log",
        (
            "git config core.logAllRefUpdates false; rm -r .git/logs",
            "printf a > app.ts; git commit -qam a; printf b > app.ts",
            (0, 0, &["app.ts"]),
            "b v1 -",
        ),
    ),
    (
        "a rebase of no branch",
        (
            "git checkout -q --detach",
            "git fetch -q $U HEAD; git rebase -q FETCH_HEAD; printf a > app.ts; git commit -qam a",
            (1, 3, &[]),
            "initial v2 new",
        ),
    ),
    (
        "a pick",
        (
            "cd $U; git commit -q --amend -m 'Service (start): a'",
            "git fetch -q $U HEAD; git cherry-pick FETCH_HEAD >/dev/null; printf a > app.ts; git commit -qam a",
            (1, 3, &[]),
            "initial v2 new",
        ),
    ),
    (
        "refs in a table",
        (
            "rm -rf .git; git init -q --ref-format=reftable; git add .; git commit -qm base; cd $U; git fetch -q ../work HEAD; git rebase -q --onto FETCH_HEAD HEAD~1",
            "printf a > app.ts; git commit -qam a; git pull -q --no-rebase --no-edit $U HEAD",
            (1, 3, &[]),
            "initial v2 new",
        ),
    ),
    (
        "a repository without a commit",
        ("rm -rf .git *.ts; git init -q", "PULL; printf a > notes.md", (1, 3, &[]), "initial v2 new"),
    ),
    (
        "a repository made meanwhile",
        ("rm -rf .git *.ts", "git init -q; PULL; printf a > notes.md", (1, 3, &[]), "initial v2 new"),
    ),
    (
        "a first commit",
        ("rm -rf .git; git init -q", "printf a > app.ts; git add .; git commit -qm first", (1, 0, &[]), "initial v1 -"),
    ),
];
