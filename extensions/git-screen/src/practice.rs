//! A made-up repository for learning the screen's keys.
//!
//! It is one new folder that holds a project, the "remote" it pushes to and
//! Git settings of its own. Nothing of the person's is read or changed, no
//! command reaches the network, and the folder is removed when the screen
//! closes.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::git::{Git, GitError};

/// How the folders are named, so leftovers can be told from other files.
const PREFIX: &str = "practice-";
/// A folder left behind by a screen that was killed is removed after this.
const LEFTOVER_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

const HOUR: u64 = 60 * 60;

const README: &str = "# Practice shop\n\nA few files to try the keys on.\n";
const README_LATER: &str =
    "# Practice shop\n\nA few files to try the keys on.\n\nOpen from nine to five.\n";

const CART: &str = r#""""A very small shop."""


def add(cart, item, price):
    cart.append((item, price))
    return cart


def total(cart):
    return sum(price for _, price in cart)


def receipt(cart):
    lines = [f"{item}: {price}" for item, price in cart]
    return "\n".join(lines)
"#;

const COUNTING: &str = r#"

def count(cart):
    return len(cart)


def cheapest(cart):
    return min(cart, key=lambda line: line[1])
"#;

const PRICES: &str = "apple   0.50\nbread   2.00\ncheese  4.00\n";
const PRICES_OURS: &str = "apple   0.50\nbread   2.00\ncheese  4.20\n";
const PRICES_THEIRS: &str = "apple   0.50\nbread   2.00\ncheese  3.50\n";

/// The repository and the folder that holds everything about it.
pub struct Practice {
    git: Git,
    /// Removed, with all that is in it, when this is dropped.
    _folder: tempfile::TempDir,
}

/// Runs Git while the repository is built.
struct Builder {
    program: PathBuf,
    folder: PathBuf,
    environment: Vec<(OsString, OsString)>,
    now: u64,
}

impl Builder {
    fn work(&self) -> PathBuf {
        self.folder.join("practice")
    }

    /// Run Git in `folder`, which is inside the practice folder.
    fn run_in(
        &self,
        folder: &Path,
        arguments: &[&str],
        extra: &[(&str, String)],
    ) -> Result<(), GitError> {
        let mut command = Command::new(&self.program);
        crate::git::leave_outside(&mut command);
        command
            .arg("-C")
            .arg(folder)
            .args(arguments)
            .envs(self.environment.iter().map(|(name, value)| (name, value)))
            .envs(extra.iter().map(|(name, value)| (name, value)));
        crate::git::capture(command, crate::git::MAX_ANSWER_BYTES).map(|_| ())
    }

    fn git(&self, arguments: &[&str]) -> Result<(), GitError> {
        self.run_in(&self.work(), arguments, &[])
    }

    fn write(&self, name: &str, content: &str) -> Result<(), GitError> {
        fs::write(self.work().join(name), content)?;
        Ok(())
    }

    /// Commit everything, as a made-up person, some hours ago.
    fn commit(
        &self,
        author: &str,
        hours_ago: u64,
        message: &str,
    ) -> Result<(), GitError> {
        let date = format!("@{} +0000", self.now.saturating_sub(hours_ago * HOUR));
        let email = format!("{}@example.invalid", author.to_lowercase());
        let name = format!("{author} Example");
        self.git(&["add", "--all"])?;
        self.run_in(
            &self.work(),
            &["commit", "--quiet", "-m", message],
            &[
                ("GIT_AUTHOR_NAME", name.clone()),
                ("GIT_AUTHOR_EMAIL", email.clone()),
                ("GIT_AUTHOR_DATE", date.clone()),
                ("GIT_COMMITTER_NAME", name),
                ("GIT_COMMITTER_EMAIL", email),
                ("GIT_COMMITTER_DATE", date),
            ],
        )
    }

    /// The history, a branch that conflicts, a commit still to be pulled, an
    /// entry set aside and changes of every kind.
    fn build(&self) -> Result<(), GitError> {
        fs::write(
            self.folder.join(".gitconfig"),
            "[user]\n\tname = Practice\n\temail = practice@example.invalid\n\
             [commit]\n\tgpgsign = false\n\
             [tag]\n\tgpgsign = false\n\
             [core]\n\tautocrlf = false\n",
        )?;
        let remote = self.folder.join("remote.git");
        fs::create_dir(self.work())?;
        fs::create_dir(&remote)?;
        // No templates, so no hooks arrive from anywhere.
        self.run_in(&remote, &["init", "--quiet", "--bare", "--template="], &[])?;
        self.git(&["init", "--quiet", "--template="])?;
        // Older Git has no option that names the first branch.
        self.git(&["symbolic-ref", "HEAD", "refs/heads/main"])?;
        self.git(&["remote", "add", "origin", "../remote.git"])?;

        self.write("README.md", README)?;
        self.write("cart.py", CART)?;
        self.commit("Ada", 72, "Add the cart")?;
        self.write("prices.txt", PRICES)?;
        self.commit("Sam", 48, "Add the price list")?;
        self.write("cart.py", &format!("{CART}{COUNTING}"))?;
        self.commit("Ada", 30, "Count items and find the cheapest")?;

        self.git(&["checkout", "--quiet", "-b", "feature/discount"])?;
        self.write("prices.txt", PRICES_THEIRS)?;
        self.commit("Sam", 6, "Lower the price of cheese")?;
        self.git(&["checkout", "--quiet", "main"])?;
        self.write("prices.txt", PRICES_OURS)?;
        self.commit("Ada", 5, "Raise the price of cheese")?;
        self.git(&[
            "push",
            "--quiet",
            "-u",
            "origin",
            "main",
            "feature/discount",
        ])?;

        // A teammate's commit that is on the remote and not yet here.
        self.write("README.md", README_LATER)?;
        self.commit("Sam", 1, "Say when the shop is open")?;
        self.git(&["push", "--quiet", "origin", "main"])?;
        self.git(&["reset", "--quiet", "--hard", "HEAD~1"])?;

        self.write("ideas.md", "Gift cards for the holidays.\n")?;
        self.git(&["stash", "push", "--quiet", "-u", "-m", "Idea: gift cards"])?;

        // Two changes far enough apart to be staged one without the other.
        let changed = format!("{CART}{COUNTING}")
            .replace(
                "    cart.append((item, price))\n",
                "    if price >= 0:\n        cart.append((item, price))\n",
            )
            .replace(
                "    return min(cart, key=lambda line: line[1])\n",
                "    return min(cart, key=lambda line: line[1], default=None)\n",
            );
        self.write("cart.py", &changed)?;
        self.write("notes.txt", "Ask about the opening hours.\n")?;
        self.git(&["add", "notes.txt"])?;
        self.write("coupons.txt", "SAVE10\nWELCOME\n")?;
        // A file the screen warns about, holding nothing secret.
        self.write(".env.local", "TOKEN=practice\n")?;
        Ok(())
    }
}

/// Remove folders that a killed screen left in `home`.
fn sweep(home: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(home) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with(PREFIX);
        let old = entry
            .metadata()
            .ok()
            .filter(fs::Metadata::is_dir)
            .and_then(|data| data.modified().ok())
            .and_then(|changed| now.duration_since(changed).ok())
            .is_some_and(|age| age > LEFTOVER_AFTER);
        if ours && old {
            // What cannot be removed now is tried again next time.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

impl Practice {
    /// Build a new one inside `home`, which should be a folder only this
    /// person can write to. Without it the system's temporary folder is used.
    pub fn create(program: PathBuf, home: Option<&Path>) -> Result<Self, GitError> {
        let now = SystemTime::now();
        let mut named = tempfile::Builder::new();
        named.prefix(PREFIX);
        let folder = match home {
            Some(home) => {
                fs::create_dir_all(home)?;
                sweep(home, now);
                named.tempdir_in(home)?
            }
            None => named.tempdir()?,
        };
        let own = folder.path().as_os_str();
        let environment: Vec<(OsString, OsString)> = [
            // Older Git looks in the home folder for the file named here.
            ("HOME", own),
            ("XDG_CONFIG_HOME", own),
            (
                "GIT_CONFIG_GLOBAL",
                folder.path().join(".gitconfig").as_os_str(),
            ),
            ("GIT_CONFIG_NOSYSTEM", "1".as_ref()),
            // Going on with a rebase keeps its message, so a beginner is never
            // left inside an editor.
            ("GIT_EDITOR", "true".as_ref()),
            ("GIT_ATTR_NOSYSTEM", "1".as_ref()),
        ]
        .into_iter()
        .map(|(name, value)| (name.into(), value.to_owned()))
        .collect();
        let builder = Builder {
            program,
            folder: folder.path().to_owned(),
            environment,
            now: now
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
        };
        builder.build()?;
        let git = Git::open_apart(
            builder.program.clone(),
            &builder.work(),
            builder.environment,
        )?;
        Ok(Self {
            git,
            _folder: folder,
        })
    }

    /// The practice repository.
    pub fn git(&self) -> Git {
        self.git.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_old_leftovers_of_this_kind_are_swept() {
        let home = tempfile::tempdir().expect("a folder");
        let ours = home.path().join(format!("{PREFIX}left"));
        let other = home.path().join("something-else");
        fs::create_dir(&ours).expect("a folder");
        fs::create_dir(&other).expect("a folder");
        let now = SystemTime::now();

        sweep(home.path(), now);
        assert!(ours.is_dir(), "one that may still be open stays");

        sweep(home.path(), now + LEFTOVER_AFTER * 2);
        assert!(!ours.exists());
        assert!(other.is_dir());
    }
}
