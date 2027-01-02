use super::*;
use std::ffi::OsStr;

const AWS: &str = r#"[
  {"id":"i-0b","public":"203.0.113.20","ipv6":null,"private":"10.0.0.20","system":null,
   "tags":[{"Key":"Name","Value":"web"},{"Key":"Environment","Value":"Prod"}]},
  {"id":"i-0a","public":"203.0.113.10","ipv6":null,"private":"10.0.0.10","system":null,
   "tags":[{"Key":"Name","Value":"web"},{"Key":"env","Value":"staging"}]},
  {"id":"i-0c","public":null,"ipv6":"2001:db8::c","private":"10.0.0.30","system":null,"tags":null},
  {"id":"i-0d","public":null,"ipv6":null,"private":"10.0.0.40","system":null,"tags":[]},
  {"id":"i-0e","public":"203.0.113.50","ipv6":null,"private":"10.0.0.50","system":"windows","tags":[]}
]"#;

// As gcloud prints it with the requested projection.
const GCLOUD: &str = r#"[
  {"id":"1234","labels":{"env":"prod"},"name":"web-1",
   "disks":[{"guestOsFeatures":[{"type":"UEFI_COMPATIBLE"}]}],
   "networkInterfaces":[{"networkIP":"10.0.0.2"},
     {"accessConfigs":[{"natIP":"203.0.113.5"}],"networkIP":"10.1.0.2"}]},
  {"id":"5","name":"office","disks":[{"guestOsFeatures":[{"type":"WINDOWS"}]}],
   "networkInterfaces":[{"networkIP":"10.0.0.3"}]},
  {"id":"6","name":"worker","networkInterfaces":[{"accessConfigs":[{}],"networkIP":"10.0.0.4"}]}
]"#;

const AZURE: &str = r#"[
  {"id":"11111111-aaaa","name":"api","public":"203.0.113.7,203.0.113.8","private":"10.2.0.4",
   "user":"azureuser","system":"Linux","tags":{"Stage":"test bed"}},
  {"id":"22222222-bbbb","name":"desk","public":"","private":"10.2.0.5",
   "user":"admin","system":"Windows","tags":null}
]"#;

fn found(cloud: Cloud, answer: &str, private: bool) -> Vec<(String, String, String)> {
    read(cloud, answer.as_bytes(), private)
        .unwrap()
        .machines
        .into_iter()
        .map(|machine| {
            (
                machine.name.unwrap_or(machine.fallback_name),
                machine.line.host,
                machine.tags.join(" "),
            )
        })
        .collect()
}

fn row(name: &str, host: &str, tags: &str) -> (String, String, String) {
    (name.into(), host.into(), tags.into())
}

#[test]
fn each_cloud_is_read_the_way_it_answers() {
    assert_eq!(
        found(Cloud::Aws, AWS, false),
        [
            row("i-0c", "2001:db8::c", "aws"),
            row("web", "203.0.113.10", "aws staging"),
            row("web", "203.0.113.20", "aws production"),
        ]
    );
    assert_eq!(
        found(Cloud::Gcloud, GCLOUD, false),
        [row("web-1", "203.0.113.5", "gcloud production")]
    );
    // A value that would not work as a tag at the prompt is not used as one.
    assert_eq!(
        found(Cloud::Azure, AZURE, false),
        [row("api", "203.0.113.7", "azure")]
    );
    let azure = read(Cloud::Azure, AZURE.as_bytes(), false).unwrap();
    assert_eq!(azure.machines[0].usual_user.as_deref(), Some("azureuser"));
    for cloud in [Cloud::Aws, Cloud::Gcloud, Cloud::Azure] {
        assert!(found(cloud, "[]", false).is_empty());
    }
}

#[test]
fn what_is_left_out_is_said() {
    let public = read(Cloud::Aws, AWS.as_bytes(), false).unwrap();
    assert_eq!(
        public.notes,
        [
            "Left out: 1 without a public address. Add --private to use the private one.",
            "Left out: 1 running Windows."
        ]
    );
    let private = read(Cloud::Aws, AWS.as_bytes(), true).unwrap();
    assert_eq!(private.notes, ["Left out: 1 running Windows."]);
    assert_eq!(private.machines.len(), 4);
    assert!(private
        .machines
        .iter()
        .all(|machine| machine.line.host.starts_with("10.0.0.")));
}

#[test]
fn only_a_list_of_servers_counts_as_an_answer() {
    for answer in [
        "",
        "web 10.0.0.1",
        "{}",
        r#"{"id":"i-1"}"#,
        r#"[{"name":"x"}]"#,
        "null",
    ] {
        for cloud in [Cloud::Aws, Cloud::Gcloud, Cloud::Azure] {
            assert_eq!(
                read(cloud, answer.as_bytes(), false).unwrap_err(),
                ImportError::NotUnderstood(cloud.program()),
                "{answer}"
            );
        }
    }
}

#[test]
fn a_cloud_is_only_asked_to_list() {
    for (cloud, start) in [
        (Cloud::Aws, &["ec2", "describe-instances"][..]),
        (Cloud::Gcloud, &["compute", "instances", "list"][..]),
        (Cloud::Azure, &["vm", "list"][..]),
    ] {
        let options = [OsString::from("--region"), OsString::from("eu west;1")];
        let arguments = cloud.arguments(&options);
        assert!(arguments
            .iter()
            .map(OsString::as_os_str)
            .take(start.len())
            .eq(start.iter().map(OsStr::new)));
        // What the person added follows, each word as it was typed.
        assert_eq!(arguments[arguments.len() - 2..], options);
        // On Windows two of them are scripts, where these would need more care.
        assert!(cloud
            .request()
            .iter()
            .all(|word| !word.contains(['"', '%', '\n', '\'', '^', '!'])));
    }
}

#[test]
fn an_error_of_the_cloud_is_shown_short_and_plain() {
    let text = said(
        "\n\u{1b}[31mUnable to locate credentials\u{1b}[0m\r\n\n  Run \"aws configure\".\n3\n4\n5\n"
            .as_bytes(),
    );
    assert_eq!(
        text,
        "[31mUnable to locate credentials[0m\n    Run \"aws configure\".\n  3\n  4"
    );
    assert!(said(&[b'x'; 10_000]).len() <= MAX_SAID_CHARS);
    assert!(said(&[0xff, 0xfe]).chars().count() == 2);
}

/// `gcloud` and `az` are command scripts on Windows, which read their words
/// through `cmd`.
#[cfg(windows)]
#[test]
fn a_command_script_gets_each_word_as_it_is() {
    let folder = tempfile::tempdir().unwrap();
    let script = folder.path().join("words.cmd");
    std::fs::write(
        &script,
        "@echo off\r\n:next\r\nif \"%~1\"==\"\" goto :eof\r\necho [%~1]\r\nshift\r\ngoto next\r\n",
    )
    .unwrap();
    for cloud in [Cloud::Gcloud, Cloud::Azure] {
        let arguments = cloud.arguments(&["--resource-group".into(), "my group".into()]);
        let output = std::process::Command::new(script.canonicalize().unwrap())
            .args(&arguments)
            .output()
            .unwrap();
        let said = String::from_utf8(output.stdout).unwrap();
        let expected = arguments
            .iter()
            .map(|word| format!("[{}]", word.to_str().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(said.lines().collect::<Vec<_>>(), expected);
    }
}
