//! Trials of real commits in real clones.

use std::process::Command;
use std::time::{Duration, Instant};
use std::{fs, thread};

use super::*;

fn git(folder: &Path, arguments: &[&str]) -> String {
    let ran = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "init.defaultBranch=main", "-c", "core.hooksPath=none"])
        .args(arguments)
        .current_dir(folder)
        .output()
        .expect("git");
    assert!(ran.status.success(), "{arguments:?}: {ran:?}");
    String::from_utf8_lossy(&ran.stdout).trim().to_owned()
}

/// A service's repository offering one change as pull request 41, and a clone
/// of it that does not have the change yet.
pub(crate) struct Setup {
    pub(crate) root: tempfile::TempDir,
    pub(crate) clone: PathBuf,
    pub(crate) trials: Trials,
    pub(crate) pull: PullRequest,
}

pub(crate) fn setup(files: &[(&str, &str)]) -> Setup {
    let root = tempfile::tempdir().unwrap();
    let service = root.path().join("acme").join("web.git");
    let work = root.path().join("work");
    let clone = root.path().join("clone");
    fs::create_dir_all(&service).unwrap();
    fs::create_dir_all(&work).unwrap();
    git(&service, &["init", "--quiet", "--bare"]);
    git(&work, &["init", "--quiet"]);
    fs::write(work.join("readme"), "base\n").unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "--quiet", "-m", "base"]);
    let address = service.to_string_lossy().into_owned();
    git(
        &work,
        &["push", "--quiet", &address, "HEAD:refs/heads/main"],
    );
    git(root.path(), &["clone", "--quiet", &address, "clone"]);
    for (name, content) in files {
        let path = work.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    fs::write(work.join("change"), "new\n").unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "--quiet", "-m", "the change"]);
    git(
        &work,
        &["push", "--quiet", &address, "HEAD:refs/pull/41/head"],
    );

    let source = crate::fixtures::source();
    let mut pull = source.forge.load("acme/web", 41).unwrap();
    pull.commit = git(&work, &["rev-parse", "HEAD"]);
    let trials = Trials::new(root.path().join("trials"), crate::fixtures::files());
    Setup {
        root,
        clone,
        trials,
        pull,
    }
}

fn words(typed: &str) -> Vec<String> {
    split(typed).unwrap()
}

fn finish(running: &mut Running) -> (Outcome, Vec<String>) {
    let mut output = Output::default();
    let began = Instant::now();
    loop {
        if let (Some(outcome), _) = running.poll(&mut output) {
            return (outcome, output.lines.into_iter().collect());
        }
        assert!(began.elapsed() < Duration::from_secs(20), "it did not end");
        thread::sleep(Duration::from_millis(10));
    }
}

fn copies(setup: &Setup) -> Vec<String> {
    let Ok(entries) = fs::read_dir(setup.root.path().join("trials")) else {
        return Vec::new();
    };
    entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("copy-"))
        .collect()
}

#[test]
fn the_commit_being_read_is_fetched_copied_run_and_removed() {
    let setup = setup(&[]);
    let run = |typed: &str| {
        start(&setup.trials, &setup.clone, &setup.pull, &words(typed)).unwrap()
    };
    let mut running = run("git log --format=%s -1");
    assert_eq!(copies(&setup).len(), 1);
    let (outcome, lines) = finish(&mut running);
    assert!(
        matches!(outcome, Outcome::Passed(_)),
        "{outcome:?} {lines:?}"
    );
    assert_eq!(lines, ["the change"]);
    drop(running);
    assert!(copies(&setup).is_empty());
    assert_eq!(git(&setup.clone, &["worktree", "list"]).lines().count(), 1);
    // The clone itself is as it was.
    assert!(!setup.clone.join("change").exists());

    let mut running = run("git rev-parse --verify nothing-here");
    let (outcome, lines) = finish(&mut running);
    assert!(
        matches!(outcome, Outcome::Failed(Some(128), _)),
        "{outcome:?}"
    );
    assert!(lines.join("\n").contains("fatal"), "{lines:?}");
}

#[test]
fn a_trial_needs_a_clone_of_the_repository_and_the_same_commit() {
    let mut setup = setup(&[]);
    let start_in = |here: &Path, pull: &PullRequest| {
        start(&setup.trials, here, pull, &words("git status"))
            .map(|_| ())
            .unwrap_err()
    };
    let outside = start_in(setup.root.path(), &setup.pull);
    assert!(outside.contains("inside a clone of acme/web"), "{outside}");
    let other = setup.root.path().join("other");
    git(setup.root.path(), &["init", "--quiet", "other"]);
    let foreign = start_in(&other, &setup.pull);
    assert!(foreign.contains("inside a clone of acme/web"), "{foreign}");
    let mut moved = setup.pull.clone();
    moved.commit = "0123456789012345678901234567890123456789".to_owned();
    let moved = start_in(&setup.clone, &moved);
    assert!(moved.contains("has moved"), "{moved}");
    setup.pull.commit = "--upload-pack=touch".to_owned();
    let odd = start(
        &setup.trials,
        &setup.clone,
        &setup.pull,
        &words("git status"),
    )
    .map(|_| ())
    .unwrap_err();
    assert!(odd.contains("did not name"), "{odd}");
    assert!(copies(&setup).is_empty());
}

#[cfg(unix)]
#[test]
fn leaving_ends_what_the_program_started_and_the_clones_hooks_stay_quiet() {
    use std::os::unix::fs::PermissionsExt;

    let script = "#!/bin/sh\nsleep 30 &\necho $!\nwait\n";
    let setup = setup(&[("slow.sh", script)]);
    // A hook such as one that installs what the files ask for.
    let hooks = setup.clone.join("hooks");
    fs::create_dir(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    fs::write(&hook, "#!/bin/sh\ntouch ../hook-ran\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    git(&setup.clone, &["config", "core.hooksPath", "hooks"]);
    let mut running = start(
        &setup.trials,
        &setup.clone,
        &setup.pull,
        &words("./slow.sh"),
    )
    .unwrap();
    let mut output = Output::default();
    let began = Instant::now();
    while output.lines.is_empty() {
        assert!(began.elapsed() < Duration::from_secs(20));
        assert_eq!(running.poll(&mut output).0, None);
        thread::sleep(Duration::from_millis(10));
    }
    let started: i32 = output.lines[0].parse().unwrap();
    drop(running);
    assert!(!setup.root.path().join("trials/hook-ran").exists());
    assert!(copies(&setup).is_empty());
    // The process may still be listed until it is reaped.
    let gone = || {
        let status = fs::read_to_string(format!("/proc/{started}/status"));
        status.map_or(true, |status| status.contains("State:\tZ"))
    };
    #[cfg(target_os = "linux")]
    {
        let began = Instant::now();
        while !gone() {
            assert!(began.elapsed() < Duration::from_secs(5), "still running");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn a_typed_line_becomes_a_program_and_its_arguments() {
    assert_eq!(
        words("  cargo test  -p api "),
        ["cargo", "test", "-p", "api"]
    );
    assert_eq!(
        words(r#"run "two words" 'it''s' C:\dir\x """#),
        ["run", "two words", "its", r"C:\dir\x", ""]
    );
    for refused in [
        "",
        "   ",
        "\"\" x",
        "say \"open",
        "a && b",
        "a | b",
        "a > file",
        "a ; b",
    ] {
        assert!(split(refused).is_err(), "{refused:?}");
    }
    assert!(split(&"x".repeat(MAX_COMMAND_BYTES + 1)).is_err());
}

#[test]
fn variables_that_sign_in_are_recognised() {
    for name in [
        "GH_TOKEN",
        "github_token",
        "AWS_SECRET_ACCESS_KEY",
        "AWS_ACCESS_KEY_ID",
        "DB_PASSWORD",
        "OPENAI_API_KEY",
        "SSH_AUTH_SOCK",
    ] {
        assert!(is_secret(name), "{name}");
    }
    for name in ["PATH", "HOME", "CARGO_HOME", "LANG", "KEYBOARD"] {
        assert!(!is_secret(name), "{name}");
    }
}

#[test]
fn the_same_repository_is_known_by_each_kind_of_address() {
    for address in [
        "https://github.com/Acme/API.git",
        "git@github.com:acme/api.git",
        "ssh://git@github.example:2222/acme/api",
        "https://dev.azure.com/org/acme/_git/api",
        "git@ssh.dev.azure.com:v3/org/acme/api",
        r"C:\repositories\acme\api.git",
    ] {
        assert!(
            path_parts(address).ends_with(&path_parts("acme/api")),
            "{address}"
        );
    }
    assert!(
        !path_parts("git@github.com:acme/api-two.git").ends_with(&path_parts("acme/api"))
    );
    assert_eq!(
        path_parts("https://dev.azure.com/org/My%20Project/_git/api"),
        ["org", "my project", "api"]
    );
    assert_eq!(offered(Kind::GitLab, 7), "refs/merge-requests/7/head");
}

#[test]
fn output_is_shown_without_control_sequences_and_is_bounded() {
    assert_eq!(
        shown(b"\x1b[1;32m   Compiling\x1b[0m api\r"),
        "   Compiling api"
    );
    assert_eq!(shown(b"10%\r50%\r100%"), "100%");
    assert_eq!(shown(b"\x1b]0;title\x07after\x1b7"), "after");
    assert_eq!(shown(b"a\x08b\x00c"), "a·b·c");

    let (send, lines) = mpsc::sync_channel(16);
    let long = vec![b'x'; 3 * MAX_LINE_BYTES];
    let mut text = long.clone();
    text.extend_from_slice(b"\nnext\nlast");
    read_lines(text.as_slice(), &send);
    drop(send);
    let read: Vec<String> = lines.iter().collect();
    assert_eq!(read.len(), 3);
    assert_eq!(read[0].len(), MAX_LINE_BYTES);
    assert_eq!(read[1..], ["next", "last"]);

    let mut output = Output::default();
    for number in 0..MAX_LINES + 3 {
        output.push(number.to_string());
    }
    assert_eq!((output.lines.len(), output.dropped), (MAX_LINES, 3));
}

#[test]
fn the_command_of_each_repository_is_remembered() {
    let root = tempfile::tempdir().unwrap();
    let trials = Trials::new(root.path().join("trials"), crate::fixtures::files());
    assert!(trials.commands().is_empty());
    trials.remember("acme/api", "cargo test").unwrap();
    trials.remember("acme/web", "npm test").unwrap();
    trials.remember("acme/api", "cargo test -p api").unwrap();
    let commands = trials.commands();
    assert_eq!(commands["acme/api"], "cargo test -p api");
    assert_eq!(commands.len(), 2);
}

#[test]
fn an_azure_devops_address_names_its_project() {
    for (address, project) in [
        ("https://dev.azure.com/acme/Web%20Shop/_git/api", "web shop"),
        ("https://acme@dev.azure.com/acme/Shop/_git/api", "shop"),
        ("git@ssh.dev.azure.com:v3/acme/Shop/api", "shop"),
        ("https://acme.visualstudio.com/Shop/_git/api", "shop"),
        (
            "https://acme.visualstudio.com/DefaultCollection/Shop/_git/api",
            "shop",
        ),
        // Left out, because the repository has the project's name.
        ("https://dev.azure.com/acme/_git/Shop", "shop"),
        ("https://acme@dev.azure.com/acme/_git/Shop", "shop"),
        ("https://acme.visualstudio.com/_git/Shop", "shop"),
    ] {
        let named = azure_project(address).map(|name| name.to_lowercase());
        assert_eq!(named.as_deref(), Some(project), "{address}");
    }
}

#[test]
fn a_remote_is_read_as_a_repository_of_the_account_it_is_on() {
    let github = |address| on_host(address, Kind::GitHub, "github.com");
    assert_eq!(
        github("https://github.com/Acme/Web.git").as_deref(),
        Some("Acme/Web")
    );
    assert_eq!(
        github("git@github.com:acme/web.git").as_deref(),
        Some("acme/web")
    );
    assert_eq!(
        github("ssh://git@GitHub.com:22/acme/web").as_deref(),
        Some("acme/web")
    );
    // Another server, or a folder on this computer, is not that account's.
    assert_eq!(github("https://github.example/acme/web"), None);
    assert_eq!(github("/srv/git/acme/web.git"), None);
    assert_eq!(github(r"C:\git\acme\web"), None);

    let gitlab = on_host(
        "git@gitlab.com:group/sub/app.git",
        Kind::GitLab,
        "gitlab.com",
    );
    assert_eq!(gitlab.as_deref(), Some("group/sub/app"));

    let azure = |address| on_host(address, Kind::AzureDevOps, "dev.azure.com/acme");
    for address in [
        "https://acme@dev.azure.com/acme/Web%20Shop/_git/api",
        "git@ssh.dev.azure.com:v3/acme/Web%20Shop/api",
        "https://acme.visualstudio.com/Web%20Shop/_git/api",
    ] {
        assert_eq!(azure(address).as_deref(), Some("Web Shop"), "{address}");
    }
    assert_eq!(azure("https://dev.azure.com/other/Shop/_git/api"), None);
}
