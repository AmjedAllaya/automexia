use super::*;

const BUDGET: Duration = Duration::from_secs(60);

/// A repository in a temporary folder that ignores the person's own Git
/// settings.
struct Project {
    folder: tempfile::TempDir,
    git: SystemGit,
}

impl Project {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let global = folder.path().join("gitconfig");
        std::fs::write(&global, "[user]\nname = A\nemail = a@example.invalid\n").unwrap();
        std::fs::create_dir(folder.path().join("app")).unwrap();
        let git = SystemGit::new()
            .with_env("GIT_CONFIG_NOSYSTEM", "1")
            .with_env("GIT_CONFIG_GLOBAL", &global);
        let project = Self { folder, git };
        project.git(&["init", "-q"]);
        project.write("a.txt", "one\n");
        project.write("src/lib.rs", "fn main() {}\n");
        project.write(".gitignore", "ignored/\n");
        project.git(&["add", "-A"]);
        project.git(&["commit", "-q", "-m", "init"]);
        project
    }

    fn top(&self) -> PathBuf {
        self.folder.path().join("app")
    }

    fn git(&self, args: &[&str]) -> String {
        let output = self.git.run(&self.top(), args).unwrap();
        assert!(output.success, "git {args:?}: {}", output.stderr);
        output.stdout
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.top().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.top().join(path)).ok()
    }

    fn remove(&self, path: &str) {
        std::fs::remove_file(self.top().join(path)).unwrap();
    }

    fn repository(&self) -> Repository {
        Repository::open(self.git.clone(), Place::Here(self.top()), BUDGET).unwrap()
    }

    /// Everything saving must not change.
    fn state(&self) -> (String, String, Vec<u8>) {
        (
            self.git(&["rev-parse", "HEAD"]),
            self.git(&["status", "--porcelain", "--untracked-files=all"]),
            std::fs::read(self.top().join(".git/index")).unwrap(),
        )
    }
}

fn paths(changes: &[Change], kind: ChangeKind) -> Vec<&str> {
    changes
        .iter()
        .filter(|change| change.kind == kind)
        .map(|change| change.path.as_str())
        .collect()
}

#[test]
fn saving_changes_nothing_and_an_unchanged_project_is_saved_once() {
    let project = Project::new();
    project.write("a.txt", "two\n");
    project.write("new.txt", "new\n");
    project.write(".env", "KEY=1\n");
    project.write("ignored/cache", "x");
    let before = project.state();

    let saved = project.repository().save("claude-code: add retry").unwrap();

    assert!(saved.written);
    assert_eq!(saved.left_out, 1, "the secrets file");
    assert_eq!(
        project.state(),
        before,
        "HEAD, status and index are untouched"
    );
    let list = project.repository().list().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].number, 1);
    assert_eq!(list[0].title, "claude-code: add retry");
    assert_eq!(list[0].saved.len(), "2026-01-02 03:04".len());
    let files = project.git(&["ls-tree", "-r", "--name-only", &list[0].commit]);
    assert_eq!(files, ".gitignore\na.txt\nnew.txt\nsrc/lib.rs\n");

    let again = project.repository().save("claude-code: again").unwrap();
    assert!(!again.written, "nothing changed since");
    assert_eq!(project.repository().list().unwrap().len(), 1);
    let scratch = std::fs::read_dir(project.top().join(".git/automexia"))
        .unwrap()
        .count();
    assert_eq!(scratch, 0, "the copies of the index are removed");
}

#[test]
fn restoring_puts_the_files_back_and_can_itself_be_undone() {
    let project = Project::new();
    project.write("a.txt", "before\n");
    project.write("note", "a file\n");
    project.write("gone-later.txt", "keep me\n");
    project.repository().save("codex: start").unwrap();

    project.write("a.txt", "after\n");
    project.remove("gone-later.txt");
    project.remove("src/lib.rs");
    project.remove("note");
    project.write("note/inside.txt", "now a folder\n");
    project.write("added/by-agent.rs", "// new\n");
    project.write("ignored/cache", "x");

    assert_eq!(
        project
            .repository()
            .changed_after(&project.repository().list().unwrap())
            .unwrap(),
        [6]
    );
    let preview = project.repository().preview(1).unwrap();
    assert_eq!(paths(&preview.changes, ChangeKind::Changed), ["a.txt"]);
    assert_eq!(
        paths(&preview.changes, ChangeKind::Added),
        ["added/by-agent.rs", "note/inside.txt"]
    );
    assert_eq!(
        paths(&preview.changes, ChangeKind::Deleted),
        ["gone-later.txt", "note", "src/lib.rs"]
    );
    assert!(preview.left_alone.is_empty(), "{:?}", preview.left_alone);
    assert_eq!(project.read("a.txt").unwrap(), "after\n", "only a preview");

    let done = project.repository().restore(1).unwrap();
    assert_eq!(done.changes.len(), 6);
    assert_eq!(project.read("a.txt").unwrap(), "before\n");
    assert_eq!(project.read("note").unwrap(), "a file\n");
    assert_eq!(project.read("gone-later.txt").unwrap(), "keep me\n");
    assert_eq!(project.read("src/lib.rs").unwrap(), "fn main() {}\n");
    assert!(!project.top().join("added").exists());
    assert_eq!(
        project.read("ignored/cache").unwrap(),
        "x",
        "ignored is kept"
    );
    assert_eq!(
        project.git(&["diff", "--cached", "--name-only"]),
        "",
        "nothing is staged"
    );

    let list = project.repository().list().unwrap();
    assert_eq!(list[0].title, "automexia: before restoring 1");
    project.repository().restore(1).unwrap();
    assert_eq!(project.read("a.txt").unwrap(), "after\n");
    assert_eq!(project.read("note/inside.txt").unwrap(), "now a folder\n");
    assert_eq!(project.read("added/by-agent.rs").unwrap(), "// new\n");
    assert_eq!(project.read("src/lib.rs"), None);
}

#[test]
fn a_file_without_a_copy_is_never_overwritten() {
    let project = Project::new();
    project.write("local.cfg", "saved\n");
    project.write("swap", "saved\n");
    project.write("pinned.txt", "saved\n");
    project.git(&["add", "pinned.txt"]);
    project.git(&["commit", "-q", "-m", "pin"]);
    project.repository().save("claude-code: start").unwrap();

    // Now ignored, so no copy of this text exists.
    project.write(".gitignore", "ignored/\nlocal.cfg\n");
    project.write("local.cfg", "mine\n");
    // A folder holding only a file that is never copied.
    project.remove("swap");
    project.write("swap/.env", "KEY=mine\n");
    project.git(&["update-index", "--assume-unchanged", "pinned.txt"]);
    project.write("pinned.txt", "mine\n");
    project.write("src/lib.rs", "changed\n");

    let done = project.repository().restore(1).unwrap();

    assert_eq!(project.read("local.cfg").unwrap(), "mine\n");
    assert_eq!(project.read("swap/.env").unwrap(), "KEY=mine\n");
    assert_eq!(project.read("src/lib.rs").unwrap(), "fn main() {}\n");
    assert_eq!(project.read("pinned.txt").unwrap(), "mine\n");
    let mut left = done.left_alone.clone();
    left.sort();
    assert_eq!(left, ["local.cfg", "swap"]);
}

#[cfg(unix)]
#[test]
fn links_are_restored_as_links() {
    let project = Project::new();
    std::os::unix::fs::symlink("a.txt", project.top().join("link")).unwrap();
    project.repository().save("codex: start").unwrap();
    project.remove("link");
    project.write("link", "now a file\n");

    project.repository().restore(1).unwrap();

    let target = std::fs::read_link(project.top().join("link")).unwrap();
    assert_eq!(target, Path::new("a.txt"));
}

#[test]
fn conflicts_and_a_project_without_commits_can_be_saved() {
    let project = Project::new();
    project.git(&["checkout", "-q", "-b", "other"]);
    project.write("a.txt", "theirs\n");
    project.git(&["commit", "-q", "-a", "-m", "theirs"]);
    project.git(&["checkout", "-q", "-"]);
    project.write("a.txt", "ours\n");
    project.git(&["commit", "-q", "-a", "-m", "ours"]);
    assert!(
        !project
            .git
            .run(&project.top(), &["merge", "other"])
            .unwrap()
            .success
    );
    let before = project.state();

    assert!(
        project
            .repository()
            .save("claude-code: fix it")
            .unwrap()
            .written
    );
    assert_eq!(project.state(), before, "the conflict is left as it was");

    let empty = Project::new();
    std::fs::remove_dir_all(empty.top().join(".git")).unwrap();
    empty.git(&["init", "-q"]);
    assert!(
        empty
            .repository()
            .save("claude-code: first")
            .unwrap()
            .written
    );
    assert_eq!(empty.repository().list().unwrap().len(), 1);
}

#[test]
fn only_the_newest_checkpoints_are_kept_and_each_worktree_has_its_own() {
    let project = Project::new();
    for round in 0..=KEEP {
        project.write("a.txt", &format!("{round}\n"));
        project
            .repository()
            .save(&format!("codex: {round}"))
            .unwrap();
    }
    let list = project.repository().list().unwrap();
    assert_eq!(list.len(), KEEP);
    assert_eq!(list[0].title, format!("codex: {KEEP}"));
    assert_eq!(list[KEEP - 1].title, "codex: 1", "the oldest one went");
}

#[test]
fn a_linked_worktree_keeps_its_own_checkpoints_through_cleanup() {
    let project = Project::new();
    project.repository().save("codex: main").unwrap();
    let other = project.folder.path().join("my task");
    let folder = other.to_str().unwrap();
    project.git(&["worktree", "add", "-q", "-b", "task", folder]);
    let linked = || {
        Repository::open(project.git.clone(), Place::Here(other.clone()), BUDGET).unwrap()
    };
    assert!(linked().list().unwrap().is_empty());

    std::fs::write(other.join("a.txt"), "only in the checkpoint\n").unwrap();
    linked().save("codex: task").unwrap();
    std::fs::write(other.join("a.txt"), "later\n").unwrap();
    project.git(&["gc", "--quiet", "--prune=now"]);

    linked().restore(1).unwrap();
    let back = std::fs::read_to_string(other.join("a.txt")).unwrap();
    assert_eq!(back, "only in the checkpoint\n");
    assert_eq!(project.repository().list().unwrap().len(), 1);
}

#[test]
fn checkpoints_of_a_removed_worktree_go_once_they_are_old() {
    let project = Project::new();
    project.repository().save("codex: main").unwrap();
    let commit = project.repository().list().unwrap()[0].commit.clone();
    let old = format!("{REF_PREFIX}linked/gone/00000000000000000001-1");
    let recent = format!("{REF_PREFIX}linked/gone/{:020}-1", now_nanos() / 1_000);
    project.git(&["update-ref", &old, &commit]);
    project.git(&["update-ref", &recent, &commit]);

    project.write("a.txt", "two\n");
    project.repository().save("codex: again").unwrap();

    let left = project.git(&["for-each-ref", "--format=%(refname)", REF_PREFIX]);
    assert!(!left.contains(&old), "{left}");
    assert!(left.contains(&recent), "{left}");
    assert_eq!(project.repository().list().unwrap().len(), 2);
}

#[test]
fn worktree_names_become_safe_ref_names() {
    assert_eq!(ref_name("fix-login_2"), "fix-login_2");
    assert!(ref_name("my task").starts_with("my-task-"));
    assert_ne!(ref_name("my task"), ref_name("my.task"));
    assert!(!ref_name("a..b.lock").contains('.'));
}

#[test]
fn a_hook_saves_on_a_prompt_and_on_nothing_else() {
    let project = Project::new();
    let folder = project.top();
    let event = |name: &str| {
        serde_json::json!({
            "session_id": "s",
            "cwd": folder,
            "hook_event_name": name,
            "prompt": "\n  add retry with TOKEN=abc123  \nand more",
        })
        .to_string()
    };
    let save = |payload: &str| {
        on_prompt(
            project.git.clone(),
            AgentKind::ClaudeCode,
            payload.as_bytes(),
            &folder,
        )
    };

    assert_eq!(save(&event("PreToolUse")), None);
    assert!(project.repository().list().unwrap().is_empty());

    assert_eq!(save(&event("UserPromptSubmit")), None);
    let list = project.repository().list().unwrap();
    assert_eq!(
        list[0].title,
        "claude-code: add retry with TOKEN=[REDACTED]"
    );

    let outside = tempfile::tempdir().unwrap();
    let elsewhere = event("UserPromptSubmit").replace(
        &serde_json::to_string(&folder).unwrap(),
        &serde_json::to_string(outside.path()).unwrap(),
    );
    assert_eq!(
        save(&elsewhere).as_deref(),
        Some("no checkpoint: this folder is not in a Git repository")
    );
}

#[test]
fn a_very_long_prompt_cut_off_in_transit_is_still_saved() {
    let cut = br#"{"cwd":"/w","hook_event_name":"UserPromptSubmit","prompt":"paste of a long lo"#;
    let prompt = read_prompt(cut);
    assert_eq!(prompt.event.as_deref(), Some("UserPromptSubmit"));
    assert_eq!(prompt.cwd.as_deref(), Some("/w"));
    assert_eq!(prompt.prompt, None);
    assert_eq!(
        title(AgentKind::Codex, prompt.prompt.as_deref()),
        "codex: (prompt not shown)"
    );
}

#[test]
fn titles_are_one_short_line_without_control_characters() {
    let long = format!("\x1b[31m{}", "word ".repeat(60));
    let shown = title(AgentKind::Codex, Some(&long));
    assert!(!shown.chars().any(char::is_control), "{shown:?}");
    assert!(shown.chars().count() <= "codex: ".len() + MAX_TITLE_CHARS + 1);
}

#[test]
fn files_that_look_secret_are_told_apart() {
    for name in [
        ".env",
        "app/.env.production",
        "keys/server.pem",
        "id_ed25519",
        "Secrets.yaml",
        "infra/terraform.tfstate",
        "client_secret_1.json",
        ".npmrc",
    ] {
        assert!(looks_secret(name), "{name}");
    }
    for name in [
        ".env.example",
        ".envrc",
        "src/env.rs",
        "secrets_test.rs",
        "public.pub",
        "docs/keys.md",
    ] {
        assert!(!looks_secret(name), "{name}");
    }
}

#[test]
fn long_path_lists_are_split_and_submodules_are_not_listed() {
    let many: Vec<String> = (0..BATCH_PATHS + 1).map(|i| format!("f{i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(batches(&many).len(), 2);
    let long = "x".repeat(BATCH_BYTES - 1);
    assert_eq!(batches(&[&long, "y"]).len(), 2);
    assert!(batches(&[]).is_empty());

    let listing = ":100644 100644 a b M\0a.txt\0:160000 160000 c d M\0module\0\
                   :000000 100644 0 e A\0new\0";
    let changes = parse_differences(listing);
    assert_eq!(paths(&changes, ChangeKind::Changed), ["a.txt"]);
    assert_eq!(paths(&changes, ChangeKind::Added), ["new"]);
    assert_eq!(changes.len(), 2);
}
