//! Prompt discovery costs: kubeconfig projection and the WSL guest provider
//! decisions. The guest cases measure only parsing and selection over an
//! in-memory guest, the part the application controls; guest filesystem latency
//! is bounded separately by the helper's deadline.
use automexia_devops::guest::{docker_context, GuestEntry, GuestFiles, MAX_CONFIG_BYTES};
use automexia_devops::kubernetes::from_documents;
use automexia_extension_api::SessionFacts;
use criterion::{criterion_group, criterion_main, Criterion};
use std::hint::black_box;

struct Guest {
    root: bool,
    config: Option<String>,
}

impl GuestFiles for Guest {
    fn entry(&self, absolute: &str) -> GuestEntry {
        match absolute {
            "/home/fixture/.docker" if self.root => GuestEntry::Directory,
            "/home/fixture/.docker/config.json" if self.config.is_some() => {
                GuestEntry::File
            }
            _ => GuestEntry::Missing,
        }
    }

    fn read(&self, absolute: &str, limit: usize) -> Option<String> {
        if absolute != "/home/fixture/.docker/config.json" {
            return None;
        }
        self.config.clone().filter(|text| text.len() <= limit)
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

    let typical = Guest {
        root: true,
        config: Some(
            r#"{"auths":{"registry.example.invalid":{}},"credsStore":"desktop.exe","currentContext":"desktop-linux"}"#
                .into(),
        ),
    };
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
    let large = Guest {
        root: true,
        config: Some(padded),
    };
    assert_eq!(
        docker_context(&large, &session).as_deref(),
        Some("late-selection")
    );
    c.bench_function("guest docker near-ceiling config", |b| {
        b.iter(|| docker_context(black_box(&large), black_box(&session)))
    });

    // Over the ceiling the file is rejected before parsing; the client directory
    // still counts, and the selection is never guessed from a partial read.
    let oversized = Guest {
        root: true,
        config: Some(format!(
            r#"{{"currentContext":"hidden","pad":"{}"}}"#,
            "x".repeat(MAX_CONFIG_BYTES)
        )),
    };
    assert_eq!(
        docker_context(&oversized, &session).as_deref(),
        Some("default")
    );
    c.bench_function("guest docker oversized config rejected", |b| {
        b.iter(|| docker_context(black_box(&oversized), black_box(&session)))
    });

    // The common case on machines without Docker: two failed entry checks.
    let absent = Guest {
        root: false,
        config: None,
    };
    assert_eq!(docker_context(&absent, &session), None);
    c.bench_function("guest docker absent client", |b| {
        b.iter(|| docker_context(black_box(&absent), black_box(&session)))
    });
}

criterion_group!(benches, kubeconfig, guest_docker);
criterion_main!(benches);
