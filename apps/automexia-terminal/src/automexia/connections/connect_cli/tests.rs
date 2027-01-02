use super::*;
use crate::automexia::connections::direct_openssh::prepare_literal_direct_openssh_typed;
use crate::cli::Cli;
use clap::Parser;

const NOW: u64 = 1_800_000_000_000;

/// One private configuration folder and the commands run in it.
pub(super) struct Fixture {
    pub(super) root: tempfile::TempDir,
    /// A home folder with SSH settings, for the tests that are about them.
    pub(super) home: Option<tempfile::TempDir>,
}

pub(super) struct Answer {
    pub(super) next: Result<Next, String>,
    pub(super) out: String,
    pub(super) notes: String,
}

impl Answer {
    pub(super) fn arguments(&self) -> Vec<String> {
        match &self.next {
            Ok(Next::Connect(arguments)) => arguments
                .iter()
                .map(|argument| argument.to_str().unwrap().to_owned())
                .collect(),
            other => panic!("nothing was opened: {other:?}, {}", self.notes),
        }
    }

    /// The last words of the ssh command: what differs between servers.
    pub(super) fn destination(&self) -> String {
        let arguments = self.arguments();
        let plain = arguments
            .iter()
            .filter(|argument| !argument.starts_with("-o"))
            .cloned()
            .collect::<Vec<_>>();
        plain.join(" ")
    }

    pub(super) fn error(&self) -> &str {
        self.next.as_ref().unwrap_err()
    }
}

impl Fixture {
    pub(super) fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
            home: None,
        }
    }

    pub(super) fn with_settings(settings: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(home.path().join(".ssh")).unwrap();
        fs::write(home.path().join(".ssh/config"), settings).unwrap();
        Self {
            home: Some(home),
            ..Self::new()
        }
    }

    pub(super) fn answer(&self, arguments: &[&str], typed: Option<&str>) -> Answer {
        let parsed = Cli::try_parse_from(
            ["automexia", "connect"]
                .into_iter()
                .chain(arguments.iter().copied()),
        )
        .unwrap_or_else(|error| panic!("{arguments:?}: {error}"));
        let Some(crate::cli::CliCommand::Connect(command)) = parsed.command else {
            panic!("connect was not routed");
        };
        let mut input = typed.map(str::as_bytes);
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        let next = run(
            &command,
            Places {
                root: self.root.path(),
                home: self.home.as_ref().map(tempfile::TempDir::path),
            },
            NOW,
            &mut Console {
                answers: input.as_mut().map(|input| input as &mut dyn BufRead),
                out: &mut out,
                notes: &mut notes,
            },
        )
        .map_err(|error| error.to_string());
        Answer {
            next,
            out: String::from_utf8(out).unwrap(),
            notes: String::from_utf8(notes).unwrap(),
        }
    }

    pub(super) fn run(&self, arguments: &[&str]) -> Answer {
        self.answer(arguments, None)
    }

    pub(super) fn add(&self, arguments: &[&str]) -> String {
        let mut all = vec!["add"];
        all.extend(arguments);
        let answer = self.run(&all);
        assert_eq!(answer.next, Ok(Next::Done), "{arguments:?}");
        format!("{}{}", answer.out, answer.notes)
    }

    fn servers(&self) -> Vec<SavedServer> {
        Servers::load(self.root.path()).unwrap().list
    }

    pub(super) fn names(&self) -> Vec<String> {
        self.servers()
            .into_iter()
            .map(|server| server.name)
            .collect()
    }

    fn library(&self) -> ConnectionLibraryDocument {
        open_library(self.root.path())
            .unwrap()
            .load()
            .unwrap()
            .document
    }
}

#[test]
fn a_pasted_command_is_saved_and_opens_by_the_start_of_its_name() {
    let fixture = Fixture::new();
    let said = fixture.add(&["ssh", "-p", "2222", "deploy@web.example.com"]);
    assert_eq!(
        said,
        "Saved web (deploy@web.example.com:2222). Open it with: amx connect web\n"
    );
    let opened = fixture.run(&["we"]);
    assert_eq!(opened.destination(), "-l deploy -p 2222 web.example.com");
    assert_eq!(opened.notes, "Opening web (deploy@web.example.com:2222)\n");
    assert!(opened.out.is_empty());
    // A full name needs no word of explanation.
    assert!(fixture.run(&["web"]).notes.is_empty());
}

#[test]
fn the_first_server_needs_no_setup_and_looking_creates_nothing() {
    let fixture = Fixture::new();
    let root = fixture.root.path().join("never/opened");
    let run_at = |arguments: &[&str]| {
        let parsed =
            Cli::try_parse_from(["automexia", "connect"].iter().chain(arguments.iter()))
                .unwrap();
        let Some(crate::cli::CliCommand::Connect(command)) = parsed.command else {
            panic!("connect was not routed");
        };
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        let mut console = Console {
            answers: None,
            out: &mut out,
            notes: &mut notes,
        };
        run(
            &command,
            Places {
                root: &root,
                home: None,
            },
            NOW,
            &mut console,
        )
        .unwrap()
    };
    for arguments in [&[][..], &["list"], &["web"], &["web", "--print"]] {
        run_at(arguments);
        assert!(!root.exists(), "{arguments:?}");
    }
    run_at(&["add", "web", "web.example.com"]);
    assert_eq!(Servers::load(&root).unwrap().list.len(), 1);
}

#[test]
fn every_way_to_write_a_server_saves_the_same_thing() {
    for arguments in [
        vec!["web-01", "deploy@web.example.com:2222"],
        vec!["web-01", "ssh", "-p", "2222", "deploy@web.example.com"],
        vec!["web-01", "-p", "2222", "deploy@web.example.com"],
        vec!["web-01", "ssh -p 2222 deploy@web.example.com"],
        vec!["web-01", "$ ssh deploy@web.example.com -p 2222"],
    ] {
        let fixture = Fixture::new();
        fixture.add(&arguments);
        let servers = fixture.servers();
        assert_eq!(servers.len(), 1, "{arguments:?}");
        assert_eq!(servers[0].name, "web-01", "{arguments:?}");
        assert_eq!(servers[0].address, "deploy@web.example.com:2222");
    }
    for arguments in [
        vec!["deploy@web.example.com:2222"],
        vec!["deploy@web.example.com", "-p", "2222"],
        vec!["ssh -p 2222 deploy@web.example.com"],
        vec!["$", "ssh", "-p", "2222", "deploy@web.example.com"],
    ] {
        let fixture = Fixture::new();
        fixture.add(&arguments);
        assert_eq!(fixture.names(), ["web"], "{arguments:?}");
    }
}

#[test]
fn what_a_saved_server_cannot_hold_is_said() {
    let fixture = Fixture::new();
    let said = fixture.add(&["ssh", "-A", "-C", "ec2-user@web.example.com"]);
    assert!(said.contains("Not kept: -A, -C."), "{said}");
    let refused = fixture.run(&["add", "ssh", "-o", "ProxyCommand=nc %h %p", "app"]);
    assert!(refused.error().contains("-J"), "{}", refused.error());
    assert_eq!(fixture.servers().len(), 1);
}

#[test]
fn a_key_file_is_kept_and_used() {
    let fixture = Fixture::new();
    let key = fixture.root.path().join("web key.pem");
    let path = key.to_str().unwrap().replace('\\', "/");
    let add = ["web", "ssh", "-i", &path, "ec2-user@web.example.com"];
    let said = fixture.add(&add);
    // Only the path is kept, so one that leads nowhere is worth a word.
    assert!(said.contains("There is no file at"), "{said}");
    fs::write(&key, "not read").unwrap();
    let said = fixture.add(&add);
    assert!(said.starts_with("Already saved: web "), "{said}");
    assert!(said.contains(", key file "), "{said}");
    assert!(!said.contains("There is no file"), "{said}");

    let opened = fixture.run(&["web"]).arguments();
    let at = opened.iter().position(|argument| argument == "-i").unwrap();
    assert!(opened[at + 1].ends_with("/web key.pem"), "{opened:?}");
    assert_eq!(opened[at - 1], "-oIdentitiesOnly=yes");
    assert!(fixture
        .run(&["web", "--print"])
        .out
        .trim_end()
        .ends_with("/web key.pem\" web.example.com"));

    // A new address without a key file leaves signing in as it was.
    fixture.add(&["--replace", "web", "ec2-user@new.example.com"]);
    assert!(fixture.run(&["web"]).arguments().contains(&"-i".to_owned()));
    fixture.add(&[
        "--replace",
        "web",
        "-i",
        "~/.ssh/b",
        "ec2-user@new.example.com",
    ]);
    let opened = fixture.run(&["web"]).arguments();
    assert!(opened.contains(&"~/.ssh/b".to_owned()), "{opened:?}");

    let refused = fixture.run(&["add", "app", "-i", "~/a`id`", "app.example.com"]);
    assert!(refused.error().contains("key file"), "{}", refused.error());
}

#[test]
fn a_server_is_reached_through_another_saved_one() {
    let fixture = Fixture::new();
    let said = fixture.add(&["bastion", "-i", "~/.ssh/b", "admin@203.0.113.5:2222"]);
    assert!(!said.contains("ssh-add"), "{said}");
    let said = fixture.add(&["app", "-J", "Bastion", "deploy@app.example.com"]);
    assert!(
        said.starts_with(
            "Saved app (deploy@app.example.com, through admin@203.0.113.5:2222). "
        ),
        "{said}"
    );
    // ssh takes one key file, and it is the server's.
    assert!(said.contains("ssh-add"), "{said}");
    assert_eq!(
        fixture.run(&["app"]).destination(),
        "-l deploy -J admin@203.0.113.5:2222 app.example.com"
    );
    // One behind that one goes through both, in order.
    let said = fixture.add(&["db", "-J", "app", "db.example.com"]);
    assert!(
        said.contains("through admin@203.0.113.5:2222, deploy@app.example.com)"),
        "{said}"
    );
    // A name that is not saved is an alias or an address.
    let said = fixture.add(&["web", "-J", "edge,2001:db8::7", "web.example.com"]);
    assert!(said.contains("through edge, [2001:db8::7])"), "{said}");
    assert!(!said.contains("ssh-add"), "{said}");

    // The start of a name is not enough to send a connection elsewhere.
    let said = fixture.add(&["api", "-J", "bast", "api.example.com"]);
    assert!(said.contains("through bast)"), "{said}");
    let refused = fixture.run(&["add", "x", "-J", "$(id)", "x.example.com"]);
    assert!(refused.error().contains("jump host"), "{}", refused.error());
}

#[test]
fn a_name_is_never_taken_over_silently() {
    let fixture = Fixture::new();
    fixture.add(&["--tag", "eu", "web", "deploy@web.example.com"]);
    // The same server again changes nothing.
    let said = fixture.add(&["web", "deploy@web.example.com"]);
    assert!(said.starts_with("Already saved: web "), "{said}");
    assert!(fixture
        .add(&["deploy@web.example.com"])
        .starts_with("Already saved: web "));
    let revision = fixture.library().revision;

    let refused = fixture.run(&["add", "WEB", "deploy@new.example.com"]);
    assert!(refused.error().contains("--replace"), "{}", refused.error());
    assert_eq!(fixture.library().revision, revision);

    fixture.add(&["--replace", "WEB", "deploy@new.example.com"]);
    let servers = fixture.servers();
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].name, "web");
    assert_eq!(servers[0].address, "deploy@new.example.com");
    assert_eq!(servers[0].tags, ["eu"]);

    let refused = fixture.run(&["add", "--replace", "other", "a.example.com"]);
    assert!(refused.error().contains("nothing to replace"));
    // The name from the host is in use, so the whole host is the name.
    fixture.add(&["web.other.example"]);
    assert!(fixture.names().contains(&"web.other.example".to_owned()));
    // Both are in use now.
    let refused = fixture.run(&["add", "root@web.other.example"]);
    assert!(refused.error().contains("give this server a name"));
}

#[test]
fn names_the_command_could_not_open_are_refused() {
    let fixture = Fixture::new();
    for name in ["list", "ADD", "@web", " ", "a\u{1b}b"] {
        let refused = fixture.run(&["add", name, "web.example.com"]);
        assert!(
            refused.error().contains("name"),
            "{name:?}: {:?}",
            refused.next
        );
        assert!(!refused.error().contains('\u{1b}'));
    }
    assert!(fixture.servers().is_empty());
    // One saved in the Hub still opens.
    let prepared = prepare_literal_direct_openssh_typed("l.example.com", "", "").unwrap();
    let library = fixture.library();
    let (expected, profile) =
        save_edit(&library, None, prepared.profile(), "list", Vec::new()).unwrap();
    commit(
        &open_library(fixture.root.path()).unwrap(),
        (library, LibraryEdit::put_profile(expected, profile)),
    )
    .unwrap();
    assert_eq!(
        fixture.run(&["open", "list"]).destination(),
        "l.example.com"
    );
    assert!(fixture
        .run(&["list"])
        .out
        .starts_with("list  l.example.com"));
}

#[test]
fn a_name_that_is_not_saved_goes_to_ssh_as_typed() {
    let fixture = Fixture::new();
    for (typed, wanted) in [
        ("bastion", vec!["bastion"]),
        ("deploy@web.example.com", vec!["deploy@web.example.com"]),
        (
            "deploy@web.example.com:2222",
            vec!["-p", "2222", "deploy@web.example.com"],
        ),
        (
            "root@[2001:db8::1]:2222",
            vec!["-p", "2222", "root@2001:db8::1"],
        ),
        (
            "ssh://web.example.com:2222",
            vec!["ssh://web.example.com:2222"],
        ),
    ] {
        let opened = fixture.run(&[typed]);
        assert_eq!(opened.arguments(), wanted, "{typed}");
        assert!(opened.notes.is_empty());
    }
    fixture.add(&["web", "web.example.com"]);
    assert!(fixture.run(&["bastion"]).notes.contains("ssh looks it up"));
    assert!(fixture.run(&["bastion.example.com"]).notes.is_empty());
    for typed in ["a b", "", "a\nb"] {
        assert!(fixture.run(&[typed]).error().contains("not a server name"));
    }
    assert_eq!(
        typed_destination("-oProxyCommand=x"),
        Err(ConnectError::NotADestination)
    );
}

#[test]
fn a_command_and_a_terminal_reach_ssh_unchanged() {
    let fixture = Fixture::new();
    fixture.add(&["web", "deploy@web.example.com"]);
    let opened = fixture.run(&["-t", "web", "--", "sudo", "journalctl -f"]);
    assert_eq!(
        opened.destination(),
        "-t -l deploy web.example.com sudo journalctl -f"
    );
    assert_eq!(opened.arguments().last().unwrap(), "journalctl -f");
    // The separator is optional: PowerShell drops it on the way.
    for arguments in [
        &["bastion", "--", "df", "-h", "--total"][..],
        &["bastion", "df", "-h", "--total"],
        &["open", "bastion", "df", "-h", "--total"],
    ] {
        assert_eq!(
            fixture.run(arguments).arguments(),
            ["bastion", "df", "-h", "--total"]
        );
    }
    // Options of this command still come before the command on the server.
    assert_eq!(
        fixture.run(&["bastion", "-t", "htop", "-t"]).arguments(),
        ["-t", "bastion", "htop", "-t"]
    );
    let refused = fixture.run(&["web", "--", "-oProxyCommand=x"]);
    assert!(refused.error().contains("starts with a dash"));
}

#[test]
fn printing_shows_the_command_and_starts_nothing() {
    let fixture = Fixture::new();
    fixture.add(&["web", "deploy@web.example.com:2222"]);
    let printed = fixture.run(&["web", "--print"]);
    assert_eq!(printed.next, Ok(Next::Done));
    assert!(printed.out.starts_with("ssh \"-oIgnoreUnknown="));
    assert!(printed
        .out
        .ends_with(" -l deploy -p 2222 web.example.com\n"));
    assert_eq!(fixture.servers()[0].last_used_at_ms, None);
    assert_eq!(
        fixture.run(&["--print", "ops@db.example.com:2222"]).out,
        "ssh -p 2222 ops@db.example.com\n"
    );
}

#[test]
fn several_fits_are_listed_or_offered() {
    let fixture = Fixture::new();
    fixture.add(&["web-01", "a.example.com"]);
    fixture.add(&["web-02", "b.example.com"]);
    fixture.add(&["db", "c.example.com"]);
    let refused = fixture.run(&["web"]);
    assert_eq!(
        refused.error(),
        "that name fits web-01, web-02; type more of it"
    );
    let chosen = fixture.answer(&["web"], Some("2\n"));
    assert_eq!(chosen.destination(), "b.example.com");
    assert!(chosen.notes.contains("  1  web-01  a.example.com\n"));
    assert!(!chosen.notes.contains("db"));
    assert!(chosen.out.is_empty());
    // A short name narrows the list, and a wrong answer is asked again.
    // `01` is the end of a name, not the first row.
    let chosen = fixture.answer(&[], Some("nothing\n9\nweb\n01\n"));
    assert_eq!(chosen.destination(), "a.example.com");
    assert!(chosen.notes.contains("No server in this list"));
    for answer in ["\n", ""] {
        assert_eq!(
            fixture.answer(&[], Some(answer)).error(),
            "no server was chosen"
        );
    }
    // Nobody can answer, so the list is the answer.
    let listed = fixture.run(&[]);
    assert_eq!(listed.next, Ok(Next::Done));
    assert_eq!(listed.out.lines().count(), 3);
}

#[test]
fn a_short_name_never_opens_production_without_a_yes() {
    let fixture = Fixture::new();
    fixture.add(&["--tag", "production", "shop", "admin@shop.example.com"]);
    let refused = fixture.run(&["sh"]);
    assert!(refused.error().contains("marked production"));
    assert!(fixture.answer(&["sh"], Some("n\n")).next.is_err());
    assert!(fixture.answer(&["sh"], Some("")).next.is_err());
    let opened = fixture.answer(&["sh"], Some("y\n"));
    assert_eq!(opened.destination(), "-l admin shop.example.com");
    // The whole name is the yes.
    assert!(fixture.run(&["shop"]).next.is_ok());
}

#[test]
fn opening_remembers_when_and_keeps_every_mark() {
    let fixture = Fixture::new();
    fixture.add(&["--tag", "eu", "web", "web.example.com"]);
    fixture.add(&["app", "app.example.com"]);
    assert_eq!(fixture.names(), ["app", "web"]);
    assert!(fixture.run(&["web"]).next.is_ok());
    let servers = fixture.servers();
    assert_eq!(servers[0].name, "web");
    assert_eq!(servers[0].last_used_at_ms, Some(NOW));
    assert_eq!(servers[0].tags, ["eu"]);
    assert_eq!(
        fixture.run(&["list"]).out,
        "web  web.example.com  eu, used 0s ago\napp  app.example.com\n"
    );
    // A name given in the Hub stays too.
    let store = open_metadata(fixture.root.path()).unwrap();
    let mut metadata = store.load().unwrap();
    metadata.connections[0].display_name = Some("front".into());
    store
        .compare_and_swap(metadata.revision, &metadata)
        .unwrap();
    assert!(fixture.run(&["front"]).next.is_ok());
    assert_eq!(fixture.names()[0], "front");
}

#[test]
fn saving_and_opening_can_be_one_step() {
    let fixture = Fixture::new();
    let opened = fixture.run(&["add", "--open", "web", "deploy@web.example.com"]);
    assert_eq!(opened.destination(), "-l deploy web.example.com");
    assert!(opened.out.starts_with("Saved web "));
    assert_eq!(fixture.servers()[0].last_used_at_ms, Some(NOW));
}

#[test]
fn lists_are_stable_for_scripts() {
    let fixture = Fixture::new();
    assert!(fixture.run(&["list"]).out.contains("amx connect add"));
    assert_eq!(fixture.run(&["list", "--names"]).out, "");
    fixture.add(&["--tag", "production", "web", "deploy@web.example.com"]);
    assert_eq!(fixture.run(&["list", "--names"]).out, "web\n");
    let json: serde_json::Value =
        serde_json::from_str(&fixture.run(&["list", "--json"]).out).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["library_revision"], 1);
    let server = &json["servers"][0];
    assert_eq!(server["name"], "web");
    assert_eq!(server["address"], "deploy@web.example.com");
    assert_eq!(server["production"], true);
    assert_eq!(server["tags"], serde_json::json!(["production"]));
    assert_eq!(server["last_used_at_ms"], serde_json::Value::Null);
}

#[test]
fn removing_needs_the_full_name_and_a_yes() {
    let fixture = Fixture::new();
    fixture.add(&["web-01", "web.example.com"]);
    assert!(fixture
        .run(&["remove", "web"])
        .error()
        .contains("no saved server"));
    assert!(fixture.run(&["remove", "web-01"]).error().contains("--yes"));
    let kept = fixture.answer(&["remove", "web-01"], Some("\n"));
    assert_eq!(kept.next, Ok(Next::Done));
    assert_eq!(fixture.servers().len(), 1);
    let removed = fixture.answer(&["remove", "WEB-01"], Some("yes\n"));
    assert_eq!(removed.out, "Removed web-01 (web.example.com).\n");
    assert!(fixture.servers().is_empty());
    fixture.add(&["web-01", "web.example.com"]);
    assert_eq!(
        fixture.run(&["remove", "web-01", "--yes"]).next,
        Ok(Next::Done)
    );
    assert!(fixture.servers().is_empty());
}

#[test]
fn servers_that_share_a_name_are_told_apart_by_identifier() {
    let fixture = Fixture::new();
    fixture.add(&["web", "a.example.com"]);
    let library = fixture.library();
    let prepared = prepare_literal_direct_openssh_typed("b.example.com", "", "").unwrap();
    let (expected, profile) =
        save_edit(&library, None, prepared.profile(), "web", Vec::new()).unwrap();
    commit(
        &open_library(fixture.root.path()).unwrap(),
        (library, LibraryEdit::put_profile(expected, profile)),
    )
    .unwrap();
    let refused = fixture.run(&["web"]);
    assert!(refused.error().contains("(a.example.com)"));
    let wanted = fixture
        .servers()
        .into_iter()
        .find(|server| server.address == "b.example.com")
        .unwrap();
    assert_eq!(fixture.run(&[&wanted.id]).destination(), "b.example.com");
    assert!(fixture.run(&["remove", "web", "--yes"]).next.is_err());
    assert!(fixture.run(&["remove", &wanted.id, "--yes"]).next.is_ok());
    assert_eq!(fixture.servers().len(), 1);
}

#[test]
fn an_unreadable_library_blocks_names_but_not_addresses() {
    let fixture = Fixture::new();
    fixture.add(&["web", "web.example.com"]);
    let store = open_library(fixture.root.path()).unwrap();
    std::fs::write(store.path(), b"not json").unwrap();
    let refused = fixture.run(&["web"]);
    assert!(
        refused.error().contains("could not be read"),
        "{}",
        refused.error()
    );
    assert_eq!(
        fixture.run(&["db.example.com"]).arguments(),
        ["db.example.com"]
    );
    assert!(fixture.run(&["add", "x", "x.example.com"]).next.is_err());
}

#[test]
fn a_server_bound_to_a_credential_source_is_not_opened_as_someone_else() {
    let fixture = Fixture::new();
    fixture.add(&["web", "web.example.com"]);
    let mut servers = Servers::load(fixture.root.path()).unwrap();
    servers.library.profiles.profiles[0].identity.owner =
        CREDENTIAL_SOURCE_IDENTITY_OWNER.into();
    assert_eq!(
        servers.prepare(&servers.list[0]),
        Err(ConnectError::ExternalIdentity("web".into()))
    );
}

#[test]
fn private_text_stays_out_of_debug_output() {
    let parsed = Cli::try_parse_from([
        "automexia",
        "connect",
        "private-host",
        "--",
        "private-command",
    ])
    .unwrap();
    let shown = format!("{:?}", parsed.command);
    assert!(!shown.contains("private"), "{shown}");
}

/// What one command on several servers would run, as `name: arguments`.
fn group(answer: &Answer) -> Vec<String> {
    let Ok(Next::Run(job)) = &answer.next else {
        panic!("no group was planned: {:?}, {}", answer.next, answer.notes);
    };
    job.names()
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let arguments = job.arguments(index);
            assert_eq!(arguments[..2], ["-T", "-oBatchMode=yes"]);
            let plain = arguments[1..]
                .iter()
                .map(|argument| argument.to_str().unwrap())
                .filter(|argument| !argument.starts_with("-o"))
                .collect::<Vec<_>>();
            format!("{name}: {}", plain.join(" "))
        })
        .collect()
}

fn tagged_servers() -> Fixture {
    let fixture = Fixture::new();
    fixture.add(&["--tag", "web", "web-02", "two.example.com"]);
    fixture.add(&[
        "--tag",
        "web",
        "--tag",
        "eu",
        "web-01",
        "deploy@one.example.com",
    ]);
    fixture.add(&[
        "--tag",
        "db",
        "--tag",
        "production",
        "shop",
        "db.example.com:2222",
    ]);
    fixture
}

#[test]
fn a_list_runs_one_command_on_each_server_once_and_in_order() {
    let fixture = tagged_servers();
    let answer = fixture.run(&[
        "web-02, WEB-01,web-02,ops@new.example.com:2200,bastion,",
        "df",
        "-h",
    ]);
    assert_eq!(
        group(&answer),
        [
            "web-02: two.example.com df -h",
            "web-01: -l deploy one.example.com df -h",
            "ops@new.example.com:2200: -p 2200 ops@new.example.com df -h",
            "bastion: bastion df -h",
        ]
    );
    assert!(answer.out.is_empty() && answer.notes.is_empty());
    // Work on a whole group is not what the recent list is for.
    assert!(fixture
        .servers()
        .iter()
        .all(|server| server.last_used_at_ms.is_none()));
}

#[test]
fn a_tag_stands_for_its_servers_by_name_in_every_shell() {
    let fixture = tagged_servers();
    for typed in ["@web", "tag:web", "@WEB", "tag:eu,@web", "web-01,tag:web"] {
        let names = group(&fixture.run(&[typed, "df", "-h"]));
        assert_eq!(
            names,
            [
                "web-01: -l deploy one.example.com df -h",
                "web-02: two.example.com df -h"
            ],
            "{typed}"
        );
    }
    let unknown = fixture.run(&["@wbe", "uptime"]);
    assert_eq!(
        unknown.error(),
        "no saved server has the tag wbe; tags in use: db, eu, production, web"
    );
    assert!(Fixture::new()
        .run(&["@web", "uptime"])
        .error()
        .contains("amx connect add --tag"));
    let listed = fixture.run(&["list", "--names", "--tag", "web"]).out;
    assert_eq!(listed.lines().collect::<BTreeSet<_>>().len(), 2);
    let both = fixture.run(&["list", "--names", "--tag", "web", "--tag", "eu"]);
    assert_eq!(both.out, "web-01\n");
}

#[test]
fn a_list_never_guesses_a_name() {
    let fixture = tagged_servers();
    for (typed, error) in [
        (
            "web-01,web",
            "in a list each name is written in full; web fits web-02, web-01",
        ),
        (
            "web-01,sho",
            "in a list each name is written in full; sho fits shop",
        ),
        (
            ",",
            "that is not a server name or address; write a saved name, a host such as web.example.com, or user@host:port",
        ),
        (
            "web-01,-oProxyCommand=x",
            "that is not a server name or address; write a saved name, a host such as web.example.com, or user@host:port",
        ),
    ] {
        let answer = fixture.run(&[typed, "uptime"]);
        assert_eq!(answer.error().replace("web-01, web-02", "web-02, web-01"), error);
    }
}

#[test]
fn a_group_with_production_in_it_needs_a_yes() {
    let fixture = tagged_servers();
    let asked = ["web-01,shop", "systemctl", "restart", "app"];
    assert_eq!(
        fixture.run(&asked).error(),
        "nothing was run, because shop is marked production; add --yes to run it without being asked"
    );
    let no = fixture.answer(&asked, Some("\n"));
    assert_eq!(
        no.notes,
        "Run it on 2 servers? shop is marked production. [y/N] "
    );
    assert_eq!(no.error(), "no server was chosen");
    assert_eq!(group(&fixture.answer(&asked, Some("y\n"))).len(), 2);
    assert_eq!(
        group(&fixture.run(&["--yes", "@production", "uptime"])),
        ["shop: -p 2222 db.example.com uptime"]
    );
    // The same word settles a short name.
    assert_eq!(
        fixture.run(&["-y", "sho"]).destination(),
        "-p 2222 db.example.com"
    );
}

#[test]
fn a_list_without_a_command_opens_one_server_or_asks_which() {
    let fixture = tagged_servers();
    for typed in ["web-01,web-02", "@web"] {
        assert_eq!(
            fixture.run(&[typed]).error(),
            "several servers need a command to run, such as: amx connect web-01,web-02 uptime"
        );
    }
    let picked = fixture.answer(&["@web"], Some("2\n"));
    assert_eq!(picked.destination(), "two.example.com");
    assert!(!picked.notes.contains("shop"));
    let only = fixture.run(&["tag:eu"]);
    assert_eq!(only.destination(), "-l deploy one.example.com");
    assert_eq!(only.notes, "Opening web-01 (deploy@one.example.com)\n");
    assert_eq!(
        fixture.run(&["-t", "@web", "htop"]).error(),
        "--tty gives one server a terminal; it does not work for a list or a tag"
    );
    let printed = fixture.run(&["--print", "@web,bastion"]);
    assert_eq!(printed.next, Ok(Next::Done));
    let lines = printed.out.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].starts_with("ssh ") && lines[0].ends_with(" one.example.com"));
    assert_eq!(lines[2], "ssh bastion");
}

#[test]
fn a_saved_name_that_looks_like_a_list_still_opens() {
    let fixture = Fixture::new();
    fixture.add(&["rack 3, left", "left.example.com"]);
    assert_eq!(
        fixture.run(&["rack 3, left"]).destination(),
        "left.example.com"
    );
    // An address that only looks like a tag is still reached with its user.
    assert_eq!(fixture.run(&["ops@tag:22"]).destination(), "-p 22 ops@tag");
}

#[test]
fn one_command_reaches_a_bounded_number_of_servers() {
    let fixture = Fixture::new();
    let many = (0..257)
        .map(|number| format!("node-{number}.example.com"))
        .collect::<Vec<_>>();
    assert_eq!(
        fixture.run(&[&many.join(","), "uptime"]).error(),
        "that is 257 servers; one command runs on at most 256 at a time"
    );
    assert_eq!(
        group(&fixture.run(&[&many[1..].join(","), "uptime"])).len(),
        256
    );
}

#[test]
fn the_command_shown_for_a_name_is_only_text_to_every_shell() {
    for (name, command) in [
        ("web-01", "amx connect web-01"),
        ("Bob's box", "amx connect \"Bob's box\""),
        ("$(reboot)", "amx connect '$(reboot)'"),
        ("a`b!", "amx connect 'a`b!'"),
        ("R&D box", "amx connect \"R&D box\""),
        // `cmd` would run what follows in single quotes.
        ("$x&reboot", "amx connect"),
        ("$x|reboot", "amx connect"),
        // These would end the quotes of one shell or another.
        ("'$(reboot)", "amx connect"),
        ("\u{2019}$(reboot)", "amx connect"),
        ("\u{201d};reboot'", "amx connect"),
        ("a\\", "amx connect"),
    ] {
        assert_eq!(opening(name), command);
    }
}
