//! A made-up service, temporary folders and switches for the tests.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use automexia_review::forge::{Error, Forge, Found, Kind, Source};
use automexia_review::inbox::{Group, Item, State};
use automexia_review::merge::{Gate, Merged, Method};
use automexia_review::pull::{ChangedFile, Check, LineComment, Outcome, PullRequest};
use automexia_review::submit::Review;
use automexia_review::suggest::{Files as DraftFiles, Suggestions};

use automexia_chats::store::Files as ChatFiles;

use crate::command::HostFacts;
use crate::tools::{Connector, Switches};

/// What the service was asked, so that a test can see nothing was changed.
pub(crate) type Asked = Arc<Mutex<Vec<String>>>;

struct Fake {
    asked: Asked,
}

impl Fake {
    fn note(&self, what: String) {
        if let Ok(mut asked) = self.asked.lock() {
            asked.push(what);
        }
    }

    /// Every change is noted and refused: a connector must never ask for one.
    fn refuse<T>(&self, what: &str) -> Result<T, Error> {
        self.note(format!("change: {what}"));
        Err(Error::Refused("changed".to_owned()))
    }
}

/// A pull request of one file with a line removed, added and kept.
pub(crate) fn pull_request() -> PullRequest {
    PullRequest {
        kind: Kind::GitHub,
        repository: "acme/web".to_owned(),
        number: 41,
        title: "Fix token refresh".to_owned(),
        author: "dana".to_owned(),
        draft: false,
        head: "fix-token".to_owned(),
        base: "main".to_owned(),
        commit: "a1f9c3e0".to_owned(),
        state: State::Open,
        mergeable: String::new(),
        branch_here: true,
        home: None,
        description: vec!["Stops the random logouts.".to_owned()],
        additions: 1,
        deletions: 1,
        changed: 1,
        files: vec![ChangedFile {
            path: "src/token.rs".to_owned(),
            previous: None,
            added: false,
            removed: false,
            additions: 1,
            deletions: 1,
            patch: Some(
                "@@ -30,2 +30,2 @@\n fn refresh() {\n-    fetch()\n+    fetch()?"
                    .to_owned(),
            ),
        }],
        checks: vec![Check {
            name: "lint".to_owned(),
            outcome: Outcome::Failed,
            seconds: None,
            job: None,
        }],
        ci_project: None,
        alerts: Default::default(),
        earlier: Vec::new(),
        stack: Vec::new(),
        verdicts: BTreeMap::new(),
        line_comments: vec![LineComment {
            suggested: None,
            id: 7,
            reply_to: None,
            author: "sam".to_owned(),
            body: vec!["What if fetch fails?".to_owned()],
            path: "src/token.rs".to_owned(),
            line: Some(31),
            old_side: false,
        }],
        threads: BTreeMap::new(),
        conversation: vec![("sam".to_owned(), vec!["Looks close.".to_owned()])],
    }
}

fn found(group: Group) -> Found {
    Found {
        items: vec![Item {
            group,
            kind: Kind::GitHub,
            repository: "acme/web".to_owned(),
            number: 41,
            title: "Fix token refresh".to_owned(),
            author: "dana".to_owned(),
            draft: false,
            state: State::Open,
            updated: 0,
            account: 0,
            label: String::new(),
        }],
        more: false,
        failed: None,
    }
}

impl Forge for Fake {
    fn kind(&self) -> Kind {
        Kind::GitHub
    }

    fn inbox(&self) -> Result<Found, Error> {
        self.note("inbox".to_owned());
        Ok(found(Group::ReviewRequested))
    }

    fn search(&self, typed: &str) -> Result<Found, Error> {
        self.note(format!("search {typed}"));
        Ok(Found::default())
    }

    fn load(&self, repository: &str, number: u64) -> Result<PullRequest, Error> {
        self.note(format!("load {repository}#{number}"));
        if (repository, number) == ("acme/web", 41) {
            Ok(pull_request())
        } else {
            Err(Error::Refused("GitHub: Not Found".to_owned()))
        }
    }

    fn review(&self, _: &str, _: u64, _: &Review) -> Result<Option<String>, Error> {
        self.refuse("review")
    }

    fn reply(&self, _: &PullRequest, _: u64, _: &str) -> Result<(), Error> {
        self.refuse("reply")
    }

    fn set_resolved(&self, _: &PullRequest, _: &str, _: bool) -> Result<(), Error> {
        self.refuse("resolve")
    }

    fn gate(&self, _: &PullRequest) -> Result<Gate, Error> {
        self.refuse("gate")
    }

    fn merge(&self, _: &PullRequest, _: Method, _: bool) -> Result<Merged, Error> {
        self.refuse("merge")
    }

    fn merge_when_ready(&self, _: &PullRequest, _: Method) -> Result<(), Error> {
        self.refuse("merge when ready")
    }

    fn log(&self, _: &PullRequest, _: u64) -> Result<Vec<String>, Error> {
        self.refuse("log")
    }

    fn rerun(&self, _: &PullRequest, _: &[u64]) -> Result<(), Error> {
        self.refuse("rerun")
    }

    fn browse(&self, _: &str, _: u64) -> Result<(), Error> {
        self.refuse("browse")
    }
}

fn read(path: &Path, _: u64) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| error.to_string())
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|error| error.to_string())
}

fn ensure_folder(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())
}

pub(crate) const DRAFT_FILES: DraftFiles = DraftFiles {
    ensure_folder,
    read,
    write,
};

pub(crate) const CHAT_FILES: ChatFiles = ChatFiles {
    ensure_folder,
    read,
    write,
};

pub(crate) const ON: Switches = Switches {
    connector: || true,
    reviews: || true,
    chats: || true,
};

fn nowhere() -> Option<PathBuf> {
    None
}

pub(crate) fn host() -> HostFacts {
    HostFacts {
        switches: ON,
        present_help: str::to_owned,
        open_address: |_| Ok(()),
        drafts: nowhere,
        draft_files: DRAFT_FILES,
        chats: nowhere,
        chat_files: CHAT_FILES,
    }
}

/// A connector over the made-up service, keeping its files under `folder`.
pub(crate) fn connector(folder: &Path, switches: Switches) -> (Connector, Asked) {
    let asked = Asked::default();
    let shared = Arc::clone(&asked);
    let connect = Box::new(move || {
        Ok(vec![Source {
            label: String::new(),
            host: "github.com".to_owned(),
            forge: Box::new(Fake {
                asked: Arc::clone(&shared),
            }),
        }])
    });
    let drafts = Suggestions::new(folder.join("drafts"), DRAFT_FILES);
    let chats = (folder.join("chats"), CHAT_FILES);
    let connector = Connector::new(switches, connect, Some(drafts), Some(chats));
    (connector, asked)
}
