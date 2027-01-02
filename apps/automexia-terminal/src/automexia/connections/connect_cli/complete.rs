//! What an unfinished word of `amx connect` can become, for the Tab key.
//!
//! A shell hands over the words typed after `connect`, the unfinished one last,
//! and gets that word in full for everything that fits it. Each word has an equals
//! sign in front: some shells drop an empty argument, and one with a dash would be
//! read as an option. Nothing is opened, changed or looked up on a network, and no
//! command is run.
use super::targets::known_tags;
use crate::automexia::connections::saved_servers::{
    find, NameMatch, SavedServer, RESERVED_NAMES,
};
use crate::cli::ConnectCommand;
use clap::{Arg, Args, Command};
use std::collections::BTreeSet;

/// The most answers to one press of the key.
const MAX_ANSWERS: usize = 500;

/// What belongs at the place of the unfinished word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// A server, a list, a tag, or a word of the command itself.
    Target,
    Server,
    /// A server saved here, so not a host of the SSH settings.
    SavedServer,
    Tag,
    Cloud,
    /// Something the shell knows better, such as a file, or nothing.
    Other,
}

pub(super) fn answers(words: &[String], servers: &[SavedServer]) -> Vec<String> {
    let words = words
        .iter()
        .map(|word| word.strip_prefix('=').unwrap_or(word))
        .collect::<Vec<_>>();
    let Some((&word, before)) = words.split_last() else {
        return Vec::new();
    };
    let connect = ConnectCommand::augment_args(Command::new("connect"));
    let (command, place) = place(&connect, before);
    let mut found = match place {
        _ if word.starts_with('-') && word != "-" => match command {
            Some(command) => options(command, word),
            None => Vec::new(),
        },
        Place::Target => targets(&connect, word, servers),
        Place::Server => names(servers, word, |_| true),
        Place::SavedServer => names(servers, word, |server| server.index.is_some()),
        Place::Tag => tags(servers, word),
        Place::Cloud => clouds(command, word),
        Place::Other => Vec::new(),
    };
    // A name is one line of the answer.
    found.retain(|answer| !answer.chars().any(char::is_control));
    let mut seen = BTreeSet::new();
    found.retain(|answer| seen.insert(answer.clone()));
    found.truncate(MAX_ANSWERS);
    found
}

/// Where the words before it put the unfinished one, and the command whose
/// options can still follow there.
fn place<'a>(connect: &'a Command, before: &[&str]) -> (Option<&'a Command>, Place) {
    let mut command = connect;
    let mut value_of: Option<&Arg> = None;
    let mut given = 0;
    for &word in before {
        if value_of.take().is_some() {
            continue;
        }
        if word == "--" {
            return (None, Place::Other);
        }
        if word.starts_with('-') {
            value_of = option(command, word);
            continue;
        }
        match connect.find_subcommand(word) {
            Some(action) if given == 0 && command.get_name() == connect.get_name() => {
                command = action;
            }
            _ => given += 1,
        }
    }
    if let Some(option) = value_of {
        let place = match option.get_id().as_str() {
            "tags" => Place::Tag,
            "jump" => Place::SavedServer,
            _ => Place::Other,
        };
        return (None, place);
    }
    let action = command.get_name();
    match (action, given) {
        ("connect", 0) => (Some(command), Place::Target),
        ("open", 0) => (Some(command), Place::Server),
        // What follows a server is the command to run there.
        ("connect" | "open", _) => (None, Place::Other),
        ("remove", 0) => (Some(command), Place::SavedServer),
        ("import", 0) => (Some(command), Place::Cloud),
        // What is saved is an address, with the options of `ssh` itself.
        ("add", _) if before.last() == Some(&"-J") => (None, Place::SavedServer),
        ("add", 0) if before.contains(&"--replace") => {
            (Some(command), Place::SavedServer)
        }
        ("add", 1..) => (None, Place::Other),
        _ => (Some(command), Place::Other),
    }
}

/// The option of this name when its value is a word of its own.
fn option<'a>(command: &'a Command, word: &str) -> Option<&'a Arg> {
    command.get_arguments().find(|option| {
        let named = match word.strip_prefix("--") {
            Some(long) => option.get_long() == Some(long),
            None => {
                let mut letters = word.chars().skip(1);
                option.get_short().is_some()
                    && option.get_short() == letters.next()
                    && letters.next().is_none()
            }
        };
        named && option.get_action().takes_values()
    })
}

fn options(command: &Command, word: &str) -> Vec<String> {
    command
        .get_arguments()
        .filter(|option| !option.is_hide_set())
        .filter_map(|option| option.get_long())
        .map(|long| format!("--{long}"))
        .filter(|option| option.starts_with(word))
        .collect()
}

fn clouds(command: Option<&Command>, word: &str) -> Vec<String> {
    command
        .and_then(|command| command.get_positionals().next())
        .map(Arg::get_possible_values)
        .unwrap_or_default()
        .iter()
        .map(|cloud| cloud.get_name().to_owned())
        .filter(|cloud| cloud.starts_with(word))
        .collect()
}

/// A server, a list of them or a tag. In a list only its last part is unfinished.
fn targets(connect: &Command, word: &str, servers: &[SavedServer]) -> Vec<String> {
    let (list, part) = word.split_at(word.rfind(',').map_or(0, |comma| comma + 1));
    let tagged = |sign: &str, start: &str| {
        tags(servers, start)
            .into_iter()
            .filter(|tag| !tag.contains(','))
            .map(|tag| format!("{list}{sign}{tag}"))
            .collect::<Vec<_>>()
    };
    for sign in ["tag:", "@"] {
        if let Some(start) = part.strip_prefix(sign) {
            return tagged(sign, start);
        }
    }
    let listed = list.split(',').map(str::trim).collect::<Vec<_>>();
    let mut found = names(servers, part, |server| {
        !listed
            .iter()
            .any(|name| server.name.eq_ignore_ascii_case(name))
    });
    if list.is_empty() {
        // These open with `connect open`.
        found.retain(|name| !RESERVED_NAMES.contains(&name.as_str()));
        // The words of the command are not in the way of someone with servers.
        if !part.is_empty() || found.is_empty() {
            found.extend(
                connect
                    .get_subcommands()
                    .map(|action| action.get_name().to_owned())
                    .filter(|action| action.starts_with(part)),
            );
        }
    } else {
        found.retain(|name| !name.contains(','));
        for name in &mut found {
            name.insert_str(0, list);
        }
    }
    if !part.is_empty() && "tag:".starts_with(part) {
        found.extend(tagged("tag:", ""));
    }
    found
}

/// The wanted names that start with the word, or else the one it stands for.
fn names(
    servers: &[SavedServer],
    word: &str,
    wanted: impl Fn(&SavedServer) -> bool,
) -> Vec<String> {
    let start = word.to_lowercase();
    let found = servers
        .iter()
        .filter(|server| wanted(server) && server.name.to_lowercase().starts_with(&start))
        .map(|server| server.name.clone())
        .collect::<Vec<_>>();
    match find(servers, word) {
        NameMatch::Partial(server) if found.is_empty() && wanted(server) => {
            vec![server.name.clone()]
        }
        _ => found,
    }
}

fn tags(servers: &[SavedServer], start: &str) -> Vec<String> {
    let start = start.to_lowercase();
    let production = servers
        .iter()
        .any(|server| server.production)
        .then_some("production");
    known_tags(servers)
        .into_iter()
        .chain(production)
        .filter(|tag| tag.to_lowercase().starts_with(&start))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::Fixture;

    /// The answers to the Tab key after these words, as the shells ask for them.
    fn tab(fixture: &Fixture, words: &[&str]) -> Vec<String> {
        let words = words
            .iter()
            .map(|word| format!("={word}"))
            .collect::<Vec<_>>();
        let mut arguments = vec!["list", "--complete"];
        arguments.extend(words.iter().map(String::as_str));
        let answer = fixture.answer(&arguments, None);
        assert!(answer.next.is_ok() && answer.notes.is_empty(), "{words:?}");
        answer.out.lines().map(str::to_owned).collect()
    }

    fn servers() -> Fixture {
        let fixture = Fixture::with_settings("Host web-09 build\n  User deploy\n");
        for server in [
            ["--tag=web", "web-01", "deploy@web1.example.com"],
            ["--tag=web", "web-02", "deploy@web2.example.com"],
            ["--tag=production", "shop-db", "admin@db.example.com"],
            ["--tag=web", "Front door", "deploy@front.example.com"],
        ] {
            let saved = fixture.answer(&[&["add"], &server[..]].concat(), None);
            assert!(saved.next.is_ok(), "{}", saved.error());
        }
        fixture
    }

    #[test]
    fn a_server_is_completed_by_its_start_or_by_the_one_word_it_stands_for() {
        let fixture = servers();
        assert_eq!(tab(&fixture, &["web-"]), ["web-01", "web-02", "web-09"]);
        assert_eq!(tab(&fixture, &["WEB-01"]), ["web-01"]);
        assert_eq!(tab(&fixture, &["fro"]), ["Front door"]);
        assert_eq!(tab(&fixture, &["db"]), ["shop-db"]);
        assert_eq!(tab(&fixture, &["open", "bui"]), ["build"]);
        assert_eq!(
            tab(&fixture, &["-t", "--parallel", "4", "shop"]),
            ["shop-db"]
        );
        // Only a saved one can be removed or used as the jump host of another.
        assert_eq!(tab(&fixture, &["remove", "web-0"]), ["web-01", "web-02"]);
        assert_eq!(tab(&fixture, &["add", "app", "-J", "sh"]), ["shop-db"]);
        assert_eq!(tab(&fixture, &["add", "--replace", "sh"]), ["shop-db"]);
        assert_eq!(
            tab(&fixture, &["import", "aws", "--jump", "sh"]),
            ["shop-db"]
        );
        // An address and the command for the server are left to the shell.
        for words in [
            &["deploy@web"][..],
            &["web-01", "upt"],
            &["web-01", "ls", "--col"],
            &["--parallel", ""],
            &["--", "web"],
            &["add", "we"],
            &["import", "aws", "--key", ""],
        ] {
            assert!(tab(&fixture, words).is_empty(), "{words:?}");
        }
    }

    #[test]
    fn the_last_part_of_a_list_is_completed_and_never_named_twice() {
        let fixture = servers();
        assert_eq!(
            tab(&fixture, &["web-01,web-"]),
            ["web-01,web-02", "web-01,web-09"]
        );
        assert_eq!(tab(&fixture, &["tag:w"]), ["tag:web"]);
        assert_eq!(tab(&fixture, &["shop-db,@w"]), ["shop-db,@web"]);
        assert_eq!(tab(&fixture, &["ta"]), ["tag:production", "tag:web"]);
        assert_eq!(tab(&fixture, &["list", "--tag", "pro"]), ["production"]);
    }

    #[test]
    fn the_words_and_options_of_the_command_are_completed_too() {
        let fixture = servers();
        assert_eq!(tab(&fixture, &["rem"]), ["remove"]);
        assert_eq!(
            tab(&fixture, &["import", ""]),
            ["aws", "gcloud", "azure", "-"]
        );
        assert_eq!(tab(&fixture, &["--pa"]), ["--parallel"]);
        assert_eq!(tab(&fixture, &["import", "aws", "--pr"]), ["--private"]);
        assert!(tab(&fixture, &["list", "--comp"]).is_empty());
        // Someone with servers wants one of them first.
        assert_eq!(tab(&fixture, &[""]).len(), 6);
        assert!(tab(&Fixture::new(), &[""]).contains(&"add".to_owned()));
    }
}
