//! What an AI app waits for: listing the tools and reading a large change.

use automexia_connector::protocol::answer;
use automexia_connector::tools::{Connector, Switches};
use automexia_review::forge::{Error, Forge, Found, Kind, Source};
use automexia_review::merge::{Gate, Merged, Method};
use automexia_review::pull::{ChangedFile, PullRequest};
use automexia_review::submit::Review;
use criterion::{criterion_group, criterion_main, Criterion};

/// A service with one pull request of 100 files of 100 lines each.
struct Large(PullRequest);

fn large() -> PullRequest {
    let mut patch = String::from("@@ -1,100 +1,100 @@");
    for line in 0..100 {
        patch.push_str(&format!("\n+    let value_{line} = compute({line});"));
    }
    PullRequest {
        kind: Kind::GitHub,
        repository: "acme/web".to_owned(),
        number: 1,
        title: "A large change".to_owned(),
        author: "dana".to_owned(),
        draft: false,
        head: "large".to_owned(),
        base: "main".to_owned(),
        commit: "a1f9c3e0".to_owned(),
        state: automexia_review::inbox::State::Open,
        mergeable: String::new(),
        branch_here: true,
        home: None,
        description: Vec::new(),
        additions: 10_000,
        deletions: 0,
        changed: 100,
        files: (0..100)
            .map(|file| ChangedFile {
                path: format!("src/module_{file}.rs"),
                previous: None,
                added: false,
                removed: false,
                additions: 100,
                deletions: 0,
                patch: Some(patch.clone()),
            })
            .collect(),
        checks: Vec::new(),
        ci_project: None,
        alerts: Default::default(),
        earlier: Vec::new(),
        stack: Vec::new(),
        verdicts: Default::default(),
        line_comments: Vec::new(),
        threads: Default::default(),
        conversation: Vec::new(),
    }
}

fn unused<T>() -> Result<T, Error> {
    Err(Error::Unreadable("nothing"))
}

impl Forge for Large {
    fn kind(&self) -> Kind {
        Kind::GitHub
    }
    fn inbox(&self) -> Result<Found, Error> {
        Ok(Found::default())
    }
    fn search(&self, _: &str) -> Result<Found, Error> {
        unused()
    }
    fn load(&self, _: &str, _: u64) -> Result<PullRequest, Error> {
        Ok(self.0.clone())
    }
    fn review(&self, _: &str, _: u64, _: &Review) -> Result<Option<String>, Error> {
        unused()
    }
    fn reply(&self, _: &PullRequest, _: u64, _: &str) -> Result<(), Error> {
        unused()
    }
    fn set_resolved(&self, _: &PullRequest, _: &str, _: bool) -> Result<(), Error> {
        unused()
    }
    fn gate(&self, _: &PullRequest) -> Result<Gate, Error> {
        unused()
    }
    fn merge(&self, _: &PullRequest, _: Method, _: bool) -> Result<Merged, Error> {
        unused()
    }
    fn merge_when_ready(&self, _: &PullRequest, _: Method) -> Result<(), Error> {
        unused()
    }
    fn log(&self, _: &PullRequest, _: u64) -> Result<Vec<String>, Error> {
        unused()
    }
    fn rerun(&self, _: &PullRequest, _: &[u64]) -> Result<(), Error> {
        unused()
    }
    fn browse(&self, _: &str, _: u64) -> Result<(), Error> {
        unused()
    }
}

fn connector() -> Connector {
    let connect = Box::new(|| {
        Ok(vec![Source {
            label: String::new(),
            host: "github.com".to_owned(),
            forge: Box::new(Large(large())),
        }])
    });
    let on = Switches {
        connector: || true,
        reviews: || true,
        chats: || true,
    };
    Connector::new(on, connect, None, None)
}

fn answers(criterion: &mut Criterion) {
    let mut connector = connector();
    let list = br#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    criterion.bench_function("list_tools", |bench| {
        bench.iter(|| answer(list, &mut connector))
    });
    let read = br#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"review_read","arguments":{"pull_request":"acme/web#1"}}}"#;
    criterion.bench_function("read_pull_request_of_10000_lines", |bench| {
        bench.iter(|| answer(read, &mut connector))
    });
}

criterion_group!(benches, answers);
criterion_main!(benches);
