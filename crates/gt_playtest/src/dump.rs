//! Helpers for files written for offline tools: the commit they came from, and
//! a CSV that names it.

use std::path::Path;
use std::process::Command;

/// The commit the checkout at `dir` is at, with `-dirty` for uncommitted
/// changes, or `unknown` without git.
pub fn source_commit(dir: &Path) -> String {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    match git(&["rev-parse", "HEAD"]) {
        Some(commit) if git(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty()) => {
            format!("{commit}-dirty")
        }
        Some(commit) => commit,
        None => "unknown".to_owned(),
    }
}

/// The text of a CSV: a `# source <source>` line, the header row, then `rows`,
/// one per line.
pub fn csv_with_source(source: &str, header: &str, rows: &[String]) -> String {
    let mut text = format!("# source {source}\n{header}\n");
    for row in rows {
        text.push_str(row);
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Without `rev-parse`, a checkout would report `unknown`; the suffix is
    /// only ever `-dirty`.
    #[test]
    fn the_commit_of_this_checkout_is_a_hash() {
        let commit = source_commit(Path::new(env!("CARGO_MANIFEST_DIR")));
        let hash = commit.strip_suffix("-dirty").unwrap_or(&commit);
        assert_eq!(hash.len(), 40, "{commit}");
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()), "{commit}");
    }

    /// Without the `None` arm, a folder outside any checkout would have no
    /// answer to give.
    #[test]
    fn outside_a_checkout_the_commit_is_unknown() {
        let dir = std::env::temp_dir().join(format!("gt-playtest-dump-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let commit = source_commit(&dir);
        fs::remove_dir(&dir).unwrap();
        assert_eq!(commit, "unknown");
    }

    /// Without the source line above the header, an offline tool could not tell
    /// which commit a dump came from.
    #[test]
    fn a_dump_names_its_source_above_the_header() {
        let rows = ["1,2".to_owned(), "3,4".to_owned()];
        assert_eq!(
            csv_with_source("abc", "x,y", &rows),
            "# source abc\nx,y\n1,2\n3,4\n"
        );
    }
}
