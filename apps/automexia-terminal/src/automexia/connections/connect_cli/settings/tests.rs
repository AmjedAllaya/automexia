use super::super::{tests::Fixture, Next};
use std::fs;

const SETTINGS: &str = "\
Host web-01
  HostName web.example.com
  User deploy
  Port 2222
  ProxyCommand nc %h %p
  ForwardAgent yes

Host db db-replica
  HostName %h.internal.example.com

Host *.example.com !skip git@forge odd;name
  User nobody
";

fn names(answer: &str) -> Vec<&str> {
    answer.lines().collect()
}

#[test]
fn hosts_in_the_ssh_settings_are_listed_without_any_setup() {
    let fixture = Fixture::with_settings(SETTINGS);
    let list = fixture.run(&["list"]);
    assert_eq!(
        list.out,
        "db          db.internal.example.com          ssh settings\n\
         db-replica  db-replica.internal.example.com  ssh settings\n\
         web-01      deploy@web.example.com:2222      ssh settings\n"
    );
    assert!(list.notes.is_empty(), "{}", list.notes);
    // Looking writes nothing, here or in the settings.
    assert_eq!(fs::read_dir(fixture.root.path()).unwrap().count(), 0);
    let json: serde_json::Value =
        serde_json::from_str(&fixture.run(&["list", "--json"]).out).unwrap();
    assert_eq!(json["servers"][2]["source"], "ssh-settings");
    assert_eq!(json["servers"][2]["id"], "openssh:web-01");
}

#[test]
fn a_host_of_the_settings_opens_by_its_name_alone() {
    let fixture = Fixture::with_settings(SETTINGS);
    // Nothing of ours is added, so its proxy, agent and key settings apply.
    let opened = fixture.run(&["web-01"]);
    assert_eq!(opened.arguments(), ["web-01"]);
    assert!(opened.notes.is_empty());
    assert_eq!(fixture.run(&["web-01", "--print"]).out, "ssh web-01\n");
    assert_eq!(
        fixture.run(&["web-01", "uptime"]).arguments(),
        ["web-01", "uptime"]
    );
    let short = fixture.run(&["web"]);
    assert_eq!(short.arguments(), ["web-01"]);
    assert_eq!(
        short.notes,
        "Opening web-01 (deploy@web.example.com:2222)\n"
    );
    // The one opened last comes first, like a saved server.
    assert!(fixture
        .run(&["list"])
        .out
        .starts_with("web-01      deploy@web.example.com:2222      ssh settings, used "));
    // A name that is nowhere still goes to ssh.
    assert_eq!(fixture.run(&["elsewhere"]).arguments(), ["elsewhere"]);
}

#[test]
fn a_saved_server_stands_for_a_host_with_the_same_name() {
    let fixture = Fixture::with_settings(SETTINGS);
    fixture.add(&["DB", "ops@db.example.net"]);
    assert_eq!(
        names(&fixture.run(&["list", "--names"]).out),
        ["DB", "db-replica", "web-01"]
    );
    assert_eq!(
        names(&fixture.run(&["list", "--names", "--saved"]).out),
        ["DB"]
    );
    assert_eq!(fixture.run(&["db"]).destination(), "-l ops db.example.net");
    // Saving looks at saved servers only, so a name from the settings is free.
    assert!(fixture
        .add(&["web-01", "deploy@web.example.net"])
        .starts_with("Saved web-01 (deploy@web.example.net)"));
    assert_eq!(
        fixture.run(&["web-01"]).destination(),
        "-l deploy web.example.net"
    );
}

#[test]
fn one_command_reaches_saved_servers_and_hosts_of_the_settings() {
    let fixture = Fixture::with_settings(SETTINGS);
    fixture.add(&["shop", "ops@shop.example.net"]);
    let Ok(Next::Run(job)) = fixture.run(&["shop,web-01,db", "uptime"]).next else {
        panic!("nothing was planned");
    };
    assert_eq!(job.names(), ["shop", "web-01", "db"]);
    let arguments = job.arguments(1);
    assert_eq!(arguments[arguments.len() - 2..], ["web-01", "uptime"]);
}

#[test]
fn removing_points_to_the_file_that_holds_the_host() {
    let fixture = Fixture::with_settings(SETTINGS);
    assert_eq!(
        fixture.run(&["remove", "db", "--yes"]).error(),
        "db is in your SSH settings, not saved here; take it out of ~/.ssh/config to remove it"
    );
    assert!(fixture
        .run(&["remove", "nowhere", "--yes"])
        .error()
        .starts_with("no saved server has that name"));
}

#[test]
fn settings_that_cannot_be_read_never_stop_the_command() {
    let fixture = Fixture::with_settings("Host web\n  Port nonsense\n");
    fixture.add(&["shop", "ops@shop.example.net"]);
    let list = fixture.run(&["list"]);
    assert!(list.out.starts_with("shop  ops@shop.example.net"));
    assert_eq!(
        list.notes,
        "The hosts in your SSH settings are not listed: line 2: invalid static port\n"
    );
    // ssh reads the file itself and says what is wrong with it.
    assert_eq!(fixture.run(&["web"]).arguments(), ["web"]);
    // No settings at all is the normal case for a new machine.
    let none = Fixture::with_settings("");
    fs::remove_file(none.home.as_ref().unwrap().path().join(".ssh/config")).unwrap();
    assert!(none.run(&["list"]).notes.is_empty());
}

#[test]
fn a_list_says_when_included_files_were_left_out() {
    let fixture =
        Fixture::with_settings("Include extra.conf ../outside.conf\nHost web\n");
    let home = fixture.home.as_ref().unwrap().path();
    fs::write(home.join(".ssh/extra.conf"), "Host extra\n").unwrap();
    fs::write(home.join("outside.conf"), "Host outside\n").unwrap();
    let list = fixture.run(&["list", "--names"]);
    assert_eq!(names(&list.out), ["extra", "web"]);
    assert!(list.notes.starts_with("Not listed: hosts in files"));
    // Opening a server is not the place to talk about it.
    assert!(fixture.run(&["web"]).notes.is_empty());
}

#[cfg(unix)]
#[test]
fn settings_kept_in_another_folder_are_read_through_the_link() {
    let fixture = Fixture::with_settings("");
    let home = fixture.home.as_ref().unwrap().path();
    let kept = home.join("dotfiles");
    fs::create_dir(&kept).unwrap();
    fs::write(kept.join("ssh.conf"), "Host linked\n").unwrap();
    fs::remove_file(home.join(".ssh/config")).unwrap();
    std::os::unix::fs::symlink(kept.join("ssh.conf"), home.join(".ssh/config")).unwrap();
    assert_eq!(names(&fixture.run(&["list", "--names"]).out), ["linked"]);
}
