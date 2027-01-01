//! A word of an action is quoted only where its shell needs it, and the shell
//! always passes it on exactly as it was written.

use automexia_command_productivity::actions::{
    expand_for_shell, ActionProvenance, ActionScope, ActionTemplate, ArgumentToken,
    ExecutionMode, PlaceholderBindings, QuickAction, RiskClass, ShellKind,
};
use std::process::Command;

fn command(program: &str, words: &[&str], shell: ShellKind) -> String {
    let action = QuickAction {
        id: "quoting".into(),
        display_name: "Quoting".into(),
        description: String::new(),
        tags: Vec::new(),
        scope: ActionScope::GlobalUser,
        shells: vec![shell],
        template: ActionTemplate::TypedArgv {
            executable_id: program.into(),
            arguments: words
                .iter()
                .map(|word| ArgumentToken::Literal {
                    value: (*word).into(),
                })
                .collect(),
        },
        placeholders: Vec::new(),
        working_directory_policy: Default::default(),
        risk: RiskClass::ReadOnly,
        execution: ExecutionMode::Insert,
        provenance: ActionProvenance::User,
        enabled: true,
        alias_projection: None,
        table_row: None,
    };
    expand_for_shell(&action, shell, &PlaceholderBindings::default())
        .unwrap()
        .command
}

/// Words people use, and words that are close to something a shell reads.
const WORDS: [&str; 46] = [
    "logs",
    "--tail",
    "20",
    "-n",
    "web-7d9f",
    "deployment/web",
    "user@web-01.example.test",
    "pod:/tmp/file.log",
    "--output=json",
    "a=b",
    "x,y",
    "10.0.0.5",
    "5m",
    "1kb",
    "0x10",
    "007",
    "0",
    "123456789",
    "99999999999999999999",
    "1e3",
    "1.0",
    ".5",
    ".env",
    "..",
    "./deploy.sh",
    "-1",
    "-",
    "--",
    "-a:b",
    "-a.b",
    "-n=x.y",
    "--set=image.tag=1.2",
    "=ls",
    "@args",
    "+x",
    "C:\\Users\\Example",
    "ends\\",
    "項目",
    "",
    "two words",
    "it's",
    "$HOME",
    "~",
    "*.rs",
    "{a,b}",
    "a;b",
];

#[test]
fn ordinary_words_are_written_as_a_person_types_them() {
    let words = ["logs", "web-7d9f", "--tail", "20", "-n", "prod", "a/b"];
    for shell in [
        ShellKind::Bash,
        ShellKind::Zsh,
        ShellKind::Fish,
        ShellKind::Powershell,
        ShellKind::Cmd,
    ] {
        assert_eq!(
            command("kubectl", &words, shell),
            "kubectl logs web-7d9f --tail 20 -n prod a/b",
            "{shell:?}"
        );
    }
}

#[test]
fn a_word_its_shell_would_read_differently_is_quoted() {
    for (shell, words, expected) in [
        (
            ShellKind::Bash,
            &["a b", "", "$HOME", "~", "*", "#x", "a;b", "=x"][..],
            "x 'a b' '' '$HOME' '~' '*' '#x' 'a;b' '=x'",
        ),
        (
            ShellKind::Powershell,
            &["1kb", "x,y", "@a", "-a.b", "-a:b", "--", "007", "%"],
            "x '1kb' 'x,y' '@a' '-a.b' '-a:b' '--' '007' '%'",
        ),
        (
            ShellKind::Cmd,
            &["a=b", "x,y", "a b", "C:\\dir\\", ""],
            "x \"a=b\" \"x,y\" \"a b\" C:\\dir\\ \"\"",
        ),
    ] {
        assert_eq!(command("x", words, shell), expected, "{shell:?}");
    }
}

/// Asks each shell on this machine what it makes of the words. A shell that is not
/// installed is skipped; Bash is on every machine that runs these tests in CI.
#[cfg(unix)]
#[test]
fn every_shell_passes_the_words_on_exactly_as_written() {
    let mut asked = 0;
    for (program, flags, shell) in [
        (
            "bash",
            &["--norc", "--noprofile", "-c"][..],
            ShellKind::Bash,
        ),
        ("zsh", &["-f", "-c"], ShellKind::Zsh),
        ("fish", &["--no-config", "-c"], ShellKind::Fish),
        (
            "pwsh",
            &["-NoProfile", "-NonInteractive", "-Command"],
            ShellKind::Powershell,
        ),
    ] {
        // `env` is a program in every shell, where `printf` is often built in.
        let mut words = vec!["printf", "[%s]\n"];
        words.extend(WORDS);
        let line = command("env", &words[..1], shell) + " '[%s]\\n' ";
        let rest = command("x", &WORDS, shell);
        let line = line + rest.strip_prefix("x ").unwrap();
        let Ok(output) = Command::new(program).args(flags).arg(&line).output() else {
            continue;
        };
        let expected: String = WORDS.iter().map(|word| format!("[{word}]\n")).collect();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{program}: {line}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        asked += 1;
    }
    assert!(asked > 0, "no shell was there to ask");
}
