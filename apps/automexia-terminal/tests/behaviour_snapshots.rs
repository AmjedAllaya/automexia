//! Recorded command-line behaviour: what the real executables print, how they
//! exit, and which files they leave behind.
//!
//! They exist so that the code behind the commands can be moved and split
//! without changing any of that. A difference is a change in behaviour: read it,
//! and accept it only when the change is intended.
//!
//! The recorded output is that of a Linux build, which is how CI runs the
//! workspace tests. Other systems have different defaults, so this file is
//! compiled for Linux only.
#![cfg(target_os = "linux")]

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use automexia_terminal::automexia::connections::ConnectionLibraryStore;

#[path = "support/connection_library_document.rs"]
mod connection_library_document;

/// One empty profile and working folder, and the commands run in them.
struct Session {
    root: tempfile::TempDir,
    transcript: String,
}

impl Session {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for folder in ["config", "work", "home", "run", "tmp", "bin"] {
            fs::create_dir(root.path().join(folder)).unwrap();
        }
        // The only program on PATH, so what is installed here cannot show in
        // an answer. Alias commands read its content to identify it.
        let git = root.path().join("bin").join("git");
        fs::write(&git, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            root,
            transcript: String::new(),
        }
    }

    fn config(&self) -> std::path::PathBuf {
        self.root.path().join("config")
    }

    fn work(&self) -> std::path::PathBuf {
        self.root.path().join("work")
    }

    /// Runs `executable` with nothing of the caller's environment, so neither
    /// its settings, its programs nor a running agent board can show through.
    fn start(&self, executable: &str, args: &[&str]) -> Output {
        let at = |folder: &str| self.root.path().join(folder);
        Command::new(executable)
            .args(args)
            .current_dir(self.work())
            .env_clear()
            .env("PATH", at("bin"))
            .env("AUTOMEXIA_CONFIG_HOME", self.config())
            .env("HOME", at("home"))
            .env("XDG_RUNTIME_DIR", at("run"))
            .env("TMPDIR", at("tmp"))
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .output()
            .expect("start the executable")
    }

    /// The output with the one thing that differs from run to run, the
    /// temporary folder, replaced.
    fn text(&self, bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes)
            .replace(&self.root.path().display().to_string(), "<root>")
    }

    /// Records one command: what was asked, what it answered and its exit code.
    fn run(&mut self, args: &[&str]) {
        let output = self.start(env!("CARGO_BIN_EXE_automexia"), args);
        let stdout = self.text(&output.stdout);
        let stderr = self.text(&output.stderr);
        writeln!(self.transcript, "$ automexia {}", args.join(" ")).unwrap();
        writeln!(self.transcript, "exit {:?}", output.status.code()).unwrap();
        self.transcript.push_str(&stdout);
        if !stderr.is_empty() {
            writeln!(self.transcript, "stderr:\n{stderr}").unwrap();
        }
        self.transcript.push('\n');
    }

    /// Records every file in the profile with its content.
    fn record_files(&mut self) {
        let mut found = Vec::new();
        files(&self.config(), &self.config(), &mut found);
        found.sort();
        writeln!(self.transcript, "files in the profile:").unwrap();
        for (name, bytes) in found {
            writeln!(self.transcript, "--- {name}").unwrap();
            match std::str::from_utf8(&bytes) {
                Ok(_) => self.transcript.push_str(&self.text(&bytes)),
                Err(_) => writeln!(self.transcript, "<{} bytes>", bytes.len()).unwrap(),
            }
            self.transcript.push('\n');
        }
    }
}

fn files(root: &Path, directory: &Path, found: &mut Vec<(String, Vec<u8>)>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(root, &path, found);
        } else {
            let name = path.strip_prefix(root).unwrap().display().to_string();
            found.push((name, fs::read(&path).unwrap()));
        }
    }
}

#[test]
fn actions_bindings_and_packs_that_ship_with_automexia() {
    let mut session = Session::new();
    session.run(&["--list-actions", "--json", "--aliases", "--unavailable"]);
    for platform in ["linux-bsd", "macos", "windows"] {
        session.run(&[
            "--list-keybinds",
            "--json",
            "--platform",
            platform,
            "--explain",
            "paste",
        ]);
    }
    for platform in ["linux-bsd", "macos", "windows"] {
        session.run(&[
            "--list-keybinds",
            "--json",
            "--platform",
            platform,
            "--profile",
            "ghostty-1.3",
            "--explain",
            "paste",
        ]);
    }
    session.run(&["packs", "list", "--json"]);
    for pack in ["aws", "azure", "docker", "gcp", "kubernetes", "terraform"] {
        session.run(&["packs", "show", pack, "--json"]);
    }
    session.record_files();
    insta::assert_snapshot!(session.transcript);
}

/// One action with a short shell name, as a person would write it.
const SHORT_STATUS: &str = r#"schema_version = 1
revision = 0

[[actions]]
id = "git.short-status"
display_name = "Short status"
description = "Working tree at a glance"
tags = ["git"]
scope = "global-user"
shells = ["bash", "zsh", "fish", "powershell", "cmd"]
risk = "read-only"
[actions.template]
kind = "typed-argv"
executable_id = "git"
arguments = [{ kind = "literal", value = "status" }, { kind = "literal", value = "--short" }]
[actions.alias_projection]
requested_name = "gs"
shells = ["bash", "zsh", "fish", "powershell", "cmd"]
mode = "auto"
completion = "disabled"
"#;

#[test]
fn saving_listing_and_removing_quick_actions() {
    let mut session = Session::new();
    fs::write(session.work().join("action.toml"), SHORT_STATUS).unwrap();

    session.run(&["actions", "list", "--json"]);
    session.run(&["actions", "doctor", "--json"]);
    session.run(&["actions", "put", "action.toml"]);
    session.run(&[
        "actions",
        "put",
        "action.toml",
        "--apply",
        "--expected-revision",
        "0",
    ]);
    session.run(&["actions", "list", "--json"]);
    session.run(&["actions", "show", "git.short-status", "--json"]);
    session.run(&["actions", "show", "no.such-action", "--json"]);
    session.run(&["aliases", "list", "--json"]);
    session.run(&["aliases", "preview", "--json", "--show-source"]);
    session.run(&["aliases", "doctor", "--json"]);
    session.run(&[
        "packs",
        "enable",
        "aws",
        "aws.caller-identity",
        "--apply",
        "--expected-revision",
        "1",
        "--json",
    ]);
    session.run(&["actions", "export", "exported.json", "--json"]);
    session.run(&["actions", "remove", "git.short-status"]);
    session.run(&[
        "actions",
        "remove",
        "git.short-status",
        "--apply",
        "--expected-revision",
        "2",
    ]);
    session.run(&["actions", "list", "--json"]);
    session.run(&["actions", "doctor", "--json"]);
    session.record_files();
    let exported = fs::read(session.work().join("exported.json")).unwrap();
    writeln!(
        session.transcript,
        "the exported document:\n{}",
        session.text(&exported)
    )
    .unwrap();
    insta::assert_snapshot!(session.transcript);
}

#[test]
fn reviewing_and_changing_workspaces() {
    let mut session = Session::new();
    session.run(&["workspaces", "list", "--json"]);
    session.run(&["workspaces", "doctor", "--json"]);

    let mut library = connection_library_document::document();
    library.revision = 0;
    library.profiles.revision = 0;
    library.recipes.revision = 0;
    library.workspaces.revision = 0;
    let saved = ConnectionLibraryStore::open(session.config().join("connections"))
        .unwrap()
        .compare_and_swap(0, &library)
        .unwrap();
    let mut replacement = saved.workspaces.workspaces[0].clone();
    replacement.revision += 1;
    replacement.description = "Two reviews later".into();
    fs::write(
        session.work().join("workspace.json"),
        serde_json::to_vec_pretty(&replacement).unwrap(),
    )
    .unwrap();

    session.run(&["workspaces", "list", "--json"]);
    session.run(&["workspaces", "show", "production-ops", "--json"]);
    session.run(&["workspaces", "doctor", "--json"]);
    session.run(&[
        "workspaces",
        "restore",
        "production-ops",
        "--generation",
        "11",
        "--json",
    ]);
    session.run(&["workspaces", "put", "workspace.json", "--json"]);
    session.run(&[
        "workspaces",
        "put",
        "workspace.json",
        "--apply",
        "--expected-revision",
        "1",
        "--expected-entity-revision",
        "3",
        "--json",
    ]);
    session.run(&["workspaces", "show", "production-ops", "--json"]);
    session.run(&[
        "workspaces",
        "remove",
        "production-ops",
        "--entity-revision",
        "4",
        "--apply",
        "--expected-revision",
        "2",
        "--json",
    ]);
    session.run(&["workspaces", "list", "--json"]);
    session.record_files();
    insta::assert_snapshot!(session.transcript);
}

#[test]
fn checking_the_configuration_and_asking_for_status() {
    let mut session = Session::new();
    session.run(&["config", "check"]);
    fs::write(
        session.config().join("config.toml"),
        "confirm-before-quit = false\nno-such-setting = 1\n",
    )
    .unwrap();
    session.run(&["config", "check"]);
    session.run(&["config", "check", "--strict"]);
    fs::write(session.config().join("config.toml"), "cursor = [\n").unwrap();
    session.run(&["config", "check"]);
    fs::remove_file(session.config().join("config.toml")).unwrap();
    session.run(&["agent", "status", "--json"]);
    session.run(&["ssh-integration", "status"]);
    session.run(&["+ssh-cache"]);
    session.record_files();
    insta::assert_snapshot!(session.transcript);
}

#[test]
fn saving_listing_and_removing_servers() {
    let mut session = Session::new();
    session.run(&["connect"]);
    session.run(&["connect", "add", "web-01", "deploy@web.example.com:2222"]);
    session.run(&[
        "connect",
        "add",
        "ssh -A -i ~/.ssh/db -p 22 ops@db.example.com",
    ]);
    session.run(&[
        "connect",
        "add",
        "--tag",
        "production",
        "shop",
        "shop.example.com",
    ]);
    session.run(&["connect", "add", "web-01", "other.example.com"]);
    session.run(&["connect", "add", "--replace", "web-01", "other.example.com"]);
    session.run(&["connect", "add", "app", "-J", "db,edge", "app.example.com"]);
    session.run(&["connect", "add", "ssh -o ProxyCommand=nc app"]);
    session.run(&["connect", "list"]);
    session.run(&["connect", "list", "--json"]);
    session.run(&["connect", "list", "--names"]);
    session.run(&["connect", "db", "--print"]);
    session.run(&["connect", "sh"]);
    session.run(&["connect", "list", "--tag", "production"]);
    session.run(&["connect", "--print", "web-01,tag:production"]);
    session.run(&["connect", "web-01,db"]);
    session.run(&["connect", "web,db", "uptime"]);
    session.run(&["connect", "tag:web", "uptime"]);
    session.run(&["connect", "db,shop", "uptime"]);
    session.run(&["connect", "remove", "db"]);
    session.run(&["connect", "remove", "db", "--yes"]);
    session.record_files();
    insta::assert_snapshot!(session.transcript);
}

#[test]
fn amx_answers_as_automexia_does() {
    let session = Session::new();
    for args in [
        &["actions", "list", "--json"][..],
        &["workspaces", "list", "--json"],
        &["packs", "list", "--json"],
        &["actions", "show", "no.such-action", "--json"],
    ] {
        let automexia = session.start(env!("CARGO_BIN_EXE_automexia"), args);
        let amx = session.start(env!("CARGO_BIN_EXE_amx"), args);
        assert_eq!(amx.status.code(), automexia.status.code(), "{args:?}");
        assert_eq!(amx.stdout, automexia.stdout, "{args:?}");
        assert_eq!(amx.stderr, automexia.stderr, "{args:?}");
    }
}
