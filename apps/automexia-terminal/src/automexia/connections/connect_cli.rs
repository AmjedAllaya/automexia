//! `automexia connect`: open, save and list servers from the prompt.
//!
//! The person runs this command themselves, in their own terminal, so it starts
//! OpenSSH exactly like `automexia +ssh` does: as their own foreground program,
//! with OpenSSH owning sign-in, host keys and configuration. It does not use and
//! does not change the Connection Hub's managed launch, which stays off. A saved
//! server is opened with the arguments the Hub itself prepares, so both always
//! reach the same machine in the same way. A host of the person's own SSH settings
//! is opened by its name alone, so everything set for it applies.
use super::direct_openssh::{
    prepare_literal_server, split_literal_destination, LiteralPreparationError,
    LiteralServer,
};
use super::forward_spec::format_forwards;
use super::library::CREDENTIAL_SOURCE_IDENTITY_OWNER;
use super::saved_servers::{
    add_settings_hosts, find, mark_used, save_edit, saved_servers, suggested_name,
    NameMatch, SavedServer, MAX_SERVER_NAME_BYTES, RESERVED_NAMES,
};
use super::server_access::{settle_key_file, through_saved, KeyFolder};
use super::ssh_line::{names_ssh, parse_words, split_words, SshLine, SshLineError};
use super::{
    preview_library_edit, ConnectionLibraryDocument, ConnectionLibraryStore, LibraryEdit,
    LibraryError, LibraryErrorCode, ProfileEditor,
};
use crate::automexia::{local_tools::ToolSession, ssh_wrapper};
use crate::cli::{ConnectAction, ConnectCommand};
use automexia_connectivity::connections::{
    key_file, prepare_direct_openssh, validate_profile, ConnectionProfileV1,
    DirectOpenSshPreparation, TransportDescriptor,
};
use automexia_devops_ssh::{MetadataDocument, MetadataStore};
use std::{
    collections::BTreeSet,
    error::Error,
    ffi::OsString,
    fmt, fs,
    io::{self, BufRead, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::ExitStatus,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use unicode_width::UnicodeWidthStr;

mod complete;
mod import;
mod many;
mod settings;
mod targets;

/// The longest destination handed to OpenSSH as typed.
const MAX_TYPED_DESTINATION_BYTES: usize = 512;
/// The longest answer read at a question.
const MAX_ANSWER_BYTES: u64 = 1024;
/// Rows shown when the person is asked to choose.
const MAX_CHOICES: usize = 50;
/// How often a write is tried while the application writes the same file.
const WRITE_ATTEMPTS: u32 = 5;
const WRITE_PAUSE: Duration = Duration::from_millis(40);

#[derive(Debug, PartialEq, Eq)]
enum ConnectError {
    NotADestination,
    NothingChosen,
    Ambiguous(Vec<String>),
    ProductionShortName(String),
    CommandIsAnOption,
    ExternalIdentity(String),
    NotPrepared(String),
    Line(SshLineError),
    NameMissing,
    NameReserved,
    NameNotAllowed,
    NameTaken { name: String, address: String },
    AdvancedServer(String),
    NotRestated,
    UnknownServer,
    FromSettings(String),
    ConfirmationNeeded(String),
    Saving(&'static str),
    Library(LibraryErrorCode),
    List(targets::ListError),
}

impl fmt::Display for ConnectError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotADestination => formatter.write_str(
                "that is not a server name or address; write a saved name, a host such as web.example.com, or user@host:port",
            ),
            Self::NothingChosen => formatter.write_str("no server was chosen"),
            Self::Ambiguous(names) => write!(
                formatter,
                "that name fits {}; type more of it",
                names.join(", ")
            ),
            Self::ProductionShortName(name) => write!(
                formatter,
                "{name} is marked production; type its full name, or add --yes to open it from a short one"
            ),
            Self::CommandIsAnOption => formatter.write_str(
                "the command for the server starts with a dash, so ssh would read it as one of its own options",
            ),
            Self::ExternalIdentity(name) => write!(
                formatter,
                "{name} signs in through a saved credential source, which cannot be used from here yet; choose the OpenSSH default identity for it in the Connection Hub"
            ),
            Self::NotPrepared(name) => write!(
                formatter,
                "{name} uses settings that cannot be opened from here; review it in the Connection Hub"
            ),
            Self::Line(error) => formatter.write_str(error.diagnostic()),
            Self::NameMissing => formatter.write_str(
                "give this server a name: amx connect add NAME ADDRESS",
            ),
            Self::NameReserved => write!(
                formatter,
                "{} are words of this command; pick another name",
                RESERVED_NAMES.join(", ")
            ),
            Self::NameNotAllowed => write!(
                formatter,
                "a name is at most {MAX_SERVER_NAME_BYTES} bytes, holds no control characters and does not start with - or @"
            ),
            Self::NameTaken { name, address } => write!(
                formatter,
                "{name} is already saved as {address}; pick another name, or add --replace to change it"
            ),
            Self::AdvancedServer(name) => write!(
                formatter,
                "{name} uses settings this command does not hold, so it was left as it is"
            ),
            Self::NotRestated => formatter.write_str(
                "no saved server has that name, so there is nothing to replace; leave out --replace to save it",
            ),
            Self::UnknownServer => formatter.write_str(
                "no saved server has that name; run amx connect list to see them",
            ),
            Self::FromSettings(name) => write!(
                formatter,
                "{name} is in your SSH settings, not saved here; take it out of ~/.ssh/config to remove it"
            ),
            Self::ConfirmationNeeded(name) => write!(
                formatter,
                "nothing was removed; add --yes to remove {name} without being asked"
            ),
            Self::Saving(reason) => formatter.write_str(reason),
            Self::Library(code) => formatter.write_str(match code {
                LibraryErrorCode::Busy | LibraryErrorCode::StaleRevision => {
                    "the saved servers are being changed right now; try again"
                }
                LibraryErrorCode::ReferencedEntity => {
                    "a saved workspace still uses this server, so it was kept"
                }
                LibraryErrorCode::ReadOnly => {
                    "the folder that holds the saved servers is read-only"
                }
                LibraryErrorCode::DiskFull => "the disk is full, so nothing was saved",
                LibraryErrorCode::RecoveryRequired | LibraryErrorCode::Malformed => {
                    "the saved servers could not be read; open the Connection Hub to recover them"
                }
                _ => "the saved servers could not be read or written",
            }),
            Self::List(error) => error.fmt(formatter),
        }
    }
}

impl Error for ConnectError {}

impl From<targets::ListError> for ConnectError {
    fn from(error: targets::ListError) -> Self {
        Self::List(error)
    }
}

impl From<LibraryError> for ConnectError {
    fn from(error: LibraryError) -> Self {
        Self::Library(error.code())
    }
}

impl From<SshLineError> for ConnectError {
    fn from(error: SshLineError) -> Self {
        Self::Line(error)
    }
}

/// Where the command talks to the person. Questions and notes go to the error
/// stream, so standard output holds only what was asked for.
struct Console<'a> {
    /// Absent when nobody can answer, such as in a script.
    answers: Option<&'a mut dyn BufRead>,
    out: &'a mut dyn Write,
    notes: &'a mut dyn Write,
}

impl Console<'_> {
    fn note(&mut self, text: impl fmt::Display) -> io::Result<()> {
        writeln!(self.notes, "{text}")
    }

    /// Ask one question. `None` means that nobody can answer or the input ended.
    fn ask(&mut self, question: impl fmt::Display) -> io::Result<Option<String>> {
        let Some(answers) = self.answers.as_mut() else {
            return Ok(None);
        };
        write!(self.notes, "{question} ")?;
        self.notes.flush()?;
        let mut answer = String::new();
        if answers.take(MAX_ANSWER_BYTES).read_line(&mut answer)? == 0 {
            writeln!(self.notes)?;
            return Ok(None);
        }
        Ok(Some(answer.trim().to_owned()))
    }

    fn agrees(&mut self, question: impl fmt::Display) -> io::Result<bool> {
        Ok(self
            .ask(format_args!("{question} [y/N]"))?
            .is_some_and(|answer| {
                answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes")
            }))
    }
}

/// What is left to do once the command has been worked out.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    Done,
    Connect(Vec<OsString>),
    /// One command on several servers.
    Run(many::Job),
    /// Ask a cloud or read a list, then save what it has.
    Import,
}

/// The folders a command reads.
#[derive(Clone, Copy)]
struct Places<'a> {
    /// Automexia's own configuration folder.
    root: &'a Path,
    /// The home folder of the person whose SSH settings `ssh` will read. Absent
    /// when `ssh` runs somewhere else, such as inside a WSL distribution.
    home: Option<&'a Path>,
}

/// The saved servers of one configuration folder.
struct Servers {
    library: ConnectionLibraryDocument,
    metadata: MetadataDocument,
    list: Vec<SavedServer>,
}

impl Servers {
    /// Nothing is created for someone who has not saved a server yet.
    fn load(root: &Path) -> Result<Self, ConnectError> {
        let library = if root.join("connections").exists() {
            open_library(root)?.load()?.document
        } else {
            ConnectionLibraryDocument::default()
        };
        let metadata = load_metadata(root);
        let list = saved_servers(&library, &metadata);
        Ok(Self {
            library,
            metadata,
            list,
        })
    }

    /// The saved servers and the hosts of the SSH settings. Settings that cannot
    /// be read leave the list as it is; `ssh` still reads them itself.
    fn load_all(places: Places<'_>) -> Result<(Self, settings::Reading), ConnectError> {
        let mut servers = Self::load(places.root)?;
        let reading = servers.add_settings(places);
        Ok((servers, reading))
    }

    fn add_settings(&mut self, places: Places<'_>) -> settings::Reading {
        let (records, reading) = settings::read(places.home);
        add_settings_hosts(&mut self.list, &records, &self.metadata);
        reading
    }

    fn profile(
        &self,
        server: &SavedServer,
    ) -> Result<&ConnectionProfileV1, ConnectError> {
        server
            .index
            .and_then(|index| self.library.profiles.profiles.get(index))
            .ok_or(ConnectError::UnknownServer)
    }

    /// What `ssh` is started with.
    fn arguments(&self, server: &SavedServer) -> Result<Vec<String>, ConnectError> {
        if server.index.is_none() {
            return typed_destination(&server.name);
        }
        Ok(self.prepare(server)?.arguments().to_vec())
    }

    /// The same as text, for `--print`.
    fn command_line(&self, server: &SavedServer) -> Result<String, ConnectError> {
        if server.index.is_none() {
            return Ok(typed_command_line(&typed_destination(&server.name)?));
        }
        Ok(self.prepare(server)?.user_owned_command())
    }

    fn prepare(
        &self,
        server: &SavedServer,
    ) -> Result<DirectOpenSshPreparation, ConnectError> {
        let profile = self.profile(server)?;
        if profile.identity.owner == CREDENTIAL_SOURCE_IDENTITY_OWNER {
            return Err(ConnectError::ExternalIdentity(server.name.clone()));
        }
        prepare_direct_openssh(profile)
            .map_err(|_| ConnectError::NotPrepared(server.name.clone()))
    }
}

fn open_library(root: &Path) -> Result<ConnectionLibraryStore, LibraryError> {
    ConnectionLibraryStore::open(root.join("connections"))
}

fn open_metadata(root: &Path) -> Option<MetadataStore> {
    MetadataStore::new(metadata_root(root)).ok()
}

/// Names and marks given in the Hub are extra; the servers open without them.
fn load_metadata(root: &Path) -> MetadataDocument {
    if !metadata_root(root).exists() {
        return MetadataDocument::default();
    }
    open_metadata(root)
        .and_then(|store| store.load().ok())
        .unwrap_or_default()
}

fn metadata_root(root: &Path) -> PathBuf {
    root.join("extensions").join("devops-ssh")
}

/// Run `automexia connect`. Returns the status of OpenSSH when it was started.
pub fn execute_connect_command(
    command: &ConnectCommand,
    session: &ToolSession,
) -> Result<Option<ExitStatus>, Box<dyn Error>> {
    let interactive = io::stdin().is_terminal() && io::stderr().is_terminal();
    let mut answers = interactive.then(|| io::stdin().lock());
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default();
    let root = &rio_backend::config::config_dir_path();
    let home = dirs::home_dir().filter(|_| !session.has_guest_hints());
    let next = run(
        command,
        Places {
            root,
            home: home.as_deref(),
        },
        now_ms,
        &mut Console {
            answers: answers.as_mut().map(|answers| answers as &mut dyn BufRead),
            out: &mut io::stdout().lock(),
            notes: &mut io::stderr().lock(),
        },
    );
    // OpenSSH reads the terminal itself.
    drop(answers);
    let ended = match next {
        Ok(Next::Done) => Ok(None),
        Ok(Next::Connect(arguments)) => ssh_wrapper::execute(
            &ssh_wrapper::Command {
                shell: ssh_wrapper::Shell::Auto,
                integration: ssh_wrapper::Integration::Terminal,
                forward_env: None,
                terminfo: None,
                force_tty: false,
                helper_upload: None,
                arguments,
            },
            session,
        )
        .map(Some)
        .map_err(Into::into),
        Ok(Next::Run(job)) => many::execute(&job, session).map(|()| None),
        Ok(Next::Import) => match &command.action {
            Some(ConnectAction::Import(arguments)) => {
                import::execute(arguments, root, session, interactive).map(|()| None)
            }
            _ => Ok(None),
        },
        Err(error) => Err(error),
    };
    match ended {
        // A reader that closed the pipe early, such as `head`, is not a failure.
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::BrokenPipe) =>
        {
            Ok(None)
        }
        ended => ended,
    }
}

fn run(
    command: &ConnectCommand,
    places: Places<'_>,
    now_ms: u64,
    console: &mut Console<'_>,
) -> Result<Next, Box<dyn Error>> {
    let root = places.root;
    match &command.action {
        Some(ConnectAction::Open(open)) => {
            self::open(Some(&open.server), &open.how, places, now_ms, console)
        }
        Some(ConnectAction::Add {
            replace,
            tags,
            open,
            server,
        }) => {
            let (name, line) = read_server(server)?;
            let saved = save(root, name.as_deref(), &line, tags, *replace)?;
            describe_saved(&saved, &line, console)?;
            if *open {
                return start_saved(&saved.name, root, now_ms);
            }
            Ok(Next::Done)
        }
        Some(ConnectAction::List {
            json,
            names,
            tags,
            saved,
            complete,
        }) => {
            let home = places.home.filter(|_| !saved);
            let (mut servers, reading) = Servers::load_all(Places { home, ..places })?;
            if let Some(words) = complete {
                for answer in complete::answers(words, &servers.list) {
                    writeln!(console.out, "{answer}")?;
                }
                return Ok(Next::Done);
            }
            if !tags.is_empty() {
                let kept = targets::tagged(&servers.list, tags)
                    .map_err(ConnectError::from)?
                    .into_iter()
                    .map(|server| server.id.clone())
                    .collect::<BTreeSet<_>>();
                servers.list.retain(|server| kept.contains(&server.id));
            }
            write_list(&servers, *json, *names, now_ms, console)?;
            if let Some(note) = reading.note() {
                console.note(note)?;
            }
            Ok(Next::Done)
        }
        Some(ConnectAction::Remove { server, yes }) => {
            remove(server, *yes, places, console)?;
            Ok(Next::Done)
        }
        Some(ConnectAction::Import(_)) => Ok(Next::Import),
        None => self::open(
            command.server.as_deref(),
            &command.how,
            places,
            now_ms,
            console,
        ),
    }
}

// Opening.

fn open(
    typed: Option<&str>,
    how: &crate::cli::ConnectHow,
    places: Places<'_>,
    now_ms: u64,
    console: &mut Console<'_>,
) -> Result<Next, Box<dyn Error>> {
    if how
        .command
        .first()
        .is_some_and(|word| word.as_encoded_bytes().first() == Some(&b'-'))
    {
        return Err(ConnectError::CommandIsAnOption.into());
    }
    let servers = Servers::load(places.root).map(|mut servers| {
        // A full name of a saved server needs nothing else.
        let known = typed.is_some_and(|typed| {
            matches!(find(&servers.list, typed), NameMatch::Exact(_))
        });
        if !known {
            servers.add_settings(places);
        }
        servers
    });
    let chosen = match typed {
        None => {
            let servers = servers.as_ref().map_err(clone_error)?;
            if servers.list.is_empty() || console.answers.is_none() {
                write_list(servers, false, false, now_ms, console)?;
                return Ok(Next::Done);
            }
            Some(choose(
                &servers.list.iter().collect::<Vec<_>>(),
                now_ms,
                console,
            )?)
        }
        Some(list) if targets::reads_as_list(list) => {
            let servers = servers.as_ref().map_err(clone_error)?;
            match targets::several(&servers.list, list)? {
                Some(picks) if how.print || !how.command.is_empty() => {
                    return many::plan(servers, &picks, how, console);
                }
                Some(picks) => Some(one_of(&picks, list, how.yes, now_ms, console)?),
                None => one_named(&servers.list, list, how.yes, now_ms, console)?,
            }
        }
        Some(typed) => match &servers {
            Ok(servers) => one_named(&servers.list, typed, how.yes, now_ms, console)?,
            // A full address needs no saved server.
            Err(_) if typed.contains(['@', '.', ':']) => None,
            Err(error) => return Err(clone_error(error).into()),
        },
    };
    let mut arguments = Vec::new();
    if how.tty {
        arguments.push(OsString::from("-t"));
    }
    match (chosen, typed, &servers) {
        (Some(server), _, Ok(servers)) => {
            if how.print {
                writeln!(console.out, "{}", servers.command_line(server)?)?;
                return Ok(Next::Done);
            }
            arguments.extend(servers.arguments(server)?.into_iter().map(OsString::from));
            record_use(places.root, server, now_ms);
        }
        (None, Some(typed), _) => {
            let destination = typed_destination(typed)?;
            if how.print {
                writeln!(console.out, "{}", typed_command_line(&destination))?;
                return Ok(Next::Done);
            }
            if servers.is_ok_and(|servers| !servers.list.is_empty())
                && !typed.contains(['@', '.', ':'])
            {
                console.note("No saved server has that name, so ssh looks it up.")?;
            }
            arguments.extend(destination.into_iter().map(OsString::from));
        }
        _ => return Err(ConnectError::NothingChosen.into()),
    }
    arguments.extend(how.command.iter().cloned());
    Ok(Next::Connect(arguments))
}

/// The saved server a name or the start of one stands for.
fn one_named<'a>(
    servers: &'a [SavedServer],
    typed: &str,
    yes: bool,
    now_ms: u64,
    console: &mut Console<'_>,
) -> Result<Option<&'a SavedServer>, Box<dyn Error>> {
    Ok(match find(servers, typed) {
        NameMatch::Exact(server) => Some(server),
        NameMatch::Partial(server) => Some(confirm_short(server, yes, console)?),
        NameMatch::Several(matches) if console.answers.is_some() => {
            Some(choose(&matches, now_ms, console)?)
        }
        NameMatch::Several(matches) => return Err(ambiguous(&matches).into()),
        NameMatch::Unknown => None,
    })
}

/// A list without a command: open the only server in it, or let the person pick
/// one of those a tag stands for. Several shells at one prompt do not work.
fn one_of<'a>(
    picks: &[targets::Pick<'a>],
    typed: &str,
    yes: bool,
    now_ms: u64,
    console: &mut Console<'_>,
) -> Result<&'a SavedServer, Box<dyn Error>> {
    let saved = picks
        .iter()
        .map(|pick| match pick {
            targets::Pick::Saved(server) => Some(*server),
            targets::Pick::Typed(_) => None,
        })
        .collect::<Option<Vec<_>>>();
    match saved.as_deref() {
        Some([server]) => confirm_short(server, yes, console),
        Some(servers) if !typed.contains(',') && console.answers.is_some() => {
            choose(servers, now_ms, console)
        }
        _ => Err(ConnectError::from(targets::ListError::CommandMissing).into()),
    }
}

/// Open a server that was saved a moment ago.
fn start_saved(name: &str, root: &Path, now_ms: u64) -> Result<Next, Box<dyn Error>> {
    let servers = Servers::load(root)?;
    let NameMatch::Exact(server) = find(&servers.list, name) else {
        return Err(ConnectError::UnknownServer.into());
    };
    let arguments = servers
        .arguments(server)?
        .into_iter()
        .map(OsString::from)
        .collect();
    record_use(root, server, now_ms);
    Ok(Next::Connect(arguments))
}

fn clone_error(error: &ConnectError) -> ConnectError {
    match error {
        ConnectError::Library(code) => ConnectError::Library(*code),
        _ => ConnectError::UnknownServer,
    }
}

/// Name the servers a text fits. Servers that share one name are told apart by
/// the identifier, which is accepted wherever a name is.
fn ambiguous(servers: &[&SavedServer]) -> ConnectError {
    const SHOWN: usize = 8;
    let shared = servers
        .windows(2)
        .all(|pair| pair[0].name.to_lowercase() == pair[1].name.to_lowercase());
    let mut names = servers
        .iter()
        .take(SHOWN)
        .map(|server| {
            if shared {
                format!("{} ({})", server.id, server.address)
            } else {
                server.name.clone()
            }
        })
        .collect::<Vec<_>>();
    if servers.len() > SHOWN {
        names.push(format!("{} more", servers.len() - SHOWN));
    }
    ConnectError::Ambiguous(names)
}

/// A short name is a guess, so say which server it became, and never guess a
/// production server without a yes.
fn confirm_short<'a>(
    server: &'a SavedServer,
    yes: bool,
    console: &mut Console<'_>,
) -> Result<&'a SavedServer, Box<dyn Error>> {
    if yes || !server.production {
        console.note(format_args!("Opening {} ({})", server.name, server.address))?;
        return Ok(server);
    }
    if console.answers.is_none() {
        return Err(ConnectError::ProductionShortName(server.name.clone()).into());
    }
    if console.agrees(format_args!(
        "Open {} ({})? It is marked production.",
        server.name, server.address
    ))? {
        Ok(server)
    } else {
        Err(ConnectError::NothingChosen.into())
    }
}

/// Let the person pick a server by number or by more of its name.
fn choose<'a>(
    servers: &[&'a SavedServer],
    now_ms: u64,
    console: &mut Console<'_>,
) -> Result<&'a SavedServer, Box<dyn Error>> {
    let mut offered = servers.to_vec();
    loop {
        let shown = offered.len().min(MAX_CHOICES);
        write_rows(&offered[..shown], true, now_ms, console.notes)?;
        if offered.len() > shown {
            console.note(format_args!(
                "     and {} more; type part of a name to find one",
                offered.len() - shown
            ))?;
        }
        let Some(answer) = console.ask("Open which server? (number or name)")? else {
            return Err(ConnectError::NothingChosen.into());
        };
        if answer.is_empty() {
            return Err(ConnectError::NothingChosen.into());
        }
        let list = offered.iter().copied().cloned().collect::<Vec<_>>();
        match find(&list, &answer) {
            NameMatch::Exact(server) => return same(&offered, server),
            _ if row_number(&answer).is_some_and(|number| number <= shown) => {
                return row_number(&answer)
                    .and_then(|number| offered.get(number - 1).copied())
                    .ok_or_else(|| ConnectError::NothingChosen.into());
            }
            NameMatch::Partial(server) => {
                return confirm_short(same(&offered, server)?, false, console);
            }
            NameMatch::Several(matches) => {
                let ids = matches
                    .iter()
                    .map(|server| server.id.as_str())
                    .collect::<Vec<_>>();
                offered.retain(|server| ids.contains(&server.id.as_str()));
            }
            NameMatch::Unknown => {
                console.note("No server in this list has that name or number.")?;
            }
        }
    }
}

/// A row number exactly as it is shown, so `01` still means a name such as
/// `web-01`.
fn row_number(answer: &str) -> Option<usize> {
    answer
        .parse::<usize>()
        .ok()
        .filter(|number| *number > 0 && number.to_string() == answer)
}

fn same<'a>(
    servers: &[&'a SavedServer],
    wanted: &SavedServer,
) -> Result<&'a SavedServer, Box<dyn Error>> {
    servers
        .iter()
        .copied()
        .find(|server| server.id == wanted.id)
        .ok_or_else(|| ConnectError::NothingChosen.into())
}

/// The arguments for a destination that is not saved. The text goes to OpenSSH
/// as the person typed it, so the names in their own configuration work with
/// everything that is set for them; only `user@host:port`, which OpenSSH does
/// not read, is taken apart.
fn typed_destination(typed: &str) -> Result<Vec<String>, ConnectError> {
    if typed.is_empty()
        || typed.len() > MAX_TYPED_DESTINATION_BYTES
        || typed.starts_with('-')
        || typed
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(ConnectError::NotADestination);
    }
    let Some(parts) = split_literal_destination(typed) else {
        return Ok(vec![typed.to_owned()]);
    };
    let mut arguments = Vec::new();
    if let Some(port) = parts.port {
        arguments.extend(["-p".to_owned(), port]);
    }
    arguments.push(match parts.user {
        Some(user) => format!("{user}@{}", parts.host),
        None => parts.host,
    });
    Ok(arguments)
}

fn typed_command_line(destination: &[String]) -> String {
    format!("ssh {}", destination.join(" "))
}

/// Remember when a server was last opened, so the ones in use come first in the
/// list and in the Connection Hub. Connecting never waits for it or fails on it.
fn record_use(root: &Path, server: &SavedServer, now_ms: u64) {
    let Some(store) = open_metadata(root) else {
        return;
    };
    for attempt in 0..WRITE_ATTEMPTS {
        if attempt > 0 {
            thread::sleep(WRITE_PAUSE);
        }
        let Ok(mut document) = store.load() else {
            return;
        };
        mark_used(
            &mut document,
            &server.id,
            &server.tags,
            server.favorite,
            now_ms,
        );
        if store.compare_and_swap(document.revision, &document).is_ok() {
            return;
        }
    }
}

// Saving.

/// Read the words of `amx connect add`: an address or an `ssh` command, and
/// before it an optional name.
fn read_server(words: &[String]) -> Result<(Option<String>, SshLine), ConnectError> {
    let mut words = words.to_vec();
    // A command pasted in quotes arrives as one word.
    if words.len() <= 2 {
        if let Some(line) = words.pop() {
            words.extend(split_words(&line)?);
        }
    }
    let starts_a_command =
        |word: &String| names_ssh(word) || matches!(word.as_str(), "$" | "%" | "#" | ">");
    if let [name, rest @ ..] = words.as_slice() {
        if !rest.is_empty() && !name.starts_with('-') && !starts_a_command(name) {
            match parse_words(rest) {
                Ok(line) => return Ok((Some(name.clone()), line)),
                // The first word is the address and options follow it.
                Err(SshLineError::MissingDestination) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok((None, parse_words(&words)?))
}

fn check_name(name: &str) -> Result<(), ConnectError> {
    if RESERVED_NAMES
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
    {
        return Err(ConnectError::NameReserved);
    }
    if name.trim().is_empty()
        || name.len() > MAX_SERVER_NAME_BYTES
        || name.starts_with(['-', '@'])
        || name.chars().any(char::is_control)
    {
        return Err(ConnectError::NameNotAllowed);
    }
    Ok(())
}

/// A name for a server that was given none.
fn free_name(list: &[SavedServer], host: &str) -> Option<String> {
    suggested_name(host, |name| {
        check_name(name).is_ok() && !matches!(find(list, name), NameMatch::Exact(_))
    })
    .map(str::to_owned)
}

#[derive(Debug, PartialEq, Eq)]
struct Saved {
    name: String,
    address: String,
    /// The servers it goes through, first one first.
    jumps: Vec<String>,
    key_file: Option<String>,
    /// A jump host is a saved server with a key file. `ssh` takes one key file,
    /// for the server itself, so that one is not used.
    jump_key_unused: bool,
    /// Whether anything was written.
    changed: bool,
}

impl Saved {
    fn of(name: &str, profile: &ConnectionProfileV1, changed: bool) -> Self {
        Self {
            name: name.to_owned(),
            address: profile.public_target.clone(),
            jumps: match &profile.transport {
                TransportDescriptor::OpenSshAlias { proxy_jump, .. }
                | TransportDescriptor::OpenSshExplicit { proxy_jump, .. } => {
                    proxy_jump.clone()
                }
                _ => Vec::new(),
            },
            key_file: key_file(&profile.identity).map(str::to_owned),
            jump_key_unused: false,
            changed,
        }
    }
}

fn save(
    root: &Path,
    name: Option<&str>,
    line: &SshLine,
    tags: &[String],
    replace: bool,
) -> Result<Saved, ConnectError> {
    let mut line = line.clone();
    if let Some(path) = &mut line.key_file {
        // The shell that ran this command has a folder, and the path starts there.
        let folder = std::env::current_dir()
            .map_err(|_| typed(LiteralPreparationError::RelativeKeyFile))?;
        *path = settle_key_file(path, KeyFolder::Current(&folder)).map_err(typed)?;
    }
    if let Some(name) = name {
        check_name(name)?;
    }
    // What can be refused is, before anything is created.
    prepare_line(&line, &line.jumps)?;
    // The first server may be saved before Automexia has ever been opened.
    fs::create_dir_all(root).map_err(|_| ConnectError::Library(LibraryErrorCode::Io))?;
    let store = open_library(root)?;
    let mut attempt = 0;
    loop {
        let (saved, edit) = plan_save(root, &store, name, &line, tags, replace)?;
        let Some(edit) = edit else {
            return Ok(saved);
        };
        match commit(&store, edit) {
            Ok(()) => return Ok(saved),
            Err(error) => {
                attempt += 1;
                if attempt >= WRITE_ATTEMPTS || !is_contention(&error) {
                    return Err(error.into());
                }
                thread::sleep(WRITE_PAUSE);
            }
        }
    }
}

const fn typed(error: LiteralPreparationError) -> ConnectError {
    ConnectError::Line(SshLineError::Destination(error))
}

fn prepare_line(
    line: &SshLine,
    jumps: &[String],
) -> Result<DirectOpenSshPreparation, ConnectError> {
    prepare_literal_server(&LiteralServer {
        host: &line.host,
        user: line.user.as_deref().unwrap_or_default(),
        port: &line.port.map(|port| port.to_string()).unwrap_or_default(),
        jumps,
        key_file: line.key_file.as_deref(),
    })
    .map_err(typed)
}

fn is_contention(error: &LibraryError) -> bool {
    matches!(
        error.code(),
        LibraryErrorCode::Busy | LibraryErrorCode::StaleRevision
    )
}

/// An edit and the document it was worked out from.
type PlannedEdit = (ConnectionLibraryDocument, LibraryEdit);

fn commit(
    store: &ConnectionLibraryStore,
    (document, edit): PlannedEdit,
) -> Result<(), LibraryError> {
    store.commit_edit(&preview_library_edit(&document, edit)?)?;
    Ok(())
}

fn plan_save(
    root: &Path,
    store: &ConnectionLibraryStore,
    name: Option<&str>,
    line: &SshLine,
    tags: &[String],
    replace: bool,
) -> Result<(Saved, Option<PlannedEdit>), ConnectError> {
    let library = store.load()?.document;
    let list = saved_servers(&library, &load_metadata(root));
    let profile_of = |server: &SavedServer| {
        server
            .index
            .and_then(|index| library.profiles.profiles.get(index))
    };
    let saved_jump = |jump: &str| match find(&list, jump) {
        NameMatch::Exact(server) => profile_of(server),
        _ => None,
    };
    let jumps = through_saved(line.jumps.clone(), saved_jump).map_err(typed)?;
    let prepared = prepare_line(line, &jumps)?;
    let prepared = prepared.profile();
    let same_server = |server: &&SavedServer| {
        profile_of(server).is_some_and(|profile| {
            profile.transport == prepared.transport
                && format_forwards(&profile.tunnels) == format_forwards(&line.forwards)
                // A line without a key file says nothing about signing in.
                && (line.key_file.is_none()
                    || key_file(&profile.identity) == line.key_file.as_deref())
        })
    };
    let saved = |server: &SavedServer| {
        profile_of(server)
            .map(|profile| Saved::of(&server.name, profile, false))
            .ok_or(ConnectError::UnknownServer)
    };
    let existing = match name {
        Some(name) => match find(&list, name) {
            NameMatch::Exact(server) => Some(server),
            NameMatch::Several(matches)
                if matches
                    .iter()
                    .all(|server| server.name.eq_ignore_ascii_case(name)) =>
            {
                return Err(ambiguous(&matches));
            }
            _ => None,
        },
        None => match list.iter().find(same_server) {
            Some(server) => return Ok((saved(server)?, None)),
            None => None,
        },
    };
    let original = match existing {
        Some(server) if same_server(&server) => return Ok((saved(server)?, None)),
        Some(server) if !replace => {
            return Err(ConnectError::NameTaken {
                name: server.name.clone(),
                address: server.address.clone(),
            });
        }
        Some(server) => {
            let profile = profile_of(server).ok_or(ConnectError::UnknownServer)?;
            if !ProfileEditor::editable(profile) {
                return Err(ConnectError::AdvancedServer(server.name.clone()));
            }
            Some(profile)
        }
        None if replace => return Err(ConnectError::NotRestated),
        None => None,
    };
    let name = match (name, original) {
        // Keep the stored spelling; the address is what changes.
        (_, Some(original)) => original.display_name.clone(),
        (Some(name), None) => name.to_owned(),
        (None, None) => free_name(&list, &line.host).ok_or(ConnectError::NameMissing)?,
    };
    let (expected, mut profile) =
        save_edit(&library, original, prepared, &name, line.forwards.clone())
            .map_err(|error| ConnectError::Saving(error.diagnostic()))?;
    match original {
        // A line that names no key file leaves how the server signs in alone.
        Some(original) if line.key_file.is_none() => {
            profile.identity = original.identity.clone();
        }
        Some(_) => {}
        None => profile.tags = tags.to_vec(),
    }
    if validate_profile(&profile).is_err() {
        return Err(ConnectError::NameNotAllowed);
    }
    let mut saved = Saved::of(&name, &profile, true);
    saved.jump_key_unused = line
        .jumps
        .iter()
        .filter_map(|jump| saved_jump(jump))
        .any(|jump| key_file(&jump.identity).is_some());
    let edit = LibraryEdit::put_profile(expected, profile);
    Ok((saved, Some((library, edit))))
}

/// The command that opens a server, to be copied into any shell. A name can come
/// from a cloud, so nothing in it may be read as more than text; when no quotes do
/// that in every shell, the command is the one that lists the servers.
fn opening(name: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    let quote = if name.chars().all(plain) {
        ""
    } else if name.contains('\\') {
        return "amx connect".into();
    } else if !name
        .contains(['$', '`', '"', '!', '%', '\u{201c}', '\u{201d}', '\u{201e}'])
    {
        "\""
    } else if !name.contains([
        // These end the quotes of PowerShell.
        '\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}',
        // `cmd` has no single quotes, so it must find nothing to act on.
        '%', '&', '|', '<', '>', '^',
    ]) {
        "'"
    } else {
        return "amx connect".into();
    };
    format!("amx connect {quote}{name}{quote}")
}

fn describe_saved(
    saved: &Saved,
    line: &SshLine,
    console: &mut Console<'_>,
) -> io::Result<()> {
    let mut how = saved.address.clone();
    if !saved.jumps.is_empty() {
        how.push_str(", through ");
        how.push_str(&saved.jumps.join(", "));
    }
    if let Some(path) = &saved.key_file {
        how.push_str(", key file ");
        how.push_str(path);
    }
    writeln!(
        console.out,
        "{} {} ({how}). Open it with: {}",
        if saved.changed {
            "Saved"
        } else {
            "Already saved:"
        },
        saved.name,
        opening(&saved.name),
    )?;
    if !line.left_out.is_empty() {
        console.note(format_args!("Not kept: {}.", line.left_out.join(", ")))?;
    }
    if saved.jump_key_unused {
        console.note(
            "ssh does not use the jump host's own key file here. Load that key with ssh-add.",
        )?;
    }
    if let Some(path) = saved.key_file.as_deref().filter(|path| !is_there(path)) {
        console.note(format_args!(
            "There is no file at {path} yet, so ssh will use its other keys."
        ))?;
    }
    Ok(())
}

/// Whether a stored key file path leads to a file here. Nothing is opened.
fn is_there(path: &str) -> bool {
    match (path.strip_prefix("~/"), dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest).is_file(),
        // Another account's folder or no home folder: ssh will know.
        (Some(_), None) => true,
        (None, _) => path.starts_with('~') || Path::new(path).is_file(),
    }
}

// Listing and removing.

fn write_list(
    servers: &Servers,
    json: bool,
    names_only: bool,
    now_ms: u64,
    console: &mut Console<'_>,
) -> Result<(), Box<dyn Error>> {
    if json {
        writeln!(
            console.out,
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema_version": 1,
                "library_revision": servers.library.revision,
                "servers": servers.list.iter().map(|server| serde_json::json!({
                    "id": server.id,
                    "name": server.name,
                    "source": if server.index.is_some() { "saved" } else { "ssh-settings" },
                    "address": server.address,
                    "tags": server.tags,
                    "favorite": server.favorite,
                    "production": server.production,
                    "last_used_at_ms": server.last_used_at_ms,
                })).collect::<Vec<_>>(),
            }))?
        )?;
    } else if names_only {
        for server in &servers.list {
            writeln!(console.out, "{}", server.name)?;
        }
    } else if servers.list.is_empty() {
        writeln!(
            console.out,
            "No saved servers yet. Save one with its address:\n  amx connect add web-01 deploy@web.example.com\nor with a whole ssh command:\n  amx connect add ssh -p 2222 deploy@web.example.com"
        )?;
    } else {
        let rows = servers.list.iter().collect::<Vec<_>>();
        write_rows(&rows, false, now_ms, console.out)?;
    }
    Ok(())
}

fn write_rows(
    servers: &[&SavedServer],
    numbered: bool,
    now_ms: u64,
    out: &mut dyn Write,
) -> io::Result<()> {
    const MAX_COLUMN: usize = 40;
    let column = |text: fn(&SavedServer) -> &str| {
        servers
            .iter()
            .map(|server| text(server).width())
            .filter(|width| *width <= MAX_COLUMN)
            .max()
            .unwrap_or_default()
    };
    let name_width = column(|server| &server.name);
    let address_width = column(|server| &server.address);
    let pad = |text: &str, width: usize| " ".repeat(width.saturating_sub(text.width()));
    for (index, server) in servers.iter().enumerate() {
        let mut marks = Vec::new();
        if server.production {
            marks.push("production".to_owned());
        }
        if server.index.is_none() {
            marks.push("ssh settings".to_owned());
        }
        marks.extend(
            server
                .tags
                .iter()
                .filter(|tag| !tag.eq_ignore_ascii_case("production"))
                .cloned(),
        );
        if let Some(used) = server.last_used_at_ms {
            marks.push(format!(
                "used {} ago",
                crate::automexia::ssh_cache::age(used / 1000, now_ms / 1000)
            ));
        }
        let mut row = String::new();
        if numbered {
            row.push_str(&format!("{:>3}  ", index + 1));
        }
        row.push_str(&server.name);
        row.push_str(&pad(&server.name, name_width));
        row.push_str("  ");
        row.push_str(&server.address);
        if !marks.is_empty() {
            row.push_str(&pad(&server.address, address_width));
            row.push_str("  ");
            row.push_str(&marks.join(", "));
        }
        writeln!(out, "{}", row.trim_end())?;
    }
    Ok(())
}

fn remove(
    typed: &str,
    yes: bool,
    places: Places<'_>,
    console: &mut Console<'_>,
) -> Result<(), Box<dyn Error>> {
    let root = places.root;
    let servers = Servers::load(root)?;
    // Removing never guesses: only a full name counts.
    let server = match find(&servers.list, typed) {
        NameMatch::Exact(server) => server,
        NameMatch::Several(matches)
            if matches
                .iter()
                .all(|server| server.name.eq_ignore_ascii_case(typed)) =>
        {
            return Err(ambiguous(&matches).into());
        }
        _ => {
            let (all, _) = Servers::load_all(places)?;
            return Err(match find(&all.list, typed) {
                NameMatch::Exact(host) if host.index.is_none() => {
                    ConnectError::FromSettings(host.name.clone())
                }
                _ => ConnectError::UnknownServer,
            }
            .into());
        }
    };
    if !yes {
        if console.answers.is_none() {
            return Err(ConnectError::ConfirmationNeeded(server.name.clone()).into());
        }
        if !console
            .agrees(format_args!("Remove {} ({})?", server.name, server.address))?
        {
            console.note("Nothing was removed.")?;
            return Ok(());
        }
    }
    let profile = servers.profile(server)?;
    let edit = LibraryEdit::RemoveProfile {
        expected_entity_revision: profile.revision,
        profile_id: profile.id.clone(),
    };
    let (name, address) = (server.name.clone(), server.address.clone());
    commit(&open_library(root)?, (servers.library.clone(), edit))
        .map_err(ConnectError::from)?;
    writeln!(console.out, "Removed {name} ({address}).")?;
    Ok(())
}

#[cfg(test)]
mod tests;
