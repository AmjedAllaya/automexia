//! What order to read a change in, and which files to look at closely.
//!
//! Shapes and contracts come first, because the code follows from them, then
//! the code, its tests and its documentation. Generated files come last.

use crate::pull::ChangedFile;

/// What a file is, in reading order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Contract,
    Code,
    Test,
    Docs,
    Generated,
}

const LOCK_FILES: [&str; 8] = [
    "cargo.lock",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "go.sum",
    "poetry.lock",
    "gemfile.lock",
    "composer.lock",
];

const DEPENDENCY_FILES: [&str; 8] = [
    "cargo.toml",
    "package.json",
    "go.mod",
    "requirements.txt",
    "pyproject.toml",
    "gemfile",
    "pom.xml",
    "build.gradle",
];

/// Words in a path that mean a mistake there costs more.
const SENSITIVE: [&str; 8] = [
    "auth",
    "login",
    "session",
    "token",
    "secret",
    "password",
    "crypto",
    "permission",
];

/// The path in lower case, led by a slash so that a folder is matched alike at
/// the top and further down, and its file name.
fn parts(path: &str) -> (String, String) {
    let full = format!("/{}", path.to_ascii_lowercase());
    let name = full.rsplit('/').next().unwrap_or_default().to_owned();
    (full, name)
}

pub fn kind(path: &str) -> Kind {
    let (full, name) = parts(path);
    let ends = |endings: &[&str]| endings.iter().any(|end| name.ends_with(end));
    let inside = |folders: &[&str]| folders.iter().any(|one| full.contains(one));
    if LOCK_FILES.contains(&name.as_str())
        || inside(&["/generated/", "/vendor/", "/node_modules/", "/dist/"])
        || ends(&[
            ".min.js", ".min.css", ".snap", ".pb.go", "_pb2.py", ".g.dart",
        ])
    {
        Kind::Generated
    } else if inside(&["/test/", "/tests/", "/__tests__/", "/spec/"])
        || name.starts_with("test_")
        || ends(&["_test.go", "_test.rs", "_tests.rs", "_test.py", "_spec.rb"])
        || name.contains(".test.")
        || name.contains(".spec.")
    {
        Kind::Test
    } else if inside(&["/docs/"]) || ends(&[".md", ".rst", ".adoc", ".txt"]) {
        Kind::Docs
    } else if ends(&[".proto", ".graphql", ".d.ts", ".sql"])
        || ["schema.", "types.", "interfaces.", "openapi."]
            .iter()
            .any(|start| name.starts_with(start))
    {
        Kind::Contract
    } else {
        Kind::Code
    }
}

/// Why `file` deserves a closer look, if it does.
pub fn risk(file: &ChangedFile) -> Option<&'static str> {
    let (full, name) = parts(&file.path);
    let kind = kind(&file.path);
    if matches!(kind, Kind::Docs | Kind::Generated) {
        return None;
    }
    if kind == Kind::Test {
        let less = file.removed || file.deletions > file.additions;
        return less.then_some("takes tests away");
    }
    if full.contains("/.github/workflows/")
        || full.contains("/.gitlab-ci")
        || name == "azure-pipelines.yml"
    {
        Some("changes what CI runs")
    } else if DEPENDENCY_FILES.contains(&name.as_str()) {
        Some("changes dependencies")
    } else if full.contains("/migrations/") || full.contains("/migrate/") {
        Some("changes the database")
    } else if SENSITIVE.iter().any(|word| full.contains(word)) {
        Some("touches sign-in or secrets")
    } else {
        None
    }
}

/// Put `files` in the order to read them: by kind, risky ones first within
/// each, then by path.
pub fn order(files: &mut [ChangedFile]) {
    files.sort_by_cached_key(|file| {
        (kind(&file.path), risk(file).is_none(), file.path.clone())
    });
}

/// A rough time to read a change of this many lines.
pub fn minutes(additions: u64, deletions: u64) -> u64 {
    additions.saturating_add(deletions).div_ceil(30).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, additions: u64, deletions: u64) -> ChangedFile {
        ChangedFile {
            path: path.to_owned(),
            previous: None,
            added: false,
            removed: false,
            additions,
            deletions,
            patch: None,
        }
    }

    #[test]
    fn files_are_read_from_shapes_to_generated() {
        let mut files: Vec<_> = [
            "Cargo.lock",
            "docs/auth.md",
            "src/view.rs",
            "tests/view.rs",
            "src/auth/login.rs",
            "api/schema.graphql",
        ]
        .iter()
        .map(|path| file(path, 2, 1))
        .collect();
        order(&mut files);
        let seen: Vec<_> = files.iter().map(|one| one.path.as_str()).collect();
        assert_eq!(
            seen,
            [
                "api/schema.graphql",
                "src/auth/login.rs",
                "src/view.rs",
                "tests/view.rs",
                "docs/auth.md",
                "Cargo.lock",
            ]
        );
    }

    #[test]
    fn risks_are_named() {
        let why = |path: &str| risk(&file(path, 1, 0));
        assert_eq!(why("src/Session.cs"), Some("touches sign-in or secrets"));
        assert_eq!(
            why(".github/workflows/ci.yml"),
            Some("changes what CI runs")
        );
        assert_eq!(why("web/package.json"), Some("changes dependencies"));
        assert_eq!(why("db/migrations/001.sql"), Some("changes the database"));
        assert_eq!(why("docs/login.md"), None);
        assert_eq!(why("src/view.rs"), None);
        assert_eq!(risk(&file("tests/a.rs", 1, 9)), Some("takes tests away"));
    }

    #[test]
    fn reading_time_is_at_least_a_minute() {
        assert_eq!(minutes(0, 0), 1);
        assert_eq!(minutes(180, 40), 8);
    }
}
