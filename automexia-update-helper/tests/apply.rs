//! Installing over a real folder, and taking it back.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use automexia_update::protocol::{ApplyResult, Failure};
use automexia_update::Version;
use automexia_update_helper::{apply, rollback, stage, System, VersionOf};
use common::*;

const INSTALLED: &str = "1.2.2-alpha";

/// Reads the version the fixture's program would print.
fn says(program: &Path) -> Option<Version> {
    let text = fs::read_to_string(program).ok()?;
    Version::parse(text.trim().rsplit(' ').next()?).ok()
}

/// An installed older version with a file of the person's own beside it.
fn installation(receipt: &'static str, suffix: &str) -> (tempfile::TempDir, Installed) {
    let folder = tempfile::tempdir().unwrap();
    for (name, content) in [
        (format!("automexia{suffix}"), "old automexia"),
        (format!("amx{suffix}"), "old amx"),
        (format!("automexia-update-helper{suffix}"), "old helper"),
        ("README.md".to_owned(), "old readme"),
        ("my-notes.txt".to_owned(), "mine"),
    ] {
        fs::write(folder.path().join(name), content).unwrap();
    }
    let mut copy = Installed::with(receipt);
    copy.program = Some(folder.path().to_path_buf());
    (folder, copy)
}

/// Every file of the installation by relative path, without the updater's own.
fn files(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, folder: &Path, found: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if name == ".update" {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                found.insert(name, fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(root, root, &mut found);
    found
}

fn staged(copy: &Installed) {
    let installed = Version::parse(INSTALLED).unwrap();
    stage(&release(), copy, installed, KEYS);
}

fn install(copy: &Installed, installed: &str, version_of: VersionOf) -> ApplyResult {
    let installed = Version::parse(installed).unwrap();
    let system = System {
        version_of,
        ..untouched()
    };
    apply(copy, installed, KEYS, &system).result
}

fn take_back(copy: &Installed, installed: &str) -> ApplyResult {
    let installed = Version::parse(installed).unwrap();
    rollback(copy, installed, &untouched()).result
}

fn applied() -> ApplyResult {
    ApplyResult::Applied {
        version: "1.2.3-alpha".to_owned(),
    }
}

fn restored() -> ApplyResult {
    ApplyResult::Restored {
        version: INSTALLED.to_owned(),
    }
}

fn failed(failure: Failure) -> ApplyResult {
    ApplyResult::Failed { failure }
}

#[test]
fn an_update_replaces_shipped_files_only_and_can_be_taken_back() {
    for (receipt, suffix) in [(LINUX, ""), (WINDOWS, ".exe")] {
        let (folder, copy) = installation(receipt, suffix);
        let before = files(folder.path());
        staged(&copy);

        assert_eq!(install(&copy, INSTALLED, &says), applied(), "{receipt}");
        let after = files(folder.path());
        assert_eq!(
            after[&format!("automexia{suffix}")],
            "new automexia 1.2.3-alpha\n"
        );
        assert_eq!(after[&format!("amx{suffix}")], "new amx\n");
        assert_eq!(
            after["shell-integration/bash/automexia.sh"],
            "new integration\n"
        );
        assert_eq!(after["my-notes.txt"], "mine");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let program = folder.path().join(format!("automexia{suffix}"));
            let mode = fs::metadata(program).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }

        assert_eq!(take_back(&copy, "1.2.3-alpha"), restored());
        assert_eq!(files(folder.path()), before);
        // There is only one step to take back, and the update can be redone.
        assert_eq!(take_back(&copy, "1.2.3-alpha"), ApplyResult::Nothing);
        assert_eq!(install(&copy, INSTALLED, &says), applied());
    }
}

/// Stands in for a program that is running while it is replaced.
#[test]
#[ignore = "started by a_running_program_is_replaced_and_put_back"]
fn stand_in_for_a_running_program() {
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn a_running_program_is_replaced_and_put_back() {
    let (receipt, suffix) = if cfg!(windows) {
        (WINDOWS, ".exe")
    } else {
        (LINUX, "")
    };
    let (folder, copy) = installation(receipt, suffix);
    let program = folder.path().join(format!("automexia{suffix}"));
    // This test binary is a program every system can run.
    fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let before = fs::read(&program).unwrap();
    staged(&copy);
    let mut running = Command::new(&program)
        .args(["--ignored", "--exact", "stand_in_for_a_running_program"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();

    let installed = install(&copy, INSTALLED, &says);
    let new = fs::read_to_string(&program);
    let taken_back = take_back(&copy, "1.2.3-alpha");
    let still_running = running.try_wait().unwrap().is_none();
    let _ = running.kill();
    let _ = running.wait();

    assert!(still_running, "the stand-in ended too early");
    assert_eq!(installed, applied());
    assert_eq!(new.unwrap(), "new automexia 1.2.3-alpha\n");
    assert_eq!(taken_back, restored());
    assert!(
        fs::read(&program).unwrap() == before,
        "the old program is back"
    );
}

#[test]
fn only_what_the_updater_put_there_is_taken_back() {
    let (folder, copy) = installation(LINUX, "");
    assert_eq!(take_back(&copy, INSTALLED), ApplyResult::Nothing);
    staged(&copy);
    assert_eq!(install(&copy, INSTALLED, &says), applied());
    let after = files(folder.path());
    // Someone has since installed another version over this one.
    assert_eq!(take_back(&copy, "1.3.0"), ApplyResult::Nothing);
    assert_eq!(files(folder.path()), after);
}

#[test]
fn a_new_version_that_does_not_start_replaces_nothing() {
    let other = |_: &Path| Version::parse("1.2.2-alpha").ok();
    let silent = |_: &Path| None;
    for version_of in [&silent as VersionOf, &other] {
        let (folder, copy) = installation(LINUX, "");
        let before = files(folder.path());
        staged(&copy);
        assert_eq!(
            install(&copy, INSTALLED, version_of),
            failed(Failure::Unstartable)
        );
        assert_eq!(files(folder.path()), before);
        assert!(!folder.path().join(".update/new").exists());
    }
}

#[test]
fn a_package_or_proof_that_was_changed_replaces_nothing() {
    let (folder, copy) = installation(LINUX, "");
    let before = files(folder.path());
    staged(&copy);
    copy.kept.borrow_mut()[0].1[20] ^= 1;
    assert_eq!(
        install(&copy, INSTALLED, &says),
        failed(Failure::DownloadMismatch)
    );

    staged(&copy);
    copy.proof.borrow_mut().as_mut().unwrap().checksums[0] ^= 1;
    assert_eq!(
        install(&copy, INSTALLED, &says),
        failed(Failure::VerificationFailed)
    );
    assert_eq!(files(folder.path()), before);
}

#[test]
fn nothing_is_installed_unless_something_newer_is_waiting() {
    let (folder, mut copy) = installation(LINUX, "");
    let before = files(folder.path());
    assert_eq!(install(&copy, INSTALLED, &says), ApplyResult::Nothing);
    staged(&copy);
    for installed in ["1.2.3-alpha", "1.2.3", "2.0.0"] {
        assert_eq!(
            install(&copy, installed, &says),
            ApplyResult::Nothing,
            "{installed}"
        );
    }
    copy.kept.borrow_mut().clear();
    assert_eq!(install(&copy, INSTALLED, &says), ApplyResult::Nothing);

    // A kind the release has no package for.
    copy.receipt = Some(r#"{"schema":1,"package":"linux-rpm","arch":"x64"}"#);
    assert_eq!(install(&copy, INSTALLED, &says), ApplyResult::Manual);
    assert_eq!(take_back(&copy, INSTALLED), ApplyResult::Manual);
    copy.receipt = None;
    assert_eq!(install(&copy, INSTALLED, &says), ApplyResult::Manual);
    assert_eq!(files(folder.path()), before);
}

#[test]
fn a_second_change_at_the_same_time_is_refused() {
    let (folder, copy) = installation(LINUX, "");
    staged(&copy);
    let state = folder.path().join(".update");
    fs::create_dir(&state).unwrap();
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state.join("lock"))
        .unwrap();
    lock.lock().unwrap();
    assert_eq!(install(&copy, INSTALLED, &says), failed(Failure::Busy));
    assert_eq!(take_back(&copy, INSTALLED), failed(Failure::Busy));
    // Unlock by name: another test that is starting a program can hold a copy
    // of this handle for a moment, so closing it alone may leave the lock held.
    lock.unlock().unwrap();
    assert_eq!(install(&copy, INSTALLED, &says), applied());
}

#[test]
fn a_swap_that_was_interrupted_is_undone_before_anything_else() {
    let (folder, copy) = installation(LINUX, "");
    let root = folder.path();
    let before = files(root);
    // What a process stopped half way leaves: one file replaced, one moved aside,
    // one not touched yet and one that is new.
    let backup = root.join(".update/previous-1.2.2-alpha-1");
    fs::create_dir_all(&backup).unwrap();
    fs::rename(root.join("automexia"), backup.join("automexia")).unwrap();
    fs::write(root.join("automexia"), "half").unwrap();
    fs::rename(root.join("amx"), backup.join("amx")).unwrap();
    fs::write(root.join("added"), "half").unwrap();
    let journal = r#"{"schema":1,"from":"1.2.2-alpha","to":"1.2.3-alpha","complete":false,
        "backup":"previous-1.2.2-alpha-1","files":[
        {"path":"automexia","existed":true},{"path":"added","existed":false},
        {"path":"amx","existed":true},{"path":"README.md","existed":true}]}"#;
    fs::write(root.join(".update/journal.json"), journal).unwrap();

    assert_eq!(take_back(&copy, INSTALLED), ApplyResult::Nothing);
    assert_eq!(files(root), before);
    staged(&copy);
    assert_eq!(install(&copy, INSTALLED, &says), applied());
}

#[cfg(unix)]
#[test]
fn a_linked_folder_stops_the_swap_and_everything_is_put_back() {
    let (folder, copy) = installation(LINUX, "");
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), folder.path().join("shell-integration"))
        .unwrap();
    let before: BTreeMap<_, _> = ["automexia", "amx", "README.md"]
        .map(|name| (name, fs::read(folder.path().join(name)).unwrap()))
        .into();
    staged(&copy);
    assert_eq!(
        install(&copy, INSTALLED, &says),
        failed(Failure::BadPackage)
    );
    for (name, content) in before {
        assert_eq!(
            fs::read(folder.path().join(name)).unwrap(),
            content,
            "{name}"
        );
    }
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}
