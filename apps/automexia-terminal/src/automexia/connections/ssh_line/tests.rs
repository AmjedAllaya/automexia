use super::*;
use automexia_connectivity::connections::TunnelKind;

fn words(line: &str) -> Vec<String> {
    split_words(line).unwrap()
}

fn parse_line(line: &str) -> Result<SshLine, SshLineError> {
    parse_words(&split_words(line)?)
}

fn server(line: &str) -> (String, Option<String>, Option<u16>) {
    let line = parse_line(line).unwrap();
    (line.host, line.user, line.port)
}

fn expect(
    host: &str,
    user: &str,
    port: Option<u16>,
) -> (String, Option<String>, Option<u16>) {
    (
        host.into(),
        (!user.is_empty()).then(|| user.to_owned()),
        port,
    )
}

#[test]
fn an_address_and_a_whole_command_give_the_same_server() {
    let wanted = expect("web.example.com", "deploy", Some(2222));
    for line in [
        "deploy@web.example.com:2222",
        "ssh -p 2222 deploy@web.example.com",
        "ssh -p2222 deploy@web.example.com",
        "ssh deploy@web.example.com -p 2222",
        "ssh -l deploy -p 2222 web.example.com",
        "ssh -o Port=2222 -o User=deploy web.example.com",
        "ssh -o 'Port 2222' -oUser=deploy web.example.com",
        "ssh -tt -vp 2222 -- deploy@web.example.com",
        "$ ssh -p 2222 deploy@web.example.com\n",
        "/usr/bin/ssh -p 2222 deploy@web.example.com",
        r"C:\Windows\System32\OpenSSH\ssh.exe -p 2222 deploy@web.example.com",
        "ssh \\\n  -p 2222 \\\n  deploy@web.example.com",
        "ssh ssh://deploy@web.example.com:2222/",
        "ssh \"deploy@web.example.com\" '-p' \"2222\"",
    ] {
        assert_eq!(server(line), wanted, "{line:?}");
    }
    assert_eq!(server("web"), expect("web", "", None));
    assert_eq!(
        server("ssh -p 2222 root@2001:db8::1"),
        expect("2001:db8::1", "root", Some(2222))
    );
    assert_eq!(
        server("root@[2001:db8::1]:2222"),
        expect("2001:db8::1", "root", Some(2222))
    );
}

#[test]
fn ssh_precedence_is_kept_when_a_value_is_given_twice() {
    // The first option wins, the address wins for the user, `-p` for the port.
    assert_eq!(
        server("ssh -p 2222 -p 2223 -l first deploy@web.example.com"),
        expect("web.example.com", "deploy", Some(2222))
    );
    assert_eq!(
        server("ssh -p 2222 ssh://web.example.com:2223"),
        expect("web.example.com", "", Some(2222))
    );
}

#[test]
fn forwards_are_kept_with_a_loopback_listener() {
    let line = parse_line(
        "ssh -L 8080:db.internal:5432 -R9000:localhost:3000 -D 127.0.0.1:1080 \
         -L localhost:8081:db.internal:5433 deploy@web.example.com",
    )
    .unwrap();
    let forwards = line
        .forwards
        .iter()
        .map(|forward| (forward.kind, forward.listen_port))
        .collect::<Vec<_>>();
    assert_eq!(
        forwards,
        [
            (TunnelKind::Local, 8080),
            (TunnelKind::Remote, 9000),
            (TunnelKind::Dynamic, 1080),
            (TunnelKind::Local, 8081),
        ]
    );
    assert!(line
        .forwards
        .iter()
        .all(|forward| forward.bind_address == "127.0.0.1"));
    for (text, error) in [
        ("-L 0.0.0.0:8080:db:5432", ForwardError::BadPort),
        ("-L 8080", ForwardError::BadShape),
        ("-L '8080:db:5432 R1:a:2'", ForwardError::BadShape),
        ("-D 1080 -D 1080", ForwardError::Duplicate),
    ] {
        assert_eq!(
            parse_line(&format!("ssh {text} web")),
            Err(SshLineError::Forward(error)),
            "{text:?}"
        );
    }
}

#[test]
fn options_that_only_change_the_session_are_named_but_not_kept() {
    let line = parse_line(
        "ssh -A -i 'my key.pem' -v -v -o ServerAliveInterval=60 -o StrictHostKeyChecking=no ec2-user@web.example.com",
    )
    .unwrap();
    assert!(line.names_key_file());
    assert_eq!(
        line.left_out,
        [
            "-A",
            "-i",
            "-v",
            "-o ServerAliveInterval",
            "-o StrictHostKeyChecking"
        ]
    );
    // The value is private and is never repeated.
    assert!(!format!("{line:?}").contains("my key"));
    assert!(!parse_line("ssh -v web").unwrap().names_key_file());
    assert!(parse_line("ssh -oIdentityFile=~/.ssh/k web")
        .unwrap()
        .names_key_file());
}

#[test]
fn a_line_that_would_reach_another_machine_is_refused() {
    for (line, error) in [
        ("ssh -J bastion web", SshLineError::JumpHost),
        ("ssh -W web:22 bastion", SshLineError::JumpHost),
        ("ssh -o ProxyJump=bastion web", SshLineError::JumpHost),
        ("ssh -o 'ProxyCommand nc %h %p' web", SshLineError::JumpHost),
        ("ssh -F other.conf web", SshLineError::PrivateConfiguration),
        (
            "ssh -o HostName=10.0.0.9 web",
            SshLineError::PrivateConfiguration,
        ),
        ("ssh web uptime", SshLineError::RemoteCommand),
        ("ssh web -- uptime", SshLineError::RemoteCommand),
        (
            "ssh -o RemoteCommand=uptime web",
            SshLineError::RemoteCommand,
        ),
    ] {
        assert_eq!(parse_line(line), Err(error), "{line:?}");
    }
    assert!(parse_line("ssh -o ProxyJump=none web").is_ok());
}

#[test]
fn incomplete_and_hostile_lines_are_refused_without_repeating_them() {
    for (line, error) in [
        ("", SshLineError::MissingDestination),
        ("ssh", SshLineError::MissingDestination),
        ("ssh -v", SshLineError::MissingDestination),
        ("ssh -p", SshLineError::MissingValue),
        ("ssh -o Port web", SshLineError::MissingValue),
        ("ssh -o", SshLineError::MissingValue),
        ("ssh -o '=x' web", SshLineError::UnknownOption),
        ("ssh -Z web", SshLineError::UnknownOption),
        ("ssh --port 22 web", SshLineError::UnknownOption),
        ("ssh 'web", SshLineError::UnclosedQuote),
        ("ssh web\u{1b}[31m", SshLineError::BadText),
        (
            "ssh -p 0 web",
            SshLineError::Destination(LiteralPreparationError::InvalidPort),
        ),
        (
            "ssh -p '' web",
            SshLineError::Destination(LiteralPreparationError::InvalidPort),
        ),
        (
            "ssh 'web;reboot'",
            SshLineError::Destination(LiteralPreparationError::UnsafeDestination),
        ),
        (
            "ssh -- -oProxyCommand=x",
            SshLineError::Destination(LiteralPreparationError::UnsafeDestination),
        ),
        (
            "ssh 'a b@web'",
            SshLineError::Destination(LiteralPreparationError::UnsafeUser),
        ),
        (
            "ssh -l '$(id)' web",
            SshLineError::Destination(LiteralPreparationError::UnsafeUser),
        ),
    ] {
        assert_eq!(parse_line(line), Err(error), "{line:?}");
        assert!(!error.diagnostic().contains("reboot"));
    }
    assert_eq!(
        split_words(&"x".repeat(MAX_SSH_LINE_BYTES + 1)),
        Err(SshLineError::TooLong)
    );
    assert_eq!(split_words(&"x ".repeat(200)), Err(SshLineError::TooLong));
    assert_eq!(
        parse_words(&vec!["x".to_owned(); 200]),
        Err(SshLineError::TooLong)
    );
}

#[test]
fn words_follow_shell_quoting_and_expand_nothing() {
    assert_eq!(
        words(r#"ssh -i "a b" 'c "d"' e\ f \"g\" "h\"i" $HOME `id` ''"#),
        ["ssh", "-i", "a b", "c \"d\"", "e f", "\"g\"", "h\"i", "$HOME", "`id`", ""]
    );
    // A Windows path keeps its separators.
    assert_eq!(
        words(r"ssh -i C:\keys\work.pem"),
        ["ssh", "-i", r"C:\keys\work.pem"]
    );
    assert!(names_ssh("SSH.EXE") && names_ssh("/opt/bin/ssh"));
    assert!(!names_ssh("sshd") && !names_ssh("my-ssh"));
}
