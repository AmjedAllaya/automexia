use super::*;
use crate::automexia::connections::direct_openssh::{
    prepare_literal_server, LiteralServer,
};

fn jumps(text: &str) -> Vec<String> {
    parse_jumps(text).unwrap()
}

#[test]
fn jump_hosts_are_read_in_the_order_they_are_written() {
    assert!(jumps("").is_empty());
    assert!(jumps(" , ").is_empty());
    assert_eq!(jumps("bastion"), ["bastion"]);
    assert_eq!(
        jumps("bastion, ops@edge.example.com:2200"),
        ["bastion", "ops@edge.example.com:2200"]
    );
    assert_eq!(jumps("a b"), ["a", "b"]);
    assert_eq!(
        jumps("ssh://ops@edge.example.com:2200/"),
        ["ops@edge.example.com:2200"]
    );
    assert_eq!(
        jumps("2001:db8::7,[2001:db8::8]:22"),
        ["[2001:db8::7]", "[2001:db8::8]:22"]
    );
}

#[test]
fn a_jump_host_that_is_not_one_is_refused() {
    for text in ["-oProxyCommand=id", "a;id", "$(id)", "user@", "host:0", "é"] {
        assert_eq!(
            parse_jumps(text),
            Err(LiteralPreparationError::UnsafeJumpHost),
            "{text}"
        );
    }
    assert_eq!(
        parse_jumps(&"a ".repeat(9)),
        Err(LiteralPreparationError::TooManyJumpHosts)
    );
}

#[test]
fn a_saved_jump_host_becomes_its_address_and_its_own_route() {
    let bastion = prepare_literal_server(&LiteralServer {
        host: "203.0.113.5",
        user: "admin",
        port: "2222",
        jumps: &["edge".into()],
        ..LiteralServer::default()
    })
    .unwrap();
    let saved = |name: &str| {
        (name == "bastion")
            .then(|| bastion.profile())
            .filter(|_| true)
    };
    assert_eq!(
        through_saved(jumps("bastion,other"), saved).unwrap(),
        ["edge", "admin@203.0.113.5:2222", "other"]
    );
    // The route it brings along counts too.
    assert_eq!(
        through_saved(vec!["bastion".into(); 8], saved),
        Err(LiteralPreparationError::TooManyJumpHosts)
    );
}

fn settled(
    text: &str,
    folder: KeyFolder<'_>,
    windows: bool,
) -> Result<String, LiteralPreparationError> {
    let home = if windows {
        r"C:\Users\Alex"
    } else {
        "/home/alex"
    };
    settle(text, folder, Some(Path::new(home)), windows)
}

#[test]
fn a_key_file_is_kept_from_the_home_folder_or_whole() {
    for (text, path) in [
        ("~/.ssh/id_web", "~/.ssh/id_web"),
        (" \"~/.ssh/id web\" ", "~/.ssh/id web"),
        ("'~/.ssh/id_web'", "~/.ssh/id_web"),
        ("/home/alex/.ssh/id_web", "~/.ssh/id_web"),
        ("/home/alexander/id_web", "/home/alexander/id_web"),
        ("/srv/keys/web.pem", "/srv/keys/web.pem"),
        ("$HOME/.ssh/id_web", "~/.ssh/id_web"),
        ("${HOME}/.ssh/id_web", "~/.ssh/id_web"),
        ("%d/.ssh/id_web", "~/.ssh/id_web"),
        ("id_web", "~/.ssh/id_web"),
        ("./id_web", "~/.ssh/id_web"),
    ] {
        assert_eq!(
            settled(text, KeyFolder::OpenSsh, false).as_deref(),
            Ok(path),
            "{text}"
        );
    }
}

#[test]
fn a_key_file_typed_at_a_prompt_starts_in_the_current_folder() {
    let current = KeyFolder::Current(Path::new("/home/alex/Downloads"));
    for (text, path) in [
        ("web.pem", "~/Downloads/web.pem"),
        ("./web.pem", "~/Downloads/web.pem"),
        ("keys/web.pem", "~/Downloads/keys/web.pem"),
        ("../web.pem", "~/Downloads/../web.pem"),
        ("/srv/web.pem", "/srv/web.pem"),
    ] {
        assert_eq!(settled(text, current, false).as_deref(), Ok(path), "{text}");
    }
    let root = KeyFolder::Current(Path::new("/"));
    assert_eq!(settled("web.pem", root, false).as_deref(), Ok("/web.pem"));
}

#[test]
fn a_windows_path_is_kept_with_forward_slashes() {
    let current = KeyFolder::Current(Path::new(r"D:\Keys"));
    for (text, path) in [
        (r"C:\Users\Alex\.ssh\id_web", "~/.ssh/id_web"),
        (r"c:\users\alex\.ssh\id_web", "~/.ssh/id_web"),
        (r"%USERPROFILE%\.ssh\id_web", "~/.ssh/id_web"),
        (r"$env:USERPROFILE\.ssh\id_web", "~/.ssh/id_web"),
        (r"D:\Alex Example\web.pem", "D:/Alex Example/web.pem"),
        (r"\\server\share\web.pem", "//server/share/web.pem"),
        ("web.pem", "D:/Keys/web.pem"),
    ] {
        assert_eq!(settled(text, current, true).as_deref(), Ok(path), "{text}");
    }
}

#[test]
fn a_key_file_that_cannot_be_kept_says_why() {
    let open_ssh = KeyFolder::OpenSsh;
    assert_eq!(
        settled("keys/web.pem", open_ssh, false),
        Err(LiteralPreparationError::RelativeKeyFile)
    );
    for text in [
        "~/$KEY", "~/a\"b", "~/a'b", "~/a\\b", "~/a\nb", "~/keys/", "",
    ] {
        assert_eq!(
            settled(text, open_ssh, false),
            Err(LiteralPreparationError::UnsafeKeyFile),
            "{text:?}"
        );
    }
    // Without a home folder the whole path stays.
    assert_eq!(
        settle("/home/alex/web.pem", open_ssh, None, false).as_deref(),
        Ok("/home/alex/web.pem")
    );
}
