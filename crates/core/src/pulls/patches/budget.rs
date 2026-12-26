//! Fits the patches of one page into what an agent or a screen can take.
//!
//! The files share the room: a small one keeps its whole patch, and what it leaves goes to the large ones. The hunks
//! share the room of their file the same way. What nobody wrote only says how large it is.

use super::ALONE;
use crate::order;
use api::pulls::PullFile;

/// Characters of patches in a page, with the notes that say what is left out.
const BUDGET: usize = 60_000;
/// Characters of a path that a note repeats.
const NAMED: usize = 200;
const FOLDERS: [&str; 4] = ["dist", "vendor", "node_modules", "__generated__"];
const LOCKS: [&str; 7] = [
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "bun.lockb",
    "go.sum",
    "packages.lock.json",
    "yarn.lock",
];
const ENDINGS: [&str; 8] = [".lock", ".min.js", ".min.css", ".map", ".snap", ".pb.go", ".g.dart", "_pb2.py"];

pub fn fit(files: &mut [PullFile], page: u32) {
    let asks: Vec<_> =
        files.iter_mut().filter(|file| file.patch.is_some()).map(|file| (note(file, page), file)).collect();
    let room = asks.iter().map(|(note, file)| {
        let (size, least) = (length(file.patch.as_deref().unwrap_or_default()), length(note));
        if is_written(&file.path) { (size, size.min(least)) } else { (least, least) }
    });
    let shares = share(&room.collect::<Vec<_>>(), BUDGET);
    for ((note, file), share) in asks.into_iter().zip(shares) {
        let patch = file.patch.take().unwrap_or_default();
        let is_whole = is_written(&file.path) && length(&patch) <= share;
        let (shown, omitted) = match is_whole {
            true => (patch, 0),
            false if is_written(&file.path) => cut(&patch, share, &note, page, &file.path),
            false => (note, length(&patch)),
        };
        (file.patch, file.omitted) = (Some(shown), Some(omitted).filter(|omitted| *omitted > 0));
    }
}

/// The least that is shown of a patch which does not fit.
fn note(file: &PullFile, page: u32) -> String {
    let patch = file.patch.as_deref().unwrap_or_default();
    if is_written(&file.path) {
        let count = hunks(patch).len();
        return shortened(count, count, patch, page, &file.path);
    }
    let (more, less, size, place) = (file.additions, file.deletions, length(patch), place(page, &file.path));
    format!("[generated or lock file: +{more} -{less}, patch of {size} characters left out; {place}]")
}

fn shortened(some: usize, all: usize, patch: &str, page: u32, path: &str) -> String {
    let (s, size, place) = (if all == 1 { "" } else { "s" }, length(patch), place(page, path));
    format!(
        "[patch cut to fit the review budget: {some} of {all} hunk{s} shortened, {size} characters in all; {place}]"
    )
}

/// How to have all of it. A long path is not said again.
fn place(page: u32, path: &str) -> String {
    let path = if length(path) > NAMED { "of this file".into() } else { serde_json::json!(path).to_string() };
    format!("read it alone, up to {ALONE} characters, with threads.pullRequestFiles page {page} path {path}")
}

/// What each gets of `room`: first the least it can be shown in, then an even part of the rest, up to what it asks.
fn share(asks: &[(usize, usize)], room: usize) -> Vec<usize> {
    let mut shares: Vec<_> = asks.iter().map(|ask| ask.1).collect();
    let mut left = room.saturating_sub(shares.iter().sum());
    let mut order: Vec<_> = (0..asks.len()).collect();
    order::by_key(&mut order, |at| asks[*at].0 - asks[*at].1);
    for (done, at) in order.iter().enumerate() {
        let more = (asks[*at].0 - asks[*at].1).min(left / (asks.len() - done));
        shares[*at] += more;
        left -= more;
    }
    shares
}

/// Each with the line that begins it. What comes before the first of them stays with it.
fn hunks(patch: &str) -> Vec<Vec<&str>> {
    let mut hunks: Vec<Vec<&str>> = vec![];
    for line in patch.split('\n') {
        match hunks.last_mut() {
            Some(hunk) if !line.starts_with("@@") => hunk.push(line),
            _ => hunks.push(vec![line]),
        }
    }
    hunks
}

/// The first lines of each hunk that is too long, and how many characters are not shown.
fn cut(patch: &str, limit: usize, least: &str, page: u32, path: &str) -> (String, usize) {
    let hunks = hunks(patch);
    let ask = |lines: &Vec<&str>| {
        let size = lines.iter().map(|line| length(line) + 1).sum::<usize>();
        (size, size.min(length(lines[0]) + length(&left_out(lines.len())) + 2))
    };
    let asks: Vec<_> = hunks.iter().map(ask).collect();
    let room = limit.saturating_sub(length(least) + 1);
    if room < asks.iter().map(|ask| ask.1).sum() {
        return (least.into(), length(patch));
    }
    let (mut shown, mut some, mut omitted) = (String::new(), 0, 0);
    for ((lines, ask), share) in hunks.iter().zip(&asks).zip(share(&asks, room)) {
        let mut kept = lines.len();
        if share < ask.0 {
            let mut room = share - ask.1;
            let fits = |line: &&&str| room.checked_sub(length(line) + 1).map(|less| room = less).is_some();
            kept = 1 + lines[1..].iter().take_while(fits).count();
        }
        lines[..kept].iter().for_each(|line| shown.extend([*line, "\n"]));
        if share < ask.0 {
            shown.extend([&*left_out(lines.len() - kept), "\n"]);
            omitted += lines[kept..].iter().map(|line| length(line) + 1).sum::<usize>();
            some += 1;
        }
    }
    (shown + &shortened(some, hunks.len(), patch, page, path), omitted)
}

fn left_out(lines: usize) -> String {
    format!("[{lines} more line{} of this hunk left out]", if lines == 1 { "" } else { "s" })
}

fn length(text: &str) -> usize {
    text.chars().count()
}

/// Whether somebody wrote it, by its name.
fn is_written(path: &str) -> bool {
    let path = path.to_lowercase();
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", &path));
    let made = LOCKS.contains(&name)
        || ENDINGS.iter().any(|ending| name.ends_with(ending))
        || folders.split('/').any(|folder| FOLDERS.contains(&folder))
        || name
            .rsplit_once('.')
            .is_some_and(|(stem, _)| ["-", "_", "."].iter().any(|mark| stem.ends_with(&format!("{mark}generated"))));
    !made
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(path: &str, patch: String) -> PullFile {
        PullFile {
            path: path.into(),
            previous_path: None,
            status: "modified".into(),
            additions: 1,
            deletions: 2,
            patch: Some(patch),
            omitted: None,
        }
    }

    fn hunk(lines: usize) -> String {
        format!("@@ -1 +1 @@{}", "\n+123456789".repeat(lines))
    }

    #[test]
    fn small_patches_stay_whole_and_large_ones_share_the_rest() {
        let mut files = vec![
            of("large.rs", hunk(9000)),
            of("Cargo.lock", hunk(9000)),
            of("small.rs", hunk(100)),
            of("web/dist/a.js", hunk(1)),
            of("b.rs", hunk(4000)),
        ];
        let small = files[2].clone();
        fit(&mut files, 3);
        let shown: Vec<_> = files.iter().map(|file| file.patch.clone().unwrap()).collect();
        let sizes: Vec<_> = shown.iter().map(|patch| patch.len()).collect();
        assert!(sizes.iter().sum::<usize>() <= BUDGET, "{sizes:?}");
        assert_eq!((files[2].omitted, &files[2].patch), (None, &small.patch));
        assert!(sizes[0] > 28_000 && sizes[4] > 28_000, "{sizes:?}");
        let end = &shown[0][shown[0].find('[').unwrap()..];
        let kept = shown[0].matches("+123456789").count();
        let expected = format!(
            "[{} more lines of this hunk left out]\n[patch cut to fit the review budget: 1 of 1 hunk shortened, 99011 \
             characters in all; read it alone, up to 100000 characters, with threads.pullRequestFiles page 3 path \
             \"large.rs\"]",
            9000 - kept
        );
        assert_eq!((end, files[0].omitted), (&*expected, Some((9000 - kept) * 11)));
        assert!(shown[1].starts_with("[generated or lock file: +1 -2, patch of 99011 characters left out; "));
        assert!(shown[3].starts_with('['), "even a small one that nobody wrote");
    }

    #[test]
    fn the_hunks_of_a_file_share_its_part() {
        let whole = [hunk(3), hunk(9000), hunk(2)].join("\n");
        let mut files = vec![of("a.rs", whole.clone())];
        fit(&mut files, 1);
        let shown = files[0].patch.clone().unwrap();
        assert!(shown.starts_with(&hunk(3)) && shown.contains(&hunk(2)), "{shown}");
        assert!(shown.contains("1 of 3 hunks shortened") && shown.len() <= BUDGET, "{}", shown.len());
        // With more hunks than there is room for, the note says it all.
        let mut files = vec![of(&"p".repeat(201), vec![hunk(1); 9000].join("\n"))];
        fit(&mut files, 1);
        let shown = files[0].patch.clone().unwrap();
        assert!(shown.starts_with("[patch cut") && shown.ends_with("path of this file]"), "{shown}");
    }
}
