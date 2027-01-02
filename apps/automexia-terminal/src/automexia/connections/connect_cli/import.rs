//! `amx connect import`: save the servers a cloud or a list knows, in one step.
//!
//! What would be saved is shown first, and nothing is written before a yes. A
//! server keeps the identifier of its source, so importing again finds it under
//! whatever name it has now and only brings its address up to date.
use super::{
    find, format_forwards, key_file, open_library, opening, prepare_line,
    settle_key_file, suggested_name, through_saved, typed, ConnectError, Console,
    KeyFolder, LibraryEdit, LibraryErrorCode, NameMatch, ProfileEditor, SavedServer,
    Servers, SshLine, ToolSession, WRITE_ATTEMPTS, WRITE_PAUSE,
};
use crate::automexia::connections::{
    preview_library_edit,
    saved_servers::{new_entry, next_entry, BuildError},
    server_access::parse_jumps,
    ConnectionLibraryDocument, ProfilePut,
};
use crate::cli::{ConnectImport, ImportSource};
use automexia_connectivity::connections::{
    validate_profile, ConnectionProfileV1, TransportDescriptor, MAX_PROFILES,
};
use clouds::Cloud;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fmt, fs,
    io::{self, BufRead},
    path::Path,
    thread,
};
use unicode_width::UnicodeWidthStr;

mod clouds;
mod list;

/// Servers shown before the rest is only counted.
const MAX_SHOWN: usize = 50;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ImportError {
    CloudNotAsked(String),
    CloudSilent(&'static str),
    CloudTooMuch(&'static str),
    CloudRefused { program: &'static str, said: String },
    NotUnderstood(&'static str),
    NoCloud,
    ListUnreadable,
    ListTooLong,
    ConfirmationNeeded(usize),
}

impl fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CloudNotAsked(reason) => formatter.write_str(reason),
            Self::CloudSilent(program) => write!(
                formatter,
                "{program} did not answer in a minute; ask for less with its own options after --, such as a region or a project"
            ),
            Self::CloudTooMuch(program) => write!(
                formatter,
                "{program} answered with more than 4 MiB; import in parts with its own options after --, such as a region or a project"
            ),
            Self::CloudRefused { program, said } if said.is_empty() => write!(
                formatter,
                "{program} could not list your servers; sign in with {program} itself and try again"
            ),
            Self::CloudRefused { program, said } => write!(
                formatter,
                "{program} could not list your servers. It said:\n  {said}\nIf you need to sign in, do that with {program} itself and try again"
            ),
            Self::NotUnderstood(program) => write!(
                formatter,
                "{program} answered with something that is not a list of servers; leave out options that change what it prints"
            ),
            Self::NoCloud => formatter.write_str(
                "words after -- are for a cloud's own command, and a list has none",
            ),
            Self::ListUnreadable => {
                formatter.write_str("the list could not be read as text")
            }
            Self::ListTooLong => {
                formatter.write_str("the list is longer than 1 MiB; import it in parts")
            }
            Self::ConfirmationNeeded(count) => write!(
                formatter,
                "nothing was saved; add --yes to save {}",
                counted(*count, "server")
            ),
        }
    }
}

impl Error for ImportError {}

/// One server as its source describes it.
#[derive(Debug, PartialEq, Eq)]
struct Machine {
    /// What the source calls it for as long as it exists.
    key: String,
    name: Option<String>,
    /// Used when it has no name, or none that can be saved.
    fallback_name: String,
    line: SshLine,
    /// The user the source knows, for a server that is new here.
    usual_user: Option<String>,
    tags: Vec<String>,
}

#[derive(Debug, Default)]
struct Reading {
    machines: Vec<Machine>,
    /// What was left out, and why.
    notes: Vec<String>,
}

/// What the person asked for, for every server of this import.
struct Wishes {
    user: Option<String>,
    key_file: Option<String>,
    jumps: Vec<String>,
    tags: Vec<String>,
}

#[derive(Debug)]
struct Planned {
    name: String,
    address: String,
    /// The address it had.
    before: Option<String>,
    put: ProfilePut,
}

#[derive(Debug, Default)]
struct Plan {
    planned: Vec<Planned>,
    unchanged: usize,
    notes: Vec<String>,
}

pub(super) fn execute(
    arguments: &ConnectImport,
    root: &Path,
    session: &ToolSession,
    interactive: bool,
) -> Result<(), Box<dyn Error>> {
    let cloud = Cloud::of(arguments.source);
    let reading = match cloud {
        Some(cloud) => {
            use io::Write as _;
            writeln!(io::stderr(), "Asking {} for your servers.", cloud.program())?;
            let answer = clouds::ask(cloud, &arguments.cloud_options, session)?;
            clouds::read(cloud, &answer, arguments.private)?
        }
        None if !arguments.cloud_options.is_empty() => {
            return Err(ImportError::NoCloud.into());
        }
        None => list::read(io::stdin().lock())?,
    };
    // The list came in where an answer would.
    let mut answers = (interactive && cloud.is_some()).then(|| io::stdin().lock());
    save(
        arguments,
        root,
        reading,
        &mut Console {
            answers: answers.as_mut().map(|answers| answers as &mut dyn BufRead),
            out: &mut io::stdout().lock(),
            notes: &mut io::stderr().lock(),
        },
    )
}

fn save(
    arguments: &ConnectImport,
    root: &Path,
    reading: Reading,
    console: &mut Console<'_>,
) -> Result<(), Box<dyn Error>> {
    let servers = Servers::load(root)?;
    let wishes = Wishes::of(arguments, &servers)?;
    let found = reading.machines.len();
    let plan = plan(arguments.source, &servers, reading.machines, &wishes)?;
    for note in reading.notes.iter().chain(&plan.notes) {
        console.note(note)?;
    }
    if plan.planned.is_empty() {
        writeln!(
            console.out,
            "{}",
            if plan.unchanged == 0 {
                "There is nothing to save.".to_owned()
            } else if plan.unchanged == found {
                format!("Nothing to do: {} saved already.", are(found, "server"))
            } else {
                format!(
                    "Nothing was saved: {} unchanged.",
                    are(plan.unchanged, "server")
                )
            }
        )?;
        return Ok(());
    }
    let chosen = confirm(plan, arguments.yes, console)?;
    if chosen.is_empty() {
        console.note("Nothing was saved.")?;
        return Ok(());
    }
    let changed = chosen.iter().filter(|one| one.before.is_some()).count();
    let new = chosen.len() - changed;
    let example = opening(&chosen[0].name);
    store(root, &servers.library, chosen)?;
    writeln!(
        console.out,
        "Saved {}. Open one with: {example}",
        match (new, changed) {
            (new, 0) => counted(new, "new server"),
            (0, changed) => counted(changed, "changed address"),
            (new, changed) => format!(
                "{} and {}",
                counted(new, "new server"),
                counted(changed, "changed address")
            ),
        }
    )?;
    if let (Some(cloud), true) = (Cloud::of(arguments.source), new > 0) {
        if wishes.user.is_none() && cloud != Cloud::Azure {
            console.note(
                "They open with your own user name. If they need another, run this again with one, such as --user ec2-user or --user ubuntu.",
            )?;
        }
        console.note(format_args!(
            "One command runs on all of them with: amx connect tag:{} uptime",
            cloud.tag()
        ))?;
    }
    Ok(())
}

impl Wishes {
    fn of(arguments: &ConnectImport, servers: &Servers) -> Result<Self, ConnectError> {
        let key_file = arguments
            .key
            .as_deref()
            .map(|path| {
                let folder = std::env::current_dir().unwrap_or_default();
                settle_key_file(path, KeyFolder::Current(&folder)).map_err(typed)
            })
            .transpose()?;
        let jumps = match &arguments.jump {
            Some(jump) => route(servers, parse_jumps(jump).map_err(typed)?)?,
            None => Vec::new(),
        };
        let wishes = Self {
            user: arguments.user.clone(),
            key_file,
            jumps,
            tags: arguments.tags.clone(),
        };
        // Say what is wrong with an option once, not once for each server.
        prepare_line(
            &SshLine {
                host: "server.example.com".to_owned(),
                user: wishes.user.clone(),
                port: None,
                jumps: Vec::new(),
                key_file: wishes.key_file.clone(),
                forwards: Vec::new(),
                left_out: Vec::new(),
            },
            &wishes.jumps,
        )?;
        Ok(wishes)
    }
}

fn route(servers: &Servers, jumps: Vec<String>) -> Result<Vec<String>, ConnectError> {
    through_saved(jumps, |jump| match find(&servers.list, jump) {
        NameMatch::Exact(server) => servers.profile(server).ok(),
        _ => None,
    })
    .map_err(typed)
}

/// The identifier of a server in the library, the same at every import.
fn library_id(source: ImportSource, key: &str) -> String {
    let source = Cloud::of(source).map_or("list", Cloud::tag);
    let mut digest = Sha256::new();
    digest.update(source.as_bytes());
    digest.update([0]);
    digest.update(key.to_lowercase().as_bytes());
    let digest = digest.finalize();
    let key = digest[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("import-{source}-{key}")
}

fn plan(
    source: ImportSource,
    servers: &Servers,
    machines: Vec<Machine>,
    wishes: &Wishes,
) -> Result<Plan, ConnectError> {
    let profiles = &servers.library.profiles.profiles;
    let saved = servers
        .list
        .iter()
        .filter_map(|server| {
            let profile = profiles.get(server.index?)?;
            Some((profile.id.as_str(), (server, profile)))
        })
        .collect::<HashMap<_, _>>();
    let mut names = Names::of(&servers.list);
    let mut seen = HashSet::new();
    let mut plan = Plan::default();
    for machine in machines {
        let id = library_id(source, &machine.key);
        if !seen.insert(id.clone()) {
            plan.notes.push(format!(
                "{} is in the list more than once; the first one counts.",
                shown(&machine.key)
            ));
            continue;
        }
        let step = match saved.get(id.as_str()) {
            Some((server, profile)) => update(servers, server, profile, machine, wishes),
            None => add(source, servers, id, machine, wishes, &mut names),
        };
        match step {
            Ok(Some(planned)) => plan.planned.push(planned),
            Ok(None) => plan.unchanged += 1,
            Err((name, reason)) => plan
                .notes
                .push(format!("{} was left out: {reason}", shown(&name))),
        }
    }
    let new = plan
        .planned
        .iter()
        .filter(|planned| planned.before.is_none())
        .count();
    if profiles.len().saturating_add(new) > MAX_PROFILES {
        return Err(ConnectError::Saving(BuildError::Full.diagnostic()));
    }
    Ok(plan)
}

/// A server that is planned, unchanged (`None`), or left out with its name and
/// the reason.
type Step = Result<Option<Planned>, (String, ConnectError)>;

/// Bring an imported server up to date. Only what the source or the person says
/// now is changed; the rest stays as it was edited.
fn update(
    servers: &Servers,
    server: &SavedServer,
    profile: &ConnectionProfileV1,
    machine: Machine,
    wishes: &Wishes,
) -> Step {
    let refuse = |error| (server.name.clone(), error);
    let TransportDescriptor::OpenSshExplicit {
        user,
        port,
        proxy_jump,
        ..
    } = &profile.transport
    else {
        return Err(refuse(ConnectError::AdvancedServer(server.name.clone())));
    };
    if !ProfileEditor::editable(profile) {
        return Err(refuse(ConnectError::AdvancedServer(server.name.clone())));
    }
    let mut line = machine.line;
    line.user = line
        .user
        .or_else(|| wishes.user.clone())
        .or_else(|| user.clone());
    line.port = line.port.or(*port);
    line.key_file = line.key_file.or_else(|| wishes.key_file.clone());
    let jumps = if !line.jumps.is_empty() {
        route(servers, std::mem::take(&mut line.jumps)).map_err(refuse)?
    } else if !wishes.jumps.is_empty() {
        wishes.jumps.clone()
    } else {
        proxy_jump.clone()
    };
    settle_line(&mut line).map_err(refuse)?;
    let prepared = prepare_line(&line, &jumps).map_err(refuse)?;
    let prepared = prepared.profile();
    let same_forwards = line.forwards.is_empty()
        || format_forwards(&line.forwards) == format_forwards(&profile.tunnels);
    let same_key = line.key_file.is_none()
        || key_file(&profile.identity) == line.key_file.as_deref();
    if prepared.transport == profile.transport && same_forwards && same_key {
        return Ok(None);
    }
    let forwards = if same_forwards {
        profile.tunnels.clone()
    } else {
        line.forwards
    };
    let mut next = next_entry(profile, prepared, &profile.display_name, forwards)
        .map_err(|error| refuse(ConnectError::Saving(error.diagnostic())))?;
    if line.key_file.is_none() {
        next.identity = profile.identity.clone();
    }
    checked(next, Some(profile), server.name.clone())
}

fn add(
    source: ImportSource,
    servers: &Servers,
    id: String,
    machine: Machine,
    wishes: &Wishes,
    names: &mut Names,
) -> Step {
    let called = machine
        .name
        .clone()
        .unwrap_or(machine.fallback_name.clone());
    let refuse = |error| (called.clone(), error);
    let mut line = machine.line;
    line.user = line
        .user
        .or_else(|| wishes.user.clone())
        .or(machine.usual_user);
    line.key_file = line.key_file.or_else(|| wishes.key_file.clone());
    let jumps = if line.jumps.is_empty() {
        wishes.jumps.clone()
    } else {
        route(servers, std::mem::take(&mut line.jumps)).map_err(refuse)?
    };
    settle_line(&mut line).map_err(refuse)?;
    let prepared = prepare_line(&line, &jumps).map_err(refuse)?;
    let prepared = prepared.profile();
    let same_place = |profile: &ConnectionProfileV1| {
        profile.transport == prepared.transport
            && (line.forwards.is_empty()
                || format_forwards(&line.forwards) == format_forwards(&profile.tunnels))
    };
    let name = match (source, &machine.name) {
        // A name in a list is the person's own choice, so it is kept or refused.
        (ImportSource::List, Some(name)) => {
            super::check_name(name).map_err(refuse)?;
            if let NameMatch::Exact(server) = find(&servers.list, name) {
                if servers.profile(server).is_ok_and(same_place) {
                    return Ok(None);
                }
                return Err(refuse(ConnectError::NameTaken {
                    name: server.name.clone(),
                    address: server.address.clone(),
                }));
            }
            names.take(name);
            name.clone()
        }
        _ => {
            if servers.library.profiles.profiles.iter().any(same_place) {
                return Ok(None);
            }
            let wanted = [machine.name.as_deref(), Some(&machine.fallback_name)]
                .into_iter()
                .flatten()
                .map(str::trim)
                .find(|name| super::check_name(name).is_ok() && shown(name) == *name)
                .ok_or_else(|| refuse(ConnectError::NameNotAllowed))?;
            let wanted = if machine.name.is_none() {
                suggested_name(wanted, |_| true).unwrap_or(wanted)
            } else {
                wanted
            };
            names.free(wanted)
        }
    };
    let mut profile = new_entry(id, prepared, &name, line.forwards);
    profile.tags = distinct(machine.tags.iter().chain(&wishes.tags));
    checked(profile, None, name)
}

/// The list line names its own key file, which starts in the current folder.
fn settle_line(line: &mut SshLine) -> Result<(), ConnectError> {
    if let Some(path) = &mut line.key_file {
        let folder = std::env::current_dir().unwrap_or_default();
        *path = settle_key_file(path, KeyFolder::Current(&folder)).map_err(typed)?;
    }
    Ok(())
}

fn checked(
    profile: ConnectionProfileV1,
    original: Option<&ConnectionProfileV1>,
    name: String,
) -> Step {
    if validate_profile(&profile).is_err() {
        return Err((name, ConnectError::NameNotAllowed));
    }
    Ok(Some(Planned {
        name,
        address: profile.public_target.clone(),
        before: original.map(|original| original.public_target.clone()),
        put: ProfilePut {
            expected_entity_revision: original.map(|original| original.revision),
            profile,
        },
    }))
}

fn distinct<'a>(tags: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut seen = HashSet::new();
    tags.filter(|tag| seen.insert(tag.to_lowercase()))
        .cloned()
        .collect()
}

/// Names in use, and how far each was counted up.
struct Names {
    taken: HashSet<String>,
    counted: HashMap<String, usize>,
}

impl Names {
    fn of(servers: &[SavedServer]) -> Self {
        Self {
            taken: servers
                .iter()
                .map(|server| server.name.to_lowercase())
                .collect(),
            counted: HashMap::new(),
        }
    }

    fn take(&mut self, name: &str) -> bool {
        self.taken.insert(name.to_lowercase())
    }

    /// The name, or the name with the first free number: machines of one group
    /// often share a name.
    fn free(&mut self, name: &str) -> String {
        if self.take(name) {
            return name.to_owned();
        }
        let mut number = self.counted.get(&name.to_lowercase()).copied().unwrap_or(1);
        loop {
            number += 1;
            let numbered = format!("{name}-{number}");
            if self.take(&numbered) {
                self.counted.insert(name.to_lowercase(), number);
                return numbered;
            }
        }
    }
}

/// Show what would be saved and let the person agree, or keep only a part.
fn confirm(
    plan: Plan,
    yes: bool,
    console: &mut Console<'_>,
) -> Result<Vec<Planned>, Box<dyn Error>> {
    let mut planned = plan.planned;
    if plan.unchanged > 0 {
        console.note(format_args!(
            "{} saved already.",
            capital(&are(plan.unchanged, "server"))
        ))?;
    }
    loop {
        show(&planned, console)?;
        if yes {
            return Ok(planned);
        }
        if console.answers.is_none() {
            return Err(ImportError::ConfirmationNeeded(planned.len()).into());
        }
        let answer = console
            .ask(format_args!(
                "Save {}? (y, n, or part of a name to keep only those)",
                counted(planned.len(), "server")
            ))?
            .unwrap_or_default()
            .to_lowercase();
        match answer.as_str() {
            "y" | "yes" => return Ok(planned),
            "" | "n" | "no" => return Ok(Vec::new()),
            part => {
                let fits = |one: &Planned| one.name.to_lowercase().contains(part);
                if planned.iter().any(fits) {
                    planned.retain(fits);
                } else {
                    console.note("No server here has that in its name.")?;
                }
            }
        }
    }
}

fn show(planned: &[Planned], console: &mut Console<'_>) -> io::Result<()> {
    let rows = &planned[..planned.len().min(MAX_SHOWN)];
    let width = rows
        .iter()
        .map(|one| one.name.width())
        .max()
        .unwrap_or_default()
        .min(40);
    for one in rows {
        let pad = " ".repeat(width.saturating_sub(one.name.width()));
        match &one.before {
            Some(before) if *before != one.address => console.note(format_args!(
                "  {}{pad}  {}  was {before}",
                one.name, one.address
            ))?,
            Some(_) => console.note(format_args!(
                "  {}{pad}  {}  another jump host or key",
                one.name, one.address
            ))?,
            None => {
                console.note(format_args!("  {}{pad}  {}  new", one.name, one.address))?
            }
        }
    }
    if planned.len() > rows.len() {
        console.note(format_args!("  and {} more", planned.len() - rows.len()))?;
    }
    Ok(())
}

/// Save them all in one write, or none.
fn store(
    root: &Path,
    library: &ConnectionLibraryDocument,
    planned: Vec<Planned>,
) -> Result<(), ConnectError> {
    fs::create_dir_all(root).map_err(|_| ConnectError::Library(LibraryErrorCode::Io))?;
    let store = open_library(root)?;
    let preview = preview_library_edit(
        library,
        LibraryEdit::PutProfiles {
            profiles: planned.into_iter().map(|one| one.put).collect(),
        },
    )?;
    let mut attempt = 0;
    loop {
        match store.commit_edit(&preview) {
            Ok(_) => return Ok(()),
            // Another writer holds the file for a moment. If it changed what was
            // reviewed here, the next attempt says so instead of overwriting it.
            Err(error)
                if error.code() == LibraryErrorCode::Busy
                    && attempt + 1 < WRITE_ATTEMPTS =>
            {
                attempt += 1;
                thread::sleep(WRITE_PAUSE);
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// A name from outside, for a message: one short line of plain text.
fn shown(name: &str) -> String {
    const MAX_CHARS: usize = 80;
    name.chars()
        .filter(|character| !automexia_text::is_forbidden_in_shown_text(*character))
        .take(MAX_CHARS)
        .collect()
}

fn counted(count: usize, what: &str) -> String {
    if count == 1 {
        return format!("1 {what}");
    }
    let end = if what.ends_with('s') { "es" } else { "s" };
    format!("{count} {what}{end}")
}

fn are(count: usize, what: &str) -> String {
    format!(
        "{} {}",
        counted(count, what),
        if count == 1 { "is" } else { "are" }
    )
}

fn capital(text: &str) -> String {
    let mut characters = text.chars();
    characters
        .next()
        .map(|first| first.to_uppercase().chain(characters).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
