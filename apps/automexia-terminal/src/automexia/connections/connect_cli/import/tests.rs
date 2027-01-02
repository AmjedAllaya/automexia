use super::super::tests::Fixture;
use super::*;
use crate::cli::{Cli, CliCommand, ConnectAction};
use clap::Parser;

struct Said {
    ended: Result<(), String>,
    out: String,
    notes: String,
}

fn arguments(words: &[&str]) -> ConnectImport {
    let parsed = Cli::try_parse_from(
        ["automexia", "connect", "import"]
            .into_iter()
            .chain(words.iter().copied()),
    )
    .unwrap_or_else(|error| panic!("{words:?}: {error}"));
    match parsed.command {
        Some(CliCommand::Connect(crate::cli::ConnectCommand {
            action: Some(ConnectAction::Import(arguments)),
            ..
        })) => arguments,
        _ => panic!("import was not routed"),
    }
}

impl Fixture {
    /// Import what `source` says: a cloud's answer, or a list.
    fn import(&self, words: &[&str], source: &str, typed: Option<&str>) -> Said {
        let arguments = arguments(words);
        let reading = match Cloud::of(arguments.source) {
            Some(cloud) => clouds::read(cloud, source.as_bytes(), arguments.private),
            None => list::read(source.as_bytes()),
        }
        .unwrap();
        let mut input = typed.map(str::as_bytes);
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        let ended = save(
            &arguments,
            self.root.path(),
            reading,
            &mut Console {
                answers: input.as_mut().map(|input| input as &mut dyn BufRead),
                out: &mut out,
                notes: &mut notes,
            },
        )
        .map_err(|error| error.to_string());
        Said {
            ended,
            out: String::from_utf8(out).unwrap(),
            notes: String::from_utf8(notes).unwrap(),
        }
    }

    fn rows(&self) -> String {
        self.run(&["list"]).out
    }
}

fn ec2(machines: &[(&str, &str, &str)]) -> String {
    let machines = machines
        .iter()
        .map(|(id, name, address)| {
            serde_json::json!({
                "id": id, "public": address, "ipv6": null, "private": "10.0.0.9", "system": null,
                "tags": [{"Key": "Name", "Value": name}],
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_string(&machines).unwrap()
}

#[test]
fn a_cloud_is_shown_first_and_saved_after_a_yes() {
    let fixture = Fixture::new();
    let answer = ec2(&[("i-1", "web", "203.0.113.5"), ("i-2", "db", "203.0.113.6")]);
    let said = fixture.import(&["aws", "--user", "ec2-user"], &answer, Some("y\n"));
    assert_eq!(said.ended, Ok(()));
    assert_eq!(
        said.notes,
        "  db   ec2-user@203.0.113.6  new\n  web  ec2-user@203.0.113.5  new\nSave 2 servers? (y, n, or part of a name to keep only those) One command runs on all of them with: amx connect tag:aws uptime\n"
    );
    assert_eq!(
        said.out,
        "Saved 2 new servers. Open one with: amx connect db\n"
    );
    assert_eq!(
        fixture.rows(),
        "db   ec2-user@203.0.113.6  aws\nweb  ec2-user@203.0.113.5  aws\n"
    );
    assert_eq!(
        fixture.run(&["web"]).destination(),
        "-l ec2-user 203.0.113.5"
    );
}

#[test]
fn nothing_is_saved_without_a_yes() {
    let answer = ec2(&[("i-1", "web", "203.0.113.5")]);
    for typed in ["n\n", "\n", ""] {
        let fixture = Fixture::new();
        let said = fixture.import(&["aws"], &answer, Some(typed));
        assert!(said.notes.ends_with("Nothing was saved.\n"));
        assert!(said.out.is_empty());
        assert!(fixture.names().is_empty());
    }
    let fixture = Fixture::new();
    let said = fixture.import(&["aws"], &answer, None);
    assert_eq!(
        said.ended,
        Err("nothing was saved; add --yes to save 1 server".into())
    );
    assert!(said.notes.contains("web"), "a script still sees the list");
    assert!(fixture.names().is_empty());
}

#[test]
fn a_part_of_a_name_keeps_only_those() {
    let fixture = Fixture::new();
    let answer = ec2(&[
        ("i-1", "shop-web", "203.0.113.5"),
        ("i-2", "shop-db", "203.0.113.6"),
        ("i-3", "blog", "203.0.113.7"),
    ]);
    let said = fixture.import(&["aws"], &answer, Some("nowhere\nSHOP\ny\n"));
    assert_eq!(said.ended, Ok(()));
    assert!(said.notes.contains("No server here has that in its name."));
    assert_eq!(fixture.names(), ["shop-db", "shop-web"]);
}

#[test]
fn importing_again_finds_a_server_under_its_new_name_and_address() {
    let fixture = Fixture::new();
    let first = ec2(&[("i-1", "web", "203.0.113.5"), ("i-2", "db", "203.0.113.6")]);
    fixture.import(&["aws", "--user", "ubuntu", "--yes"], &first, None);
    // The person gives it another port, and the cloud another address.
    fixture.add(&["--replace", "web", "ubuntu@203.0.113.5:2222"]);
    let second = ec2(&[
        ("i-1", "renamed-in-the-cloud", "203.0.113.50"),
        ("i-2", "db", "203.0.113.6"),
        ("i-3", "new", "203.0.113.7"),
    ]);
    let said = fixture.import(&["aws", "--yes"], &second, None);
    assert_eq!(
        said.out,
        "Saved 1 new server and 1 changed address. Open one with: amx connect new\n"
    );
    assert!(said.notes.starts_with(
        "1 server is saved already.\n  new  203.0.113.7  new\n  web  ubuntu@203.0.113.50:2222  was ubuntu@203.0.113.5:2222\n"
    ), "{}", said.notes);
    assert_eq!(
        fixture.rows(),
        "db   ubuntu@203.0.113.6        aws\nnew  203.0.113.7               aws\nweb  ubuntu@203.0.113.50:2222  aws\n"
    );
    let again = fixture.import(&["aws", "--yes"], &second, None);
    assert_eq!(again.out, "Nothing to do: 3 servers are saved already.\n");
}

#[test]
fn an_option_given_later_reaches_the_servers_saved_before() {
    let fixture = Fixture::new();
    fixture.add(&["bastion", "admin@203.0.113.2"]);
    let answer = ec2(&[("i-1", "web", "203.0.113.5")]);
    fixture.import(&["aws", "--yes"], &answer, None);
    let said = fixture.import(
        &[
            "aws",
            "--yes",
            "--private",
            "--jump",
            "bastion",
            "--user",
            "ubuntu",
            "--key",
            "~/.ssh/shop.pem",
        ],
        &answer,
        None,
    );
    assert_eq!(
        said.out,
        "Saved 1 changed address. Open one with: amx connect web\n"
    );
    let printed = fixture.run(&["web", "--print"]).out;
    for part in [
        "-J admin@203.0.113.2",
        "-i ~/.ssh/shop.pem",
        "-l ubuntu",
        " 10.0.0.9",
    ] {
        assert!(printed.contains(part), "{part}: {printed}");
    }
}

#[test]
fn machines_that_share_a_name_are_numbered_and_keep_their_number() {
    let fixture = Fixture::new();
    fixture.add(&["Web", "ops@other.example.com"]);
    let answer = ec2(&[
        ("i-1", "web", "203.0.113.5"),
        ("i-2", "web", "203.0.113.6"),
        ("i-3", "list", "203.0.113.7"),
        ("i-4", "  ", "203.0.113.8"),
        ("i-5", "bad\u{202e}name", "203.0.113.9"),
    ]);
    fixture.import(&["aws", "--yes"], &answer, None);
    let mut names = fixture.names();
    names.sort();
    // A word of the command and a name that cannot be shown become the identifier.
    assert_eq!(names, ["Web", "i-3", "i-4", "i-5", "web-2", "web-3"]);
    assert_eq!(
        fixture.import(&["aws", "--yes"], &answer, None).out,
        "Nothing to do: 5 servers are saved already.\n"
    );
}

#[test]
fn a_server_saved_by_hand_is_not_saved_twice() {
    let fixture = Fixture::new();
    fixture.add(&["mine", "203.0.113.5"]);
    let said = fixture.import(
        &["aws", "--yes"],
        &ec2(&[("i-1", "web", "203.0.113.5")]),
        None,
    );
    assert_eq!(said.out, "Nothing to do: 1 server is saved already.\n");
    assert_eq!(fixture.names(), ["mine"]);
}

#[test]
fn a_hostile_address_is_left_out_and_the_rest_is_saved() {
    let fixture = Fixture::new();
    let answer = ec2(&[
        ("i-1", "evil", "-oProxyCommand=touch"),
        ("i-2", "evil2", "203.0.113.5;id"),
        ("i-3", "good", "203.0.113.6"),
    ]);
    let said = fixture.import(&["aws", "--yes"], &answer, None);
    assert!(said.notes.contains("evil was left out: "));
    assert!(said.notes.contains("evil2 was left out: "));
    assert_eq!(fixture.names(), ["good"]);
}

#[test]
fn any_tool_can_feed_a_list() {
    let fixture = Fixture::new();
    let list = "\u{feff}# from another tool\n\nweb   203.0.113.5\nssh -p 2222 -J edge.example.com ops@db.example.com\napi deploy@api.example.com\nweb 203.0.113.9\nbroken -oProxyCommand=x\n";
    let said = fixture.import(
        &[
            "-", "--user", "root", "--tag", "hetzner", "--tag", "Hetzner", "--yes",
        ],
        list,
        None,
    );
    assert_eq!(said.ended, Ok(()));
    assert!(
        said.notes.starts_with("Line 7 was skipped: "),
        "{}",
        said.notes
    );
    assert!(said
        .notes
        .contains("web is in the list more than once; the first one counts.\n"));
    assert_eq!(
        fixture.rows(),
        "api  deploy@api.example.com   hetzner\ndb   ops@db.example.com:2222  hetzner\nweb  root@203.0.113.5         hetzner\n"
    );
    // The same list with a new address is a change, not a second server.
    let said = fixture.import(&["-", "--yes"], "web 203.0.113.77\n", None);
    assert!(said
        .notes
        .contains("web  root@203.0.113.77  was root@203.0.113.5\n"));
    // A name the person gave to another server is never taken over.
    fixture.add(&["mail", "ops@mail.example.com"]);
    let said = fixture.import(&["-", "--yes"], "mail 203.0.113.8\n", None);
    assert!(said
        .notes
        .contains("mail was left out: mail is already saved as ops@mail.example.com"));
    assert_eq!(said.out, "There is nothing to save.\n");
}

#[test]
fn a_wrong_option_is_said_once_and_before_anything_is_saved() {
    let fixture = Fixture::new();
    let answer = ec2(&[("i-1", "web", "203.0.113.5"), ("i-2", "db", "203.0.113.6")]);
    for wrong in [
        ["--user", "two words"],
        ["--jump", "-oProxyCommand=x"],
        ["--key", "keys/$USER.pem"],
    ] {
        let mut words = vec!["aws", "--yes"];
        let joined = wrong.join("=");
        words.push(&joined);
        let said = fixture.import(&words, &answer, None);
        assert!(said.ended.is_err(), "{wrong:?}");
        assert!(said.notes.is_empty(), "{wrong:?}: {}", said.notes);
    }
    assert!(fixture.names().is_empty());
}

#[test]
fn a_list_has_bounds() {
    assert_eq!(
        list::read(&vec![b'x'; 1024 * 1024 + 1][..]).unwrap_err(),
        ImportError::ListTooLong
    );
    assert_eq!(
        list::read(&[0xff, 0xfe][..]).unwrap_err(),
        ImportError::ListUnreadable
    );
    let bad = list::read("-x\n".repeat(20).as_bytes()).unwrap();
    assert_eq!(bad.notes.len(), 9);
    assert_eq!(bad.notes[8], "12 more lines were skipped.");
}

#[test]
fn a_thousand_servers_are_one_write() {
    let fixture = Fixture::new();
    let list = (0..1000)
        .map(|number| format!("web-{number:04} web-{number:04}.example.com\n"))
        .collect::<String>();
    let said = fixture.import(&["-", "--yes"], &list, None);
    assert!(said.out.starts_with("Saved 1000 new servers."));
    assert!(said.notes.contains("  and 950 more\n"));
    let library = open_library(fixture.root.path())
        .unwrap()
        .load()
        .unwrap()
        .document;
    assert_eq!(library.revision, 1);
    assert_eq!(library.profiles.profiles.len(), 1000);
}

#[test]
fn private_words_stay_out_of_debug_output() {
    let arguments = arguments(&[
        "aws",
        "--user",
        "canary",
        "--key",
        "canary",
        "--jump",
        "canary",
        "--",
        "--profile",
        "canary",
    ]);
    let text = format!("{arguments:?}");
    assert!(!text.contains("canary"), "{text}");
    assert!(text.contains("cloud_options: 2"));
}
