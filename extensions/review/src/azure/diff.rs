//! The hunks of a change, worked out here because Azure DevOps gives the two
//! versions of a file and no diff.

use std::time::Duration;

use similar::{ChangeTag, TextDiff};

/// Most of one version that is compared.
pub(super) const MAX_SIDE_BYTES: usize = 512 * 1024;
/// Lines shown around each change, as the other services do.
const CONTEXT: usize = 3;
/// After this the comparison settles for a coarser answer.
const DEADLINE: Duration = Duration::from_secs(2);

/// What one file's change came to.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Patch {
    /// The hunks, or `None` when the file is binary or too large to compare.
    pub(super) text: Option<String>,
    pub(super) additions: u64,
    pub(super) deletions: u64,
}

/// Whether a version is something to compare line by line.
fn comparable(version: &str) -> bool {
    version.len() <= MAX_SIDE_BYTES && !version.contains('\0')
}

/// The hunks that turn `old` into `new`.
pub(super) fn patch(old: &str, new: &str) -> Patch {
    if !comparable(old) || !comparable(new) {
        return Patch::default();
    }
    let diff = TextDiff::configure().timeout(DEADLINE).diff_lines(old, new);
    let count = |tag: ChangeTag| {
        diff.iter_all_changes()
            .filter(|change| change.tag() == tag)
            .count() as u64
    };
    let hunks: String = diff
        .unified_diff()
        .context_radius(CONTEXT)
        .iter_hunks()
        .map(|hunk| hunk.to_string())
        .collect();
    Patch {
        // Nothing to show is a change of name or mode alone.
        text: (!hunks.is_empty()).then_some(hunks),
        additions: count(ChangeTag::Insert),
        deletions: count(ChangeTag::Delete),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_read_like_the_ones_the_other_services_give() {
        let old = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";
        let new = "one\ntwo\nthree\nfour\n5\nsix\nseven\neight\n";
        let made = patch(old, new);
        assert_eq!(
            made.text.as_deref(),
            Some(
                "@@ -2,7 +2,7 @@\n two\n three\n four\n-five\n+5\n six\n seven\n eight\n"
            )
        );
        assert_eq!((made.additions, made.deletions), (1, 1));
        let added = patch("", "a\nb\n");
        assert_eq!(added.text.as_deref(), Some("@@ -0,0 +1,2 @@\n+a\n+b\n"));
    }

    #[test]
    fn what_cannot_be_compared_is_left_out() {
        assert_eq!(patch("a\0b", "a"), Patch::default());
        let large = "x\n".repeat(MAX_SIDE_BYTES);
        assert_eq!(patch("", &large), Patch::default());
        assert_eq!(patch("same\n", "same\n"), Patch::default());
    }
}
