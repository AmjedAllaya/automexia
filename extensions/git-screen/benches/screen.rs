//! What the screen does between a key press and the next frame, apart from Git.

use std::hint::black_box;

use automexia_git_screen::branches::Branch;
use automexia_git_screen::checks::{secrets_in_diff, Findings};
use automexia_git_screen::compare::{Comparison, Counts, Touched};
use automexia_git_screen::diff;
use automexia_git_screen::git::find_program;
use automexia_git_screen::history::parse_log;
use automexia_git_screen::overview::{self, Repository, State, Summary};
use automexia_git_screen::patch::Patch;
use automexia_git_screen::practice::Practice;
use automexia_git_screen::screen::compare::Shown;
use automexia_git_screen::screen::keys::{Key, Parser};
use automexia_git_screen::screen::model::{Mode, Model};
use automexia_git_screen::screen::overview::List;
use automexia_git_screen::screen::view::render;
use automexia_git_screen::status::{self, RepoPath};
use criterion::{criterion_group, criterion_main, Criterion};

fn status_output(files: usize) -> Vec<u8> {
    let mut output = b"# branch.oid abc\0# branch.head main\0".to_vec();
    for index in 0..files {
        output.extend_from_slice(
            format!("1 .M N... 100644 100644 100644 1 2 src/module_{index}/file.rs\0")
                .as_bytes(),
        );
    }
    output
}

fn diff_output(lines: usize) -> Vec<u8> {
    let mut output = b"diff --git a/x b/x\n+++ b/x\n@@ -0,0 +1 @@\n".to_vec();
    for index in 0..lines {
        output.extend_from_slice(format!("+let value_{index} = {index};\n").as_bytes());
    }
    output
}

/// The same as [`diff_output`], with a hunk header that counts its lines.
fn long_change(lines: usize) -> Vec<u8> {
    let mut output =
        format!("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -0,0 +1,{lines} @@\n")
            .into_bytes();
    for index in 0..lines {
        output.extend_from_slice(format!("+let value_{index} = {index};\n").as_bytes());
    }
    output
}

fn screen(criterion: &mut Criterion) {
    let output = status_output(2_000);
    criterion.bench_function("parse_status_2000_files", |bencher| {
        bencher.iter(|| status::parse(black_box(&output)));
    });

    let change = diff_output(5_000);
    criterion.bench_function("parse_diff_5000_lines", |bencher| {
        bencher.iter(|| diff::parse(black_box(&change), false));
    });
    // Every other added line of a long change, as marking lines does.
    let marked = (0..5_000).step_by(2).map(|line| (0, line)).collect();
    let long = long_change(5_000);
    criterion.bench_function("pick_half_of_5000_lines", |bencher| {
        bencher.iter(|| {
            Patch::parse(black_box(&long)).and_then(|patch| patch.partial(&marked, false))
        });
    });

    // A page of the history, as a long-lived repository prints it.
    let page: Vec<u8> = (0..300)
        .flat_map(|number| {
            format!(
                "* \x00{number:040}\x00{number:07}\x001700000000\x00{number:040}\x00Dana Fox\x00\x00Change number {number}\n"
            )
            .into_bytes()
        })
        .collect();
    criterion.bench_function("parse_log_300_commits", |bencher| {
        bencher.iter(|| parse_log(black_box(&page), 300));
    });

    criterion.bench_function("secret_scan_5000_lines", |bencher| {
        bencher.iter(|| secrets_in_diff(black_box(&change)));
    });

    let mut history = Model::new("repo".to_owned());
    history.key(Key::Char('2'));
    history.history.update(parse_log(&page, 300));
    criterion.bench_function("history_key_and_frame_200x60", |bencher| {
        let mut down = true;
        bencher.iter(|| {
            down = !down;
            history.key(if down { Key::Char('j') } else { Key::Char('k') });
            render(&mut history, 200, 60)
        });
    });

    let mut branches = Model::new("repo".to_owned());
    branches.key(Key::Char('3'));
    branches.branches.update(
        (0..1_000)
            .map(|number| Branch {
                name: format!("feature/change-{number}"),
                reference: format!("refs/heads/feature/change-{number}"),
                ahead: 2,
                ..Branch::default()
            })
            .collect(),
    );
    criterion.bench_function("branches_key_and_frame_1000_200x60", |bencher| {
        let mut down = true;
        bencher.iter(|| {
            down = !down;
            branches.key(if down { Key::Char('j') } else { Key::Char('k') });
            render(&mut branches, 200, 60)
        });
    });

    let mut compared = Model::new("repo".to_owned());
    compared.mode = Mode::Compare(Box::new(Shown {
        comparison: Comparison {
            files: (0..5_000)
                .map(|number| Touched {
                    path: RepoPath(format!("src/module_{number}/file.rs").into_bytes()),
                    sides: [Some(Counts::default()), Some(Counts::default())],
                })
                .collect(),
            ..Comparison::default()
        },
        ..Shown::default()
    }));
    criterion.bench_function("compare_key_and_frame_5000_files_200x60", |bencher| {
        let mut down = true;
        bencher.iter(|| {
            down = !down;
            compared.key(if down { Key::Char('j') } else { Key::Char('k') });
            render(&mut compared, 200, 60)
        });
    });

    let mut model = Model::new("repo".to_owned());
    model.update(status::parse(&output), Findings::default());
    model.diff = diff::parse(&change, false);
    criterion.bench_function("key_and_frame_2000_files_200x60", |bencher| {
        let mut parser = Parser::default();
        let mut down = true;
        bencher.iter(|| {
            down = !down;
            let bytes: &[u8] = if down { b"j" } else { b"k" };
            for key in parser.feed(black_box(bytes)) {
                let key: Key = key;
                model.key(key);
            }
            render(&mut model, 200, 60)
        });
    });
}

/// A change of 5000 lines read in two columns.
fn side_by_side(criterion: &mut Criterion) {
    let mut model = Model::new("repo".to_owned());
    model.update(status::parse(&status_output(1)), Findings::default());
    model.diff = diff::parse(&long_change(5_000), false);
    model.key(Key::Enter);
    model.key(Key::Char('|'));
    criterion.bench_function("side_by_side_frame_5000_lines_200x60", |bencher| {
        bencher.iter(|| render(black_box(&mut model), 200, 60));
    });
}

/// Preparing the practice repository, which is mostly Git starting.
fn practice(criterion: &mut Criterion) {
    let path = std::env::var_os("PATH");
    let Some(git) = path.and_then(|path| find_program("git", &path)) else {
        return;
    };
    let mut group = criterion.benchmark_group("practice");
    group.sample_size(10);
    group.bench_function("create_and_remove", |bencher| {
        bencher.iter(|| Practice::create(git.clone(), None).expect("practice"));
    });
    group.finish();
}

/// Looking for repositories and drawing their list, apart from asking Git.
fn repositories(criterion: &mut Criterion) {
    let home = tempfile::tempdir().expect("a folder");
    let folders: Vec<_> = (0..overview::MAX_REPOSITORIES)
        .map(|index| {
            home.path()
                .join(format!("group_{}/repo_{index}", index % 10))
        })
        .collect();
    for folder in &folders {
        std::fs::create_dir_all(folder.join(".git")).expect("folders");
    }
    criterion.bench_function("find_200_repositories", |bencher| {
        bencher.iter(|| overview::find(black_box(home.path())));
    });
    let read = folders.into_iter().map(|folder| Repository {
        folder,
        state: State::Read(Summary {
            branch: Some("main".to_owned()),
            changed: 3,
            remote: true,
            ..Summary::default()
        }),
    });
    let mut list = List::new(home.path().to_owned(), read.collect(), false);
    criterion.bench_function("draw_list_of_200_repositories", |bencher| {
        bencher.iter(|| list.frame(black_box(200), 60));
    });
}

criterion_group!(benches, screen, side_by_side, practice, repositories);
criterion_main!(benches);
