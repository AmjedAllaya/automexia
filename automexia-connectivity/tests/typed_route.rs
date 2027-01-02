//! A typed server behind other servers, or with a key file of its own.
use automexia_connectivity::connections::{
    key_file, key_file_identity, parse_profile_json, prepare_direct_openssh,
    validate_direct_openssh_arguments, validate_jump_route, validate_key_file,
    ConnectionModelErrorCode, ConnectionProfileV1, IdentityKind, TransportDescriptor,
    DIRECT_OPENSSH_COMPATIBILITY_OPTION, KEY_FILE_IDENTITY_OWNER,
    MAX_DIRECT_OPENSSH_JUMPS, MAX_KEY_FILE_BYTES,
};
use serde_json::{json, Value};

fn profile(jumps: &[&str], key: Option<&str>, tunnels: Value) -> ConnectionProfileV1 {
    let value = json!({
        "schema_version": 1,
        "id": "profile-typed",
        "revision": 1,
        "display_name": "web",
        "description": "",
        "tags": [],
        "favorite": false,
        "environment": {
            "kind": "development", "label": "Development", "risk": "development"
        },
        "provider": "ssh",
        "transport": {
            "kind": "open-ssh-explicit",
            "host": "web.example.com",
            "port": 2222,
            "user": "deploy",
            "proxy_jump": jumps
        },
        "public_target": "deploy@web.example.com:2222",
        "identity": {
            "kind": "agent",
            "reference": "identity-typed",
            "public_label": "OpenSSH agent or default identity",
            "owner": "open-ssh"
        },
        "capsule": {
            "revision": 1, "public_environment": [], "context_references": []
        },
        "recipe_references": [],
        "tunnels": tunnels,
        "destination_preference": "pane-tab",
        "source": {"kind": "user", "reference": "user-library", "revision": "1"},
        "approval_fingerprint": null,
        "created_at_ms": 1,
        "updated_at_ms": 2,
        "last_used_at_ms": null
    });
    let mut profile = parse_profile_json(value.to_string().as_bytes())
        .unwrap()
        .into_inner();
    if let Some(path) = key {
        profile.identity = key_file_identity(path).unwrap();
    }
    profile
}

/// The arguments after the fixed options.
fn tail(profile: &ConnectionProfileV1) -> Vec<String> {
    prepare_direct_openssh(profile)
        .unwrap()
        .arguments()
        .iter()
        .skip_while(|argument| *argument != "-l")
        .cloned()
        .collect()
}

#[test]
fn a_route_and_a_key_file_come_before_the_destination() {
    let plain = profile(&[], None, json!([]));
    assert_eq!(
        tail(&plain),
        ["-l", "deploy", "-p", "2222", "web.example.com"]
    );

    let both = profile(
        &["admin@bastion.example.com:2200", "[2001:db8::7]:22"],
        Some("~/.ssh/id_web"),
        json!([]),
    );
    assert_eq!(
        tail(&both),
        [
            "-l",
            "deploy",
            "-p",
            "2222",
            "-J",
            "admin@bastion.example.com:2200,[2001:db8::7]:22",
            "-oIdentitiesOnly=yes",
            "-i",
            "~/.ssh/id_web",
            "web.example.com"
        ]
    );
    let prepared = prepare_direct_openssh(&both).unwrap();
    assert_eq!(prepared.route().jump_count(), 2);
    // ssh refuses a route after an option that resets it.
    for reset in ["-oProxyJump=none", "-oProxyCommand=none"] {
        assert!(!prepared.arguments().iter().any(|a| a == reset), "{reset}");
        let plain = prepare_direct_openssh(&plain).unwrap();
        assert!(plain.arguments().iter().any(|a| a == reset), "{reset}");
    }
}

#[test]
fn a_route_keeps_the_port_forwards() {
    let tunnels = json!([{
        "schema_version": 1, "id": "db", "kind": "local", "bind_address": "127.0.0.1",
        "listen_port": 8080, "destination_host": "db.example.com",
        "destination_port": 5432, "lifetime": "session"
    }]);
    let through = profile(&["bastion.example.com"], None, tunnels);
    let arguments = tail(&through);
    assert_eq!(
        arguments[4..],
        [
            "-L",
            "127.0.0.1:8080:db.example.com:5432",
            "-J",
            "bastion.example.com",
            "web.example.com"
        ]
    );
    let prepared = prepare_direct_openssh(&through).unwrap();
    assert_eq!(prepared.arguments()[..2], ["-F", "none"]);
    assert!(!prepared
        .arguments()
        .iter()
        .any(|argument| argument.contains("ProxyJump")
            || argument.contains("ProxyCommand")));
}

#[test]
fn the_command_is_quoted_only_where_a_shell_would_read_it() {
    let command = |profile: &ConnectionProfileV1| {
        prepare_direct_openssh(profile)
            .unwrap()
            .user_owned_command()
    };
    let text = command(&profile(
        &["bastion.example.com"],
        Some("~/.ssh/id_web"),
        json!([]),
    ));
    assert!(text.starts_with(&format!("ssh \"{DIRECT_OPENSSH_COMPATIBILITY_OPTION}\" ")));
    assert!(text.ends_with(
        " -J bastion.example.com -oIdentitiesOnly=yes -i ~/.ssh/id_web web.example.com"
    ));
    assert_eq!(text.matches('"').count(), 2);

    // A bracket is a pattern to zsh, and a space splits a word everywhere.
    let text = command(&profile(
        &["a.example.com", "[2001:db8::7]:22"],
        Some("C:/Users/Alex Example/keys/web (new).pem"),
        json!([]),
    ));
    assert!(text.contains(" -J \"a.example.com,[2001:db8::7]:22\" "));
    assert!(text.contains(" -i \"C:/Users/Alex Example/keys/web (new).pem\" "));
    // At the start of a word these name a command or a variable.
    for path in ["=web", "@web", "+web"] {
        let text = command(&profile(&[], Some(path), json!([])));
        assert!(text.contains(&format!(" -i \"{path}\" ")), "{text}");
    }
}

#[test]
fn a_reviewed_launch_does_not_know_a_typed_route_or_a_key_file() {
    for typed in [
        profile(&["bastion.example.com"], None, json!([])),
        profile(&[], Some("~/.ssh/id_web"), json!([])),
    ] {
        let prepared = prepare_direct_openssh(&typed).unwrap();
        assert!(validate_direct_openssh_arguments(prepared.arguments()).is_err());
    }
    let plain = prepare_direct_openssh(&profile(&[], None, json!([]))).unwrap();
    validate_direct_openssh_arguments(plain.arguments()).unwrap();
    // What a review signs does not change for a server without either.
    assert!(!serde_json::to_string(plain.route())
        .unwrap()
        .contains("typed"));
}

#[test]
fn hostile_routes_are_refused() {
    for jump in [
        "",
        "-oProxyCommand=id",
        "a b",
        "a,b",
        "a;id",
        "$(id)",
        "user@",
        "a@b@c",
        "2001:db8::7",
        "[2001:db8::7",
        "host:0",
        "host:port",
        "h\u{1b}[31m",
        "\u{202e}host",
    ] {
        assert!(validate_jump_route(&[jump.to_owned()]).is_err(), "{jump:?}");
        assert!(prepare_direct_openssh(&{
            let mut typed = profile(&["ok"], None, json!([]));
            if let TransportDescriptor::OpenSshExplicit { proxy_jump, .. } =
                &mut typed.transport
            {
                *proxy_jump = vec![jump.to_owned()];
            }
            typed
        })
        .is_err());
    }
    let jumps = vec!["host".to_owned(); MAX_DIRECT_OPENSSH_JUMPS];
    validate_jump_route(&jumps).unwrap();
    let error = validate_jump_route(&[jumps, vec!["host".into()]].concat()).unwrap_err();
    assert_eq!(error.code, ConnectionModelErrorCode::LimitExceeded);
}

#[test]
fn a_key_file_is_one_plain_path() {
    for path in [
        "~/.ssh/id_ed25519",
        "/home/alex/keys/web.pem",
        "C:/Users/Alex Example/web.pem",
        "//server/share/web.pem",
        "key.pem",
        "/home/élodie/鍵",
        "/a+b=c,d@e(f)",
    ] {
        validate_key_file(path).unwrap_or_else(|error| panic!("{path}: {error}"));
        assert_eq!(key_file(&key_file_identity(path).unwrap()), Some(path));
    }
    for path in [
        "",
        " ",
        "-oProxyCommand=id",
        "/keys/",
        "/a\"b",
        "/a'b",
        "/a`id`",
        "/$HOME/a",
        "/%d/a",
        "/a!b",
        "/a;b",
        "/a|b",
        "/a&b",
        "/a\\b",
        "/a\nb",
        "/a\u{1b}b",
        "/a\u{202e}b",
        "/a\u{201c}b",
        "/a\u{a0}b",
    ] {
        assert!(validate_key_file(path).is_err(), "{path:?}");
        assert!(key_file_identity(path).is_err(), "{path:?}");
    }
    validate_key_file(&"k".repeat(MAX_KEY_FILE_BYTES)).unwrap();
    let error = validate_key_file(&"k".repeat(MAX_KEY_FILE_BYTES + 1)).unwrap_err();
    assert_eq!(error.code, ConnectionModelErrorCode::LimitExceeded);
}

#[test]
fn a_stored_key_file_is_checked_again_when_it_is_used() {
    let mut hostile = profile(&[], Some("~/.ssh/id_web"), json!([]));
    hostile.identity.public_label = "/a\" -oProxyCommand=\"id".into();
    assert!(prepare_direct_openssh(&hostile).is_err());

    let mut wrong_kind = profile(&[], Some("~/.ssh/id_web"), json!([]));
    wrong_kind.identity.kind = IdentityKind::Agent;
    assert_eq!(key_file(&wrong_kind.identity), None);
    assert!(prepare_direct_openssh(&wrong_kind).is_err());

    // A label is only a path for the owner that says so.
    let mut label = profile(&[], None, json!([]));
    label.identity.kind = IdentityKind::EncryptedFile;
    label.identity.public_label = "~/.ssh/id_web".into();
    assert_ne!(label.identity.owner, KEY_FILE_IDENTITY_OWNER);
    assert!(!tail(&label).iter().any(|argument| argument == "-i"));
}
