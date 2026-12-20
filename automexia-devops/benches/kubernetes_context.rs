//! Prompt discovery costs: kubeconfig projection, the WSL guest provider
//! decisions and the WSL guest Git lookup. The guest cases measure only parsing
//! and selection over an in-memory guest, the part the application controls;
//! guest filesystem latency is bounded separately by the helper's deadline.
use automexia_devops::guest::{
    cloud_contexts, docker_context, drive_path, guest_path_of_drive, providers_from,
    terraform_workspace, FsEntry, Scopes, MAX_CONFIG_BYTES,
};
use automexia_devops::kubernetes::from_documents;
use automexia_devops::prompt_helper::build_request;
use automexia_devops::providers::ProviderFs;
use automexia_devops::wsl_git::head_label;
use automexia_extension_api::SessionFacts;
use criterion::{criterion_group, criterion_main, Criterion};
use std::collections::BTreeMap;
use std::hint::black_box;

/// An in-memory guest: path to (kind, text).
#[derive(Default)]
struct Guest {
    files: BTreeMap<String, (FsEntry, Option<String>)>,
}

impl Guest {
    fn dir(mut self, path: &str) -> Self {
        self.files.insert(path.into(), (FsEntry::Directory, None));
        self
    }

    fn file(mut self, path: &str, text: impl Into<String>) -> Self {
        self.files
            .insert(path.into(), (FsEntry::File, Some(text.into())));
        self
    }

    fn docker(root: bool, config: Option<String>) -> Self {
        let mut guest = Self::default();
        if root {
            guest = guest.dir("/home/fixture/.docker");
        }
        match config {
            Some(text) => guest.file("/home/fixture/.docker/config.json", text),
            None => guest,
        }
    }
}

impl ProviderFs for Guest {
    type Path = String;

    const MAX_BYTES: usize = MAX_CONFIG_BYTES;

    fn join(&self, base: &String, child: &str) -> String {
        format!("{base}/{child}")
    }

    fn entry(&self, path: &String) -> FsEntry {
        self.files
            .get(path)
            .map_or(FsEntry::Missing, |(entry, _)| *entry)
    }

    fn read(&self, path: &String) -> Option<String> {
        match self.files.get(path)? {
            (FsEntry::File, Some(text)) if text.len() <= Self::MAX_BYTES => {
                Some(text.clone())
            }
            _ => None,
        }
    }
}

fn session() -> SessionFacts {
    serde_json::from_value(serde_json::json!({
        "session_id": 1, "cwd": "/work", "title": "", "distro": "Fixture-Distro",
        "shell_name": "bash", "shell_user": "fixture", "shell_path": "/bin/bash",
        "shell_integration": true, "shell_pid": 1,
        "environment": {"HOME": "/home/fixture"},
    }))
    .unwrap()
}

fn kubeconfig(c: &mut Criterion) {
    let config = "current-context: fixture\ncontexts: [{name: fixture, context: {namespace: sandbox}}]";
    assert_eq!(from_documents(&[config]).unwrap().namespace, "sandbox");
    c.bench_function("prompt kubeconfig projection", |b| {
        b.iter(|| from_documents(black_box(&[config])))
    });
    let dense = format!(
        "{}\n{}",
        config,
        format!("# {}\n", "fixture comment ".repeat(20)).repeat(2000)
    );
    assert_eq!(from_documents(&[&dense]).unwrap().namespace, "sandbox");
    c.bench_function("prompt kubeconfig comment-heavy", |b| {
        b.iter(|| from_documents(black_box(&[&dense])))
    });
    // Byte size alone does not determine parser complexity. This sub-MiB
    // document is rejected; keep that outcome distinct from successful parsing.
    let too_complex = format!("{}\n{}", config, "# fixture comment\n".repeat(40_000));
    assert!(from_documents(&[&too_complex]).is_none());
    c.bench_function("prompt reject dense comments", |b| {
        b.iter(|| from_documents(black_box(&[&too_complex])))
    });
}
fn guest_docker(c: &mut Criterion) {
    let session = session();

    let typical = Guest::docker(
        true,
        Some(
            r#"{"auths":{"registry.example.invalid":{}},"credsStore":"desktop.exe","currentContext":"desktop-linux"}"#
                .into(),
        ),
    );
    assert_eq!(
        docker_context(&typical, &session).as_deref(),
        Some("desktop-linux")
    );
    c.bench_function("guest docker typical config", |b| {
        b.iter(|| docker_context(black_box(&typical), black_box(&session)))
    });

    // Many registry entries just under the byte ceiling: the selection field is
    // last, so the parser must skip every credential value.
    let entry = r#""r000000.example.invalid":{"note":"fixture-registry-entry"},"#;
    let count = (MAX_CONFIG_BYTES - 128) / entry.len();
    let mut padded = String::from(r#"{"auths":{"#);
    for index in 0..count {
        padded.push_str(&entry.replace("000000", &format!("{index:06}")));
    }
    padded.push_str(r#""last.example.invalid":{}},"currentContext":"late-selection"}"#);
    assert!(padded.len() <= MAX_CONFIG_BYTES);
    let large = Guest::docker(true, Some(padded));
    assert_eq!(
        docker_context(&large, &session).as_deref(),
        Some("late-selection")
    );
    c.bench_function("guest docker near-ceiling config", |b| {
        b.iter(|| docker_context(black_box(&large), black_box(&session)))
    });

    // Over the ceiling the file is rejected before parsing; the client directory
    // still counts, and the selection is never guessed from a partial read.
    let oversized = Guest::docker(
        true,
        Some(format!(
            r#"{{"currentContext":"hidden","pad":"{}"}}"#,
            "x".repeat(MAX_CONFIG_BYTES)
        )),
    );
    assert_eq!(
        docker_context(&oversized, &session).as_deref(),
        Some("default")
    );
    c.bench_function("guest docker oversized config rejected", |b| {
        b.iter(|| docker_context(black_box(&oversized), black_box(&session)))
    });

    // The common case on machines without Docker: two failed entry checks.
    let absent = Guest::docker(false, None);
    assert_eq!(docker_context(&absent, &session), None);
    c.bench_function("guest docker absent client", |b| {
        b.iter(|| docker_context(black_box(&absent), black_box(&session)))
    });
}

fn guest_providers(c: &mut Criterion) {
    let session = session();
    let all = Scopes {
        docker: true,
        clouds: true,
        terraform: true,
    };
    let azure = r#"{"subscriptions":[{"id":"fixture-id","name":"fixture-subscription","isDefault":true,"environmentName":"AzureCloud"}]}"#;
    let configured = Guest::docker(true, Some(r#"{"currentContext":"colima"}"#.into()))
        .file(
            "/home/fixture/.aws/config",
            "[default]\nregion = eu-west-1\n",
        )
        .file("/home/fixture/.azure/azureProfile.json", azure)
        .file("/home/fixture/.config/gcloud/active_config", "default")
        .file(
            "/home/fixture/.config/gcloud/configurations/config_default",
            "[core]\nproject = fixture-project\n[compute]\nregion = europe-west1\n",
        )
        .dir("/work/.terraform")
        .file("/work/.terraform/environment", "staging");
    let result = providers_from(&configured, &session, all);
    assert!(result.docker.is_some() && result.terraform.is_some());
    assert_eq!(result.clouds.len(), 3);
    c.bench_function("guest providers fully configured", |b| {
        b.iter(|| providers_from(black_box(&configured), black_box(&session), all))
    });

    // The common case on a machine with none of these tools: every lookup misses.
    let bare = Guest::default();
    assert_eq!(providers_from(&bare, &session, all), Default::default());
    c.bench_function("guest providers bare guest", |b| {
        b.iter(|| providers_from(black_box(&bare), black_box(&session), all))
    });

    // The Azure profile cache grows with the number of subscriptions. Fill it to
    // the byte ceiling; the default subscription is last, so every entry is parsed.
    let entry = r#"{"id":"s000000","name":"fixture-subscription-000000","isDefault":false,"environmentName":"AzureCloud"},"#;
    let count = (MAX_CONFIG_BYTES - 256) / entry.len();
    let mut padded = String::from(r#"{"subscriptions":["#);
    for index in 0..count {
        padded.push_str(&entry.replace("000000", &format!("{index:06}")));
    }
    padded.push_str(r#"{"id":"last","name":"late-selection","isDefault":true,"environmentName":"AzureCloud"}]}"#);
    assert!(padded.len() <= MAX_CONFIG_BYTES);
    let large = Guest::default().file("/home/fixture/.azure/azureProfile.json", padded);
    let clouds = cloud_contexts(&large, &session);
    assert_eq!(clouds[0].profile, "late-selection");
    c.bench_function("guest azure near-ceiling profile", |b| {
        b.iter(|| cloud_contexts(black_box(&large), black_box(&session)))
    });

    let terraform = Guest::default()
        .dir("/work/.terraform")
        .file("/work/.terraform/environment", "staging");
    assert_eq!(
        terraform_workspace(&terraform, &session).as_deref(),
        Some("staging")
    );
    c.bench_function("guest terraform workspace", |b| {
        b.iter(|| terraform_workspace(black_box(&terraform), black_box(&session)))
    });

    // Building the helper request runs on every refresh of a WSL session.
    let mut selected = session.clone();
    selected.environment.extend(
        [
            ("KUBECONFIG", "/home/fixture/.kube/config"),
            ("AWS_PROFILE", "fixture"),
            ("AWS_REGION", "eu-west-1"),
            ("CLOUDSDK_CORE_PROJECT", "fixture-project"),
            ("TF_WORKSPACE", "staging"),
            ("PATH", "/usr/bin:/bin"),
        ]
        .map(|(name, value)| (name.to_owned(), value.to_owned())),
    );
    assert!(build_request(&selected, true, true).is_some());
    c.bench_function("guest helper request", |b| {
        b.iter(|| build_request(black_box(&selected), true, true))
    });
}

fn guest_git(c: &mut Criterion) {
    let head = "ref: refs/heads/feature/prompt-tags\n";

    // The common case: the working directory is the repository root.
    let root = Guest::default()
        .dir("/mnt/c/workstation/automexia/.git")
        .file("/mnt/c/workstation/automexia/.git/HEAD", head);
    assert_eq!(
        head_label(&root, "/mnt/c/workstation/automexia").as_deref(),
        Some("feature/prompt-tags")
    );
    c.bench_function("guest git repository at working directory", |b| {
        b.iter(|| head_label(black_box(&root), black_box("/mnt/c/workstation/automexia")))
    });

    // A source directory several levels below the repository: one lookup per level.
    let deep_cwd = "/mnt/c/workstation/automexia/apps/automexia-terminal/src/renderer/x";
    assert_eq!(
        head_label(&root, deep_cwd).as_deref(),
        Some("feature/prompt-tags")
    );
    c.bench_function("guest git repository below deep directory", |b| {
        b.iter(|| head_label(black_box(&root), black_box(deep_cwd)))
    });

    // A worktree written by Git for Windows points at the drive path.
    let worktree = Guest::default()
        .file(
            "/home/fixture/wt/.git",
            "gitdir: C:/workstation/main/.git/worktrees/wt\n",
        )
        .file("/mnt/c/workstation/main/.git/worktrees/wt/HEAD", head);
    assert_eq!(
        head_label(&worktree, "/home/fixture/wt/src").as_deref(),
        Some("feature/prompt-tags")
    );
    c.bench_function("guest git windows worktree pointer", |b| {
        b.iter(|| head_label(black_box(&worktree), black_box("/home/fixture/wt/src")))
    });

    // Outside any repository the walk is capped at its ancestor limit.
    let nothing = Guest::default();
    let far = format!("/{}", "d/".repeat(200));
    assert_eq!(head_label(&nothing, &far), None);
    c.bench_function("guest git no repository", |b| {
        b.iter(|| head_label(black_box(&nothing), black_box(&far)))
    });

    c.bench_function("guest drive path mapping", |b| {
        b.iter(|| {
            let host = drive_path(black_box("/mnt/c/workstation/automexia/.git/HEAD"));
            guest_path_of_drive(black_box("C:/workstation/main/.git/worktrees/wt"))
                .zip(host)
        })
    });
}

criterion_group!(
    benches,
    kubeconfig,
    guest_docker,
    guest_providers,
    guest_git
);
criterion_main!(benches);
