//! Named places for `amx cd`: a short name such as `desktop` resolves to the real
//! folder of this session. Resolution is a pure function over a snapshot taken
//! when the command runs. There is no startup work, history, cache, database or
//! persistent state, and the command never changes the directory itself: only the
//! shell can, so integrated shells run `amx cd --print` and `cd` to the answer.
//!
//! The person's own places come from the `[places]` table of `amx.toml`, which
//! only the person writes. They are read when the command runs, validated as data,
//! and win over a built-in name.
use super::{
    command_preferences,
    desktop_path::{valid_text, windows_directory_component},
    local_tools::ToolSession,
};
use crate::cli::CdCommand;
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// The most places one `amx.toml` may define.
const MAX_USER_PLACES: usize = 64;
/// The longest name of a place the person defines.
const MAX_USER_NAME_BYTES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Home,
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
    /// The Windows profile folder, offered only inside Windows-backed WSL.
    WindowsHome,
}

impl Place {
    const ALL: [Self; 8] = [
        Self::Home,
        Self::Desktop,
        Self::Documents,
        Self::Downloads,
        Self::Pictures,
        Self::Music,
        Self::Videos,
        Self::WindowsHome,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Desktop => "desktop",
            Self::Documents => "documents",
            Self::Downloads => "downloads",
            Self::Pictures => "pictures",
            Self::Music => "music",
            Self::Videos => "videos",
            Self::WindowsHome => "winhome",
        }
    }

    /// The folder a desktop conventionally creates in the home directory. It is
    /// consulted only when the platform does not name the folder itself, and only
    /// when it exists.
    const fn conventional_folder(self) -> Option<&'static str> {
        match self {
            Self::Desktop => Some("Desktop"),
            Self::Documents => Some("Documents"),
            Self::Downloads => Some("Downloads"),
            Self::Pictures => Some("Pictures"),
            Self::Music => Some("Music"),
            Self::Videos => Some("Videos"),
            Self::Home | Self::WindowsHome => None,
        }
    }

    const fn guest_only(self) -> bool {
        matches!(self, Self::WindowsHome)
    }
}

/// Short forms that are not a prefix of the name they stand for.
const ALIASES: [(&str, Place); 3] = [
    ("docs", Place::Documents),
    ("pics", Place::Pictures),
    ("dl", Place::Downloads),
];

struct Entry {
    place: Place,
    /// The folder as the shell that asked will see it.
    path: String,
    /// A path this process can test for existence. A WSL guest folder cannot be
    /// tested from Windows, so only the Windows folders it maps carry one.
    probe: Option<String>,
}

/// A place the person defined in `amx.toml`, as the asking shell sees it.
struct UserEntry {
    name: String,
    /// The folder as the shell that asked will see it. `None` when the definition
    /// has no spelling there: a Windows drive path in a Linux session, or `~`
    /// without a home directory.
    path: Option<String>,
    /// A path this process can test for existence, as for `Entry`.
    probe: Option<String>,
}

#[derive(Default)]
struct Snapshot {
    /// Whether the asking shell is a Windows-backed WSL guest.
    guest: bool,
    entries: Vec<Entry>,
    /// The person's own places, in name order. They replace a built-in of the same name.
    user: Vec<UserEntry>,
    /// `amx.toml` exists but could not be used, so no place of the person's is known.
    user_unavailable: bool,
}

/// One place, built in or the person's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Builtin(Place),
    User(usize),
}

/// Where a place points and which path this process may test.
struct Target<'a> {
    path: &'a str,
    probe: Option<&'a str>,
}

impl Snapshot {
    fn entry(&self, place: Place) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.place == place)
    }

    fn user_index(&self, name: &str) -> Option<usize> {
        self.user
            .iter()
            .position(|user| user.name.eq_ignore_ascii_case(name))
    }

    /// The built-in places this session offers and the person has not replaced.
    fn offered(&self) -> impl Iterator<Item = Place> + '_ {
        Place::ALL
            .into_iter()
            .filter(|place| self.guest || !place.guest_only())
            .filter(|place| self.user_index(place.name()).is_none())
    }

    /// Every name that can be typed: the person's own first, then the built-ins.
    fn names(&self) -> impl Iterator<Item = (&str, Choice)> + '_ {
        let own = self
            .user
            .iter()
            .enumerate()
            .map(|(index, user)| (user.name.as_str(), Choice::User(index)));
        let built_in = self
            .offered()
            .map(|place| (place.name(), Choice::Builtin(place)));
        own.chain(built_in)
    }

    fn name_of(&self, choice: Choice) -> &str {
        match choice {
            Choice::Builtin(place) => place.name(),
            Choice::User(index) => self.user.get(index).map_or("", |user| &user.name),
        }
    }

    fn target(&self, choice: Choice) -> Option<Target<'_>> {
        match choice {
            Choice::Builtin(place) => self.entry(place).map(|entry| Target {
                path: &entry.path,
                probe: entry.probe.as_deref(),
            }),
            Choice::User(index) => {
                let user = self.user.get(index)?;
                Some(Target {
                    path: user.path.as_deref()?,
                    probe: user.probe.as_deref(),
                })
            }
        }
    }

    /// An exact name, not case sensitive. The person's own place wins.
    fn exact(&self, name: &str) -> Option<Choice> {
        self.names()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, choice)| choice)
    }

    /// Add the person's places, or record that `amx.toml` could not be used.
    fn with_user_places(mut self, definitions: Option<Vec<Definition>>) -> Self {
        match definitions {
            None => self.user_unavailable = true,
            Some(definitions) => {
                let guest = self.guest;
                let home = self.entry(Place::Home).map(|entry| entry.path.clone());
                self.user = definitions
                    .into_iter()
                    .map(|definition| user_entry(definition, guest, home.as_deref()))
                    .collect();
            }
        }
        self
    }
}

enum Lookup {
    Found(Choice),
    Ambiguous(Vec<Choice>),
    Unknown,
}

fn lookup(snapshot: &Snapshot, word: &str) -> Lookup {
    let word = word.to_ascii_lowercase();
    if let Some(choice) = snapshot.exact(&word) {
        return Lookup::Found(choice);
    }
    // A short form stands for the place of that name, which the person may have
    // replaced.
    if let Some(choice) = ALIASES
        .iter()
        .find(|(alias, _)| *alias == word)
        .and_then(|(_, place)| snapshot.exact(place.name()))
    {
        return Lookup::Found(choice);
    }
    let matches: Vec<Choice> = snapshot
        .names()
        .filter(|(name, _)| name.to_ascii_lowercase().starts_with(&word))
        .map(|(_, choice)| choice)
        .collect();
    match matches.as_slice() {
        [] => Lookup::Unknown,
        [choice] => Lookup::Found(*choice),
        _ => Lookup::Ambiguous(matches),
    }
}

fn invalid_input(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn invalid_place() -> io::Error {
    invalid_input(
        "name a place such as desktop, optionally followed by a subfolder, in at most 4096 UTF-8 bytes without control characters; run amx cd to list the places",
    )
}

/// Resolve `place[/subfolder...]` to the folder the asking shell should enter.
fn resolve(
    query: &str,
    snapshot: &Snapshot,
    is_dir: &dyn Fn(&str) -> bool,
) -> io::Result<String> {
    if !valid_text(query) || query.starts_with(['/', '\\']) {
        return Err(invalid_place());
    }
    let mut parts = query.split(['/', '\\']).filter(|part| !part.is_empty());
    let head = parts.next().ok_or_else(invalid_place)?;
    let tail: Vec<&str> = parts.filter(|part| *part != ".").collect();
    // A place-relative path stays below its place. Windows also rejects names it
    // would reinterpret as devices or streams.
    let windows_target = cfg!(windows) && !snapshot.guest;
    if tail.iter().any(|part| {
        *part == ".." || (windows_target && !windows_directory_component(part))
    }) {
        return Err(invalid_place());
    }
    let choice = match lookup(snapshot, head) {
        Lookup::Found(choice) => choice,
        Lookup::Ambiguous(candidates) => {
            let names: Vec<&str> = candidates
                .iter()
                .map(|choice| snapshot.name_of(*choice))
                .collect();
            return Err(invalid_input(format!(
                "that name fits {}; type more of it",
                names.join(", ")
            )));
        }
        Lookup::Unknown if snapshot.user_unavailable => {
            return Err(invalid_input(
                "unknown place, and your own places are not loaded because amx.toml could not be used; run amx cd to list the places",
            ))
        }
        Lookup::Unknown => {
            return Err(invalid_input(
                "unknown place; run amx cd to list the places",
            ))
        }
    };
    let place = snapshot.target(choice).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "this place has no folder on this system; run amx cd to list the places",
        )
    })?;
    let target = join(place.path, &tail, snapshot.guest).ok_or_else(invalid_place)?;
    if !valid_text(&target) {
        return Err(invalid_place());
    }
    // A guest subfolder cannot be tested from the Windows side; the shell's own
    // `cd` reports it. Every other target is checked here.
    let probe = if tail.is_empty() {
        place.probe
    } else if snapshot.guest {
        None
    } else {
        Some(target.as_str())
    };
    if probe.is_some_and(|probe| !is_dir(probe)) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "that folder does not exist",
        ));
    }
    Ok(target)
}

fn join(base: &str, tail: &[&str], guest: bool) -> Option<String> {
    if guest {
        let mut path = base.trim_end_matches('/').to_owned();
        for part in tail {
            path.push('/');
            path.push_str(part);
        }
        if path.is_empty() {
            path.push('/');
        }
        Some(path)
    } else {
        let mut path = PathBuf::from(base);
        path.extend(tail);
        path.to_str().map(str::to_owned)
    }
}

fn list(
    snapshot: &Snapshot,
    is_dir: &dyn Fn(&str) -> bool,
    out: &mut impl Write,
) -> io::Result<()> {
    let width = snapshot
        .names()
        .map(|(name, _)| name.len())
        .fold(10, usize::max);
    writeln!(
        out,
        "Places (not case sensitive; a unique prefix works; add /subfolder to go deeper):"
    )?;
    for place in snapshot.offered() {
        let description = describe(snapshot.target(Choice::Builtin(place)), is_dir);
        writeln!(out, "  {:<width$} {description}", place.name())?;
    }
    if !snapshot.user.is_empty() {
        writeln!(
            out,
            "Your places (from amx.toml, they replace a built-in name):"
        )?;
        for (index, user) in snapshot.user.iter().enumerate() {
            let description = describe(snapshot.target(Choice::User(index)), is_dir);
            writeln!(out, "  {:<width$} {description}", user.name)?;
        }
    }
    if snapshot.user_unavailable {
        writeln!(
            out,
            "Your own places are not loaded: amx.toml could not be used (see the places guide)."
        )?;
    }
    Ok(())
}

fn describe(target: Option<Target<'_>>, is_dir: &dyn Fn(&str) -> bool) -> String {
    match target {
        None => "(not available on this system)".to_owned(),
        Some(target) if target.probe.is_some_and(|probe| !is_dir(probe)) => {
            format!("{} (not found)", target.path)
        }
        Some(target) => target.path.to_owned(),
    }
}

fn run(
    command: &CdCommand,
    snapshot: &Snapshot,
    is_dir: &dyn Fn(&str) -> bool,
    out: &mut impl Write,
) -> io::Result<()> {
    match (command.place.as_deref(), command.print) {
        (None, false) => list(snapshot, is_dir, out),
        (None, true) => Err(invalid_input(
            "name a place to print, for example: amx cd --print desktop",
        )),
        (Some(query), true) => writeln!(out, "{}", resolve(query, snapshot, is_dir)?),
        (Some(_), false) => Err(invalid_input(
            "amx cd changes directory only from an integrated Automexia shell; here, use amx cd --print <place> to print the folder (in Command Prompt, use amxcd <place>)",
        )),
    }
}

pub fn execute(command: &CdCommand, session: &ToolSession) -> io::Result<()> {
    let snapshot = snapshot(session)?
        .with_user_places(load_definitions(&rio_backend::config::config_dir_path()));
    run(command, &snapshot, &host_is_dir, &mut io::stdout().lock())?;
    if let Some(notice) = notice(command, &snapshot) {
        let _ = writeln!(io::stderr().lock(), "{notice}");
    }
    Ok(())
}

/// Built-in places keep working when `amx.toml` is broken, but a name the person
/// replaced would silently mean something else, so a successful answer says so. The
/// listing already says it in its own text.
fn notice(command: &CdCommand, snapshot: &Snapshot) -> Option<&'static str> {
    (command.place.is_some() && snapshot.user_unavailable).then_some(
        "amx cd: your own places are not loaded because amx.toml could not be used; built-in places still work",
    )
}

fn host_is_dir(path: &str) -> bool {
    Path::new(path).is_dir()
}

/// The platform's own answer for a place on the machine running this process.
/// Windows asks its known-folder service, so a redirected or relocated folder is
/// honored; Linux reads the user-directories file, so localized names work.
fn host_folder(place: Place) -> Option<PathBuf> {
    let home = dirs::home_dir();
    let known = match place {
        Place::Home | Place::WindowsHome => return home,
        Place::Desktop => dirs::desktop_dir(),
        Place::Documents => dirs::document_dir(),
        Place::Downloads => dirs::download_dir(),
        Place::Pictures => dirs::picture_dir(),
        Place::Music => dirs::audio_dir(),
        Place::Videos => dirs::video_dir(),
    };
    known.or_else(|| {
        let folder = home?.join(place.conventional_folder()?);
        folder.is_dir().then_some(folder)
    })
}

fn host_path(place: Place) -> Option<String> {
    let path = host_folder(place)?.to_str()?.to_owned();
    valid_text(&path).then_some(path)
}

fn native_snapshot(host: &dyn Fn(Place) -> Option<String>) -> Snapshot {
    let entries = Place::ALL
        .into_iter()
        .filter(|place| !place.guest_only())
        .filter_map(|place| {
            let path = host(place)?;
            Some(Entry {
                place,
                probe: Some(path.clone()),
                path,
            })
        })
        .collect();
    Snapshot {
        guest: false,
        entries,
        ..Snapshot::default()
    }
}

/// A Windows-backed WSL guest: its home is its own, and the Windows folders are
/// reached through the drive mount.
fn guest_snapshot(home: &str, host: &dyn Fn(Place) -> Option<String>) -> Snapshot {
    let mut entries = Vec::new();
    if valid_text(home) {
        entries.push(Entry {
            place: Place::Home,
            path: home.to_owned(),
            probe: None,
        });
    }
    for place in Place::ALL.into_iter().filter(|place| *place != Place::Home) {
        let Some(windows) = host(place) else {
            continue;
        };
        let Some(path) = guest_path_from_windows(&windows) else {
            continue;
        };
        entries.push(Entry {
            place,
            path,
            probe: Some(windows),
        });
    }
    Snapshot {
        guest: true,
        entries,
        ..Snapshot::default()
    }
}

fn snapshot(session: &ToolSession) -> io::Result<Snapshot> {
    if !session.has_guest_hints() {
        return Ok(native_snapshot(&host_path));
    }
    if cfg!(not(windows)) {
        return Err(invalid_input(
            "guest hints apply only to the Windows-backed WSL command adapter",
        ));
    }
    Ok(guest_snapshot(session.guest_home()?, &host_path))
}

/// `C:\Users\Example\Desktop` becomes `/mnt/c/Users/Example/Desktop`. This uses
/// the default automount location, the same documented assumption as the Git
/// badge. A network or device path has no drive, so it has no guest spelling.
pub(crate) fn guest_path_from_windows(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    if !valid_text(path)
        || bytes.len() < 3
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || !matches!(bytes[2], b'\\' | b'/')
    {
        return None;
    }
    let mut guest = format!("/mnt/{}", bytes[0].to_ascii_lowercase() as char);
    for part in path[3..].split(['\\', '/']).filter(|part| !part.is_empty()) {
        if matches!(part, "." | "..") {
            return None;
        }
        guest.push('/');
        guest.push_str(part);
    }
    Some(guest)
}

/// A place from `amx.toml` that passed validation, before it is expanded for a session.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Definition {
    name: String,
    value: String,
}

/// The person's places from `amx.toml`. A missing file defines none. `None` means
/// the file exists but cannot be used, so the caller keeps the built-ins and says so.
fn load_definitions(root: &Path) -> Option<Vec<Definition>> {
    let preferences = command_preferences::load(root).ok()?;
    definitions(&preferences.places)
}

/// Validate the whole `[places]` table as data. One mistake makes the table unusable
/// instead of leaving a different set of places than the person wrote.
fn definitions(table: &BTreeMap<String, String>) -> Option<Vec<Definition>> {
    if table.len() > MAX_USER_PLACES {
        return None;
    }
    let mut found: Vec<Definition> = Vec::with_capacity(table.len());
    for (name, value) in table {
        // Names that differ only in case would be one place to the person typing.
        if !valid_name(name)
            || !valid_definition(value)
            || found
                .iter()
                .any(|known| known.name.eq_ignore_ascii_case(name))
        {
            return None;
        }
        found.push(Definition {
            name: name.clone(),
            value: value.clone(),
        });
    }
    found.sort_by_cached_key(|definition| definition.name.to_ascii_lowercase());
    Some(found)
}

/// Letters, digits, `-` and `_`, starting with a letter: a word that cannot look like
/// an option, a path or a drive.
fn valid_name(name: &str) -> bool {
    name.len() <= MAX_USER_NAME_BYTES
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// `~`, `~/folder`, or an absolute path of any platform; the asking session decides
/// which of them it can use. Variables are not expanded, a relative path is a
/// mistake rather than a place, and `..` is never followed.
fn valid_definition(value: &str) -> bool {
    if !valid_text(value) || value.split(['/', '\\']).any(|part| part == "..") {
        return false;
    }
    if let Some(rest) = value.strip_prefix('~') {
        return rest.is_empty() || rest.starts_with(['/', '\\']);
    }
    let bytes = value.as_bytes();
    value.starts_with(['/', '\\'])
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'))
}

fn user_entry(definition: Definition, guest: bool, home: Option<&str>) -> UserEntry {
    let (path, probe) = expand(&definition.value, guest, home).unzip();
    UserEntry {
        name: definition.name,
        path,
        probe: probe.flatten(),
    }
}

/// The folder names of a definition, without empty or `.` parts.
fn tail_parts(text: &str) -> Vec<&str> {
    text.split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect()
}

/// A validated definition as the asking shell will see it, with the path this process
/// can test. `None` when it has no spelling in this session. A leading `~` is the
/// home of the asking shell, so one file means the Windows home in Windows and the
/// distribution's home in a Windows-backed WSL guest.
fn expand(
    value: &str,
    guest: bool,
    home: Option<&str>,
) -> Option<(String, Option<String>)> {
    if let Some(rest) = value.strip_prefix('~') {
        if !(rest.is_empty() || rest.starts_with(['/', '\\'])) {
            return None;
        }
        let path = join(home?, &tail_parts(rest), guest)?;
        let probe = (!guest).then(|| path.clone());
        return valid_text(&path).then_some((path, probe));
    }
    if guest {
        if value.starts_with('/') {
            let path = join("", &tail_parts(value), true)?;
            return valid_text(&path).then_some((path, None));
        }
        // A Windows folder is reached through the drive mount and tested from
        // the Windows side, as for the built-in Windows folders.
        let path = guest_path_from_windows(value)?;
        return Some((path, Some(value.to_owned())));
    }
    Path::new(value)
        .is_absolute()
        .then(|| (value.to_owned(), Some(value.to_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn entry(place: Place, path: &str) -> Entry {
        Entry {
            place,
            path: path.to_owned(),
            probe: Some(path.to_owned()),
        }
    }

    fn native(entries: &[(Place, &str)]) -> Snapshot {
        Snapshot {
            guest: false,
            entries: entries.iter().map(|(p, path)| entry(*p, path)).collect(),
            ..Snapshot::default()
        }
    }

    fn all_present(_: &str) -> bool {
        true
    }

    fn fixture() -> Snapshot {
        native(&[
            (Place::Home, "/fixture/home"),
            (Place::Desktop, "/fixture/home/Desktop"),
            (Place::Documents, "/fixture/home/Documents"),
            (Place::Downloads, "/fixture/home/Downloads"),
            (Place::Music, "/fixture/home/Music"),
        ])
    }

    fn joined(base: &str, part: &str) -> String {
        Path::new(base).join(part).to_str().unwrap().to_owned()
    }

    #[test]
    fn names_are_exact_case_insensitive_or_a_unique_prefix() {
        let snapshot = fixture();
        for (word, place) in [
            ("home", Place::Home),
            ("HOME", Place::Home),
            ("Desktop", Place::Desktop),
            ("desk", Place::Desktop),
            ("h", Place::Home),
            ("mus", Place::Music),
            ("docs", Place::Documents),
            ("doc", Place::Documents),
            ("dl", Place::Downloads),
            ("pics", Place::Pictures),
        ] {
            assert!(
                matches!(lookup(&snapshot, word), Lookup::Found(found) if found == Choice::Builtin(place)),
                "{word}"
            );
        }
        assert!(
            matches!(lookup(&snapshot, "d"), Lookup::Ambiguous(found) if found.len() == 3)
        );
        assert!(matches!(lookup(&snapshot, "do"), Lookup::Ambiguous(_)));
        assert!(matches!(lookup(&snapshot, "nowhere"), Lookup::Unknown));
        assert!(matches!(lookup(&snapshot, "homes"), Lookup::Unknown));
    }

    #[test]
    fn the_windows_profile_is_a_place_only_inside_wsl() {
        assert!(matches!(lookup(&fixture(), "winhome"), Lookup::Unknown));
        assert!(matches!(lookup(&fixture(), "w"), Lookup::Unknown));
        let guest = Snapshot {
            guest: true,
            ..Snapshot::default()
        };
        assert!(matches!(
            lookup(&guest, "w"),
            Lookup::Found(Choice::Builtin(Place::WindowsHome))
        ));
    }

    #[test]
    fn a_place_and_its_subfolders_resolve_without_following_dots() {
        let snapshot = fixture();
        assert_eq!(
            resolve("desktop", &snapshot, &all_present).unwrap(),
            "/fixture/home/Desktop"
        );
        let projects = joined("/fixture/home/Desktop", "projects");
        for query in [
            "desktop/projects",
            "DESK/projects/",
            "desktop\\projects",
            "desktop/./projects",
        ] {
            assert_eq!(
                resolve(query, &snapshot, &all_present).unwrap(),
                projects,
                "{query}"
            );
        }
        for query in ["desktop/..", "desktop/../x", "home/a/../../b"] {
            assert_eq!(
                resolve(query, &snapshot, &all_present).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{query}"
            );
        }
    }

    #[test]
    fn hostile_empty_absolute_and_oversized_queries_are_rejected_without_echo() {
        let snapshot = fixture();
        let long = "d".repeat(4097);
        for query in [
            "",
            "/",
            "/etc",
            "\\windows",
            "desktop\n",
            "desk\u{1b}top",
            "desktop/\u{202e}evil",
            "desktop/\u{7}",
            long.as_str(),
        ] {
            let error = resolve(query, &snapshot, &all_present).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{query:?}");
            assert!(
                !error.to_string().contains(query) || query.is_empty(),
                "{query:?}"
            );
        }
    }

    #[test]
    fn unknown_ambiguous_and_missing_places_name_only_fixed_text() {
        let snapshot = fixture();
        let unknown = resolve("nowhere", &snapshot, &all_present).unwrap_err();
        assert_eq!(unknown.kind(), io::ErrorKind::InvalidInput);
        assert!(!unknown.to_string().contains("nowhere"));
        let ambiguous = resolve("d", &snapshot, &all_present).unwrap_err();
        let message = ambiguous.to_string();
        assert!(message.contains("desktop") && message.contains("documents"));
        // Pictures is a real place name, but this system has no such folder.
        let missing = resolve("pictures", &snapshot, &all_present).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn native_targets_must_exist_before_they_are_printed() {
        let snapshot = fixture();
        let only_home = |path: &str| path == "/fixture/home";
        assert_eq!(
            resolve("home", &snapshot, &only_home).unwrap(),
            "/fixture/home"
        );
        for query in ["desktop", "home/missing"] {
            let error = resolve(query, &snapshot, &only_home).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::NotFound, "{query}");
            assert!(!error.to_string().contains("fixture"));
        }
    }

    #[test]
    fn listing_shows_each_offered_place_and_marks_missing_folders() {
        let snapshot = fixture();
        let mut out = Vec::new();
        list(
            &snapshot,
            &|path: &str| path != "/fixture/home/Music",
            &mut out,
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("  home       /fixture/home\n"));
        assert!(text.contains("  music      /fixture/home/Music (not found)\n"));
        assert!(text.contains("  pictures   (not available on this system)\n"));
        assert!(!text.contains("winhome"));
    }

    #[test]
    fn windows_paths_map_to_the_drive_mount_and_only_drive_paths_do() {
        for (windows, guest) in [
            (r"C:\Users\Example\Desktop", "/mnt/c/Users/Example/Desktop"),
            (r"D:\Work Files\a & b", "/mnt/d/Work Files/a & b"),
            ("E:/mixed/slashes", "/mnt/e/mixed/slashes"),
            (r"C:\", "/mnt/c"),
            (r"c:\lower", "/mnt/c/lower"),
        ] {
            assert_eq!(
                guest_path_from_windows(windows).as_deref(),
                Some(guest),
                "{windows}"
            );
        }
        for windows in [
            r"\\server\share\Desktop",
            r"\\?\C:\Users\Example",
            "C:relative",
            "C:",
            r"C:\a\..\b",
            "Users/Example",
            "C:\\bad\u{7}name",
            "",
        ] {
            assert_eq!(guest_path_from_windows(windows), None, "{windows:?}");
        }
    }

    fn guest_fixture() -> Snapshot {
        let host = |place: Place| match place {
            Place::Desktop => Some(r"C:\Users\Example\OneDrive\Desktop".to_owned()),
            Place::Documents => Some(r"\\server\share\Documents".to_owned()),
            Place::WindowsHome => Some(r"C:\Users\Example".to_owned()),
            _ => None,
        };
        guest_snapshot("/home/example", &host)
    }

    #[test]
    fn a_wsl_guest_keeps_its_home_and_reaches_windows_folders_by_the_drive_mount() {
        let snapshot = guest_fixture();
        let present = |path: &str| path.starts_with(r"C:\Users\Example");
        assert_eq!(
            resolve("home", &snapshot, &present).unwrap(),
            "/home/example"
        );
        assert_eq!(
            resolve("desktop", &snapshot, &present).unwrap(),
            "/mnt/c/Users/Example/OneDrive/Desktop"
        );
        assert_eq!(
            resolve("winhome", &snapshot, &present).unwrap(),
            "/mnt/c/Users/Example"
        );
        // Subfolders are joined with POSIX separators and left to the guest's cd.
        let nowhere = |_: &str| false;
        assert_eq!(
            resolve("home/projects", &snapshot, &nowhere).unwrap(),
            "/home/example/projects"
        );
        assert_eq!(
            resolve("desktop\\a b/c", &snapshot, &|_| true).unwrap(),
            "/mnt/c/Users/Example/OneDrive/Desktop/a b/c"
        );
        // A folder on a network share has no drive, so it is not offered.
        assert_eq!(
            resolve("documents", &snapshot, &present)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        // A Windows folder that is gone is reported before the guest tries it.
        assert_eq!(
            resolve("desktop", &snapshot, &nowhere).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn the_guest_root_and_trailing_separators_stay_valid() {
        let snapshot = guest_snapshot("/", &|_| None);
        assert_eq!(resolve("home", &snapshot, &all_present).unwrap(), "/");
        assert_eq!(
            resolve("home/etc", &snapshot, &all_present).unwrap(),
            "/etc"
        );
        let snapshot = guest_snapshot("/home/example/", &|_| None);
        assert_eq!(
            resolve("home", &snapshot, &all_present).unwrap(),
            "/home/example"
        );
    }

    #[test]
    fn the_command_prints_lists_or_explains_and_never_echoes_input() {
        let snapshot = fixture();
        let command = |place: Option<&str>, print| CdCommand {
            place: place.map(str::to_owned),
            print,
        };
        let mut out = Vec::new();
        run(
            &command(Some("home"), true),
            &snapshot,
            &all_present,
            &mut out,
        )
        .unwrap();
        assert_eq!(out, b"/fixture/home\n");
        out.clear();
        run(&command(None, false), &snapshot, &all_present, &mut out).unwrap();
        assert!(String::from_utf8(out.clone()).unwrap().contains("desktop"));
        out.clear();
        for (place, print) in [(None, true), (Some("private-fixture"), false)] {
            let error = run(&command(place, print), &snapshot, &all_present, &mut out)
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert!(!error.to_string().contains("private-fixture"));
        }
        assert!(out.is_empty());
        assert!(!format!("{:?}", command(Some("private-fixture"), true))
            .contains("private-fixture"));
    }

    #[test]
    fn the_cli_accepts_a_place_or_nothing_and_rejects_extras() {
        let parse = |args: &[&str]| {
            let mut all = vec!["automexia", "cd"];
            all.extend_from_slice(args);
            crate::cli::Cli::try_parse_from(all)
        };
        let command = |cli: crate::cli::Cli| match cli.command {
            Some(crate::cli::CliCommand::Cd(command)) => command,
            _ => panic!("wrong command"),
        };
        let listing = command(parse(&[]).unwrap());
        assert!(listing.place.is_none() && !listing.print);
        let printing = command(parse(&["--print", "desktop/a b"]).unwrap());
        assert_eq!(printing.place.as_deref(), Some("desktop/a b"));
        assert!(printing.print);
        assert!(parse(&["desktop", "extra"]).is_err());
        assert!(parse(&["--unknown"]).is_err());
    }

    #[test]
    fn the_real_platform_answers_for_home_and_only_valid_text() {
        let snapshot = native_snapshot(&host_path);
        assert!(!snapshot.guest);
        assert!(snapshot.entries.iter().all(|entry| {
            valid_text(&entry.path)
                && Path::new(&entry.path).is_absolute()
                && !entry.place.guest_only()
        }));
        if dirs::home_dir().is_some() {
            assert!(snapshot.entry(Place::Home).is_some());
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_rejects_subfolder_names_it_would_reinterpret() {
        let snapshot = fixture();
        for query in [
            "desktop/CON",
            "desktop/aux.txt",
            "desktop/a:b",
            "desktop/name.",
            "desktop/COM1",
        ] {
            assert_eq!(
                resolve(query, &snapshot, &all_present).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{query}"
            );
        }
    }

    fn table(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn defs(pairs: &[(&str, &str)]) -> Vec<Definition> {
        definitions(&table(pairs)).expect("valid definitions")
    }

    fn with_own(snapshot: Snapshot, pairs: &[(&str, &str)]) -> Snapshot {
        snapshot.with_user_places(Some(defs(pairs)))
    }

    fn joined_all(base: &str, parts: &[&str]) -> String {
        let mut path = PathBuf::from(base);
        path.extend(parts);
        path.to_str().unwrap().to_owned()
    }

    /// An absolute folder of the platform that runs the test.
    fn here(unix: &str, windows: &str) -> String {
        if cfg!(windows) { windows } else { unix }.to_owned()
    }

    #[test]
    fn own_place_definitions_are_validated_as_data() {
        for (name, value) in [
            ("work", "~/src/work"),
            ("Notes_2", "~"),
            ("data", "/srv/data"),
            ("b-c", r"C:\Users\Example\Notes"),
            ("drive", "D:/Notes"),
            ("share", r"\\server\share\team"),
            ("win", "~\\sub\\folder"),
        ] {
            assert!(
                definitions(&table(&[(name, value)])).is_some(),
                "{name} {value}"
            );
        }
        for (name, value) in [
            ("work", "relative/folder"),
            ("work", "./here"),
            ("work", "$HOME/src"),
            ("work", r"%USERPROFILE%\src"),
            ("work", "~user/src"),
            ("work", "~/a/../b"),
            ("work", "/a/../b"),
            ("work", r"C:\a\..\b"),
            ("work", "C:relative"),
            ("work", ""),
            ("work", "~/bad\nname"),
            ("work", "/bad\u{202e}name"),
            ("", "~"),
            ("1work", "~"),
            ("-work", "~"),
            ("wo rk", "~"),
            ("wo/rk", "~"),
            ("w\u{f6}rk", "~"),
        ] {
            assert!(
                definitions(&table(&[(name, value)])).is_none(),
                "{name:?} {value:?}"
            );
        }
    }

    #[test]
    fn own_place_definitions_are_bounded_unique_and_ordered() {
        let longest = "n".repeat(MAX_USER_NAME_BYTES);
        let too_long = format!("{longest}x");
        assert!(definitions(&table(&[(longest.as_str(), "~")])).is_some());
        assert!(definitions(&table(&[(too_long.as_str(), "~")])).is_none());
        let far = format!("/{}", "d".repeat(4096));
        assert!(definitions(&table(&[("far", far.as_str())])).is_none());
        // Names that differ only in case are one name to the person typing.
        assert!(definitions(&table(&[("Work", "~/a"), ("work", "~/b")])).is_none());
        let many = |count: usize| -> BTreeMap<String, String> {
            (0..count)
                .map(|index| (format!("p{index}"), "~".to_owned()))
                .collect()
        };
        assert!(definitions(&many(MAX_USER_PLACES)).is_some());
        assert!(definitions(&many(MAX_USER_PLACES + 1)).is_none());
        let names: Vec<String> = defs(&[("b", "~"), ("A", "~"), ("c", "~")])
            .into_iter()
            .map(|definition| definition.name)
            .collect();
        assert_eq!(names, ["A", "b", "c"]);
        assert!(definitions(&BTreeMap::new()).is_some_and(|found| found.is_empty()));
    }

    #[test]
    fn an_own_place_wins_over_a_built_in_name_and_its_short_form() {
        let snapshot = with_own(
            fixture(),
            &[
                ("desktop", "~/Projects"),
                ("documents", "~/Papers"),
                ("work", "~/src/work"),
            ],
        );
        let home = "/fixture/home";
        for (word, expected) in [
            ("desktop", joined_all(home, &["Projects"])),
            ("DESKTOP", joined_all(home, &["Projects"])),
            ("desk", joined_all(home, &["Projects"])),
            ("documents", joined_all(home, &["Papers"])),
            ("docs", joined_all(home, &["Papers"])),
            ("wo", joined_all(home, &["src", "work"])),
            ("work/api", joined_all(home, &["src", "work", "api"])),
            // A built-in the person did not replace is still there.
            ("downloads", "/fixture/home/Downloads".to_owned()),
            ("home", "/fixture/home".to_owned()),
        ] {
            assert_eq!(
                resolve(word, &snapshot, &all_present).unwrap(),
                expected,
                "{word}"
            );
        }
        // The replaced built-in is not offered a second time.
        assert!(snapshot
            .offered()
            .all(|place| place != Place::Desktop && place != Place::Documents));
        let error = resolve("d", &snapshot, &all_present).unwrap_err();
        let message = error.to_string();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        for name in ["desktop", "documents", "downloads"] {
            assert_eq!(message.matches(name).count(), 1, "{name}: {message}");
        }
    }

    #[test]
    fn own_places_expand_against_the_home_and_the_platform_of_a_native_session() {
        let absolute = here("/fixture/own/data", r"C:\fixture\own\data");
        let foreign = here(r"C:\fixture\other", "/fixture/other");
        let snapshot = with_own(
            fixture(),
            &[
                ("data", absolute.as_str()),
                ("foreign", foreign.as_str()),
                ("house", "~"),
                ("deep", "~/a/./b//c"),
                ("back", "~\\a\\b"),
            ],
        );
        let home = "/fixture/home";
        assert_eq!(resolve("data", &snapshot, &all_present).unwrap(), absolute);
        assert_eq!(
            resolve("data/sub", &snapshot, &all_present).unwrap(),
            joined_all(&absolute, &["sub"])
        );
        assert_eq!(resolve("house", &snapshot, &all_present).unwrap(), home);
        assert_eq!(
            resolve("deep", &snapshot, &all_present).unwrap(),
            joined_all(home, &["a", "b", "c"])
        );
        assert_eq!(
            resolve("back", &snapshot, &all_present).unwrap(),
            joined_all(home, &["a", "b"])
        );
        // A path of another platform has no spelling here, so it is not offered.
        let error = resolve("foreign", &snapshot, &all_present).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(!error.to_string().contains("other"));
        // The folder must exist before it is printed.
        for word in ["data", "data/sub", "deep"] {
            let error = resolve(word, &snapshot, &|_: &str| false).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::NotFound, "{word}");
        }
        // `~` needs a home directory.
        let homeless =
            with_own(native(&[]), &[("house", "~"), ("data", absolute.as_str())]);
        assert_eq!(
            resolve("house", &homeless, &all_present)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(resolve("data", &homeless, &all_present).unwrap(), absolute);
    }

    #[test]
    fn own_places_in_a_wsl_guest_use_guest_paths_and_the_drive_mount() {
        let host = |place: Place| match place {
            Place::Desktop => Some(r"C:\Users\Example\Desktop".to_owned()),
            _ => None,
        };
        let snapshot =
            guest_snapshot("/home/example", &host).with_user_places(Some(defs(&[
                ("src", "~/src"),
                ("srv", "/srv/data/"),
                ("root", "/"),
                ("notes", r"D:\Notes"),
                ("share", r"\\server\share\team"),
            ])));
        let windows_present = |path: &str| path == r"D:\Notes";
        let none_present = |_: &str| false;
        // `~` is the distribution's home, not the Windows profile.
        assert_eq!(
            resolve("src", &snapshot, &none_present).unwrap(),
            "/home/example/src"
        );
        assert_eq!(
            resolve("src/a b", &snapshot, &none_present).unwrap(),
            "/home/example/src/a b"
        );
        assert_eq!(
            resolve("srv", &snapshot, &none_present).unwrap(),
            "/srv/data"
        );
        assert_eq!(resolve("root", &snapshot, &none_present).unwrap(), "/");
        assert_eq!(
            resolve("root/etc", &snapshot, &none_present).unwrap(),
            "/etc"
        );
        // A Windows folder opens through the drive mount and is tested on Windows.
        assert_eq!(
            resolve("notes", &snapshot, &windows_present).unwrap(),
            "/mnt/d/Notes"
        );
        assert_eq!(
            resolve("notes", &snapshot, &none_present)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        // A network share has no drive, so it has no guest spelling.
        assert_eq!(
            resolve("share", &snapshot, &all_present)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        // The built-ins of the guest are untouched.
        assert_eq!(
            resolve("home", &snapshot, &none_present).unwrap(),
            "/home/example"
        );
    }

    #[test]
    fn listing_shows_own_places_and_what_they_replace() {
        let snapshot = with_own(
            fixture(),
            &[("desktop", "~/Projects"), ("a-much-longer-name", "~/x")],
        );
        let mut out = Vec::new();
        list(&snapshot, &|path: &str| !path.ends_with('x'), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let (built_in, own) = text.split_once("Your places").expect(&text);
        assert!(built_in.contains("  home "), "{text}");
        assert!(!built_in.contains("desktop"), "{text}");
        assert!(own.contains("desktop"), "{text}");
        assert!(own.contains("Projects"), "{text}");
        assert!(own.contains("a-much-longer-name"), "{text}");
        assert!(own.contains("(not found)"), "{text}");
        assert!(!text.contains("not loaded"), "{text}");
        // Names are padded to the longest, built-in or own.
        let width = "a-much-longer-name".len();
        assert!(
            built_in.contains(&format!("  {:<width$} /fixture/home\n", "home")),
            "{text}"
        );
    }

    #[test]
    fn an_unusable_file_keeps_the_built_ins_and_says_why_a_name_is_unknown() {
        let snapshot = fixture().with_user_places(None);
        assert!(snapshot.user_unavailable && snapshot.user.is_empty());
        assert_eq!(
            resolve("home", &snapshot, &all_present).unwrap(),
            "/fixture/home"
        );
        let error = resolve("private-fixture", &snapshot, &all_present).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("amx.toml"));
        assert!(!error.to_string().contains("private-fixture"));
        let mut out = Vec::new();
        list(&snapshot, &all_present, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("  home "));
        assert!(text.contains("Your own places are not loaded"));
        assert!(!text.contains("Your places"));
    }

    #[test]
    fn a_broken_file_is_reported_beside_a_successful_answer_only() {
        let broken = fixture().with_user_places(None);
        let command = |place: Option<&str>| CdCommand {
            place: place.map(str::to_owned),
            print: true,
        };
        assert!(notice(&command(Some("home")), &broken).is_some());
        assert!(notice(&command(Some("home")), &fixture()).is_none());
        // The listing carries the same words in its own output.
        assert!(notice(&command(None), &broken).is_none());
        assert!(notice(&command(Some("home")), &with_own(fixture(), &[])).is_none());
    }

    #[test]
    fn own_places_come_from_the_shared_amx_toml_and_a_missing_file_defines_none() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("amx.toml");
        assert_eq!(load_definitions(root.path()), Some(Vec::new()));
        for (text, count) in [
            ("version = 1\n", Some(0)),
            ("version = 1\neditor = 'disabled'\n", Some(0)),
            (
                "version = 1\neditor = 'disabled'\n[places]\nwork = '~/src/work'\nnotes = '~/n'\n",
                Some(2),
            ),
            ("version = 1\n[places]\nwork = 'relative'\n", None),
            ("version = 1\n[places]\nwork = '~'\nWORK = '~'\n", None),
            ("version = 2\n[places]\nwork = '~'\n", None),
            ("[places]\nwork = '~'\n", None),
            ("version = 1\n[places]\nwork = '~'\nextra = 1\n", None),
        ] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(
                load_definitions(root.path()).map(|found| found.len()),
                count,
                "{text:?}"
            );
        }
        std::fs::write(&file, "version = 1\n[places]\nwork = '~/src/work'\n").unwrap();
        assert_eq!(
            load_definitions(root.path()),
            Some(vec![Definition {
                name: "work".to_owned(),
                value: "~/src/work".to_owned(),
            }])
        );
    }

    #[test]
    fn the_command_prints_an_own_place_and_never_echoes_input() {
        let snapshot = with_own(fixture(), &[("work", "~/src/work")]);
        let command = |place: &str| CdCommand {
            place: Some(place.to_owned()),
            print: true,
        };
        let mut out = Vec::new();
        run(&command("work/api"), &snapshot, &all_present, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out.clone()).unwrap(),
            format!("{}\n", joined_all("/fixture/home", &["src", "work", "api"]))
        );
        out.clear();
        for query in ["work/../etc", "wor\u{1b}k", "private-fixture"] {
            let error =
                run(&command(query), &snapshot, &all_present, &mut out).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{query:?}");
            assert!(!error.to_string().contains("private-fixture"));
        }
        assert!(out.is_empty());
    }

    #[test]
    #[ignore = "explicit correctness-checked place resolution microbenchmark"]
    fn amx_cd_benchmark_checked_resolution() {
        let snapshot = fixture();
        let expected = joined("/fixture/home/Desktop", "projects");
        let mut timings = Vec::new();
        for _ in 0..100 {
            let start = std::time::Instant::now();
            for _ in 0..1000 {
                assert_eq!(
                    resolve("desk/projects", &snapshot, &all_present).unwrap(),
                    expected
                );
            }
            timings.push(start.elapsed().as_micros());
        }
        timings.sort_unstable();
        println!(
            "amx-cd 1000 checked resolutions: median={}us p95={}us; excludes process start, filesystem and WSL latency",
            timings[50], timings[95]
        );
    }
    #[test]
    #[ignore = "explicit correctness-checked own-place resolution microbenchmark"]
    fn amx_cd_benchmark_checked_resolution_with_own_places() {
        let pairs: Vec<(String, String)> = (0..MAX_USER_PLACES)
            .map(|index| (format!("place{index}"), format!("~/folder{index}")))
            .collect();
        let borrowed: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let snapshot = with_own(fixture(), &borrowed);
        let last = format!("place{}/sub", MAX_USER_PLACES - 1);
        let expected = joined_all(
            "/fixture/home",
            &[format!("folder{}", MAX_USER_PLACES - 1).as_str(), "sub"],
        );
        let mut timings = Vec::new();
        for _ in 0..100 {
            let start = std::time::Instant::now();
            for _ in 0..1000 {
                assert_eq!(resolve(&last, &snapshot, &all_present).unwrap(), expected);
            }
            timings.push(start.elapsed().as_micros());
        }
        timings.sort_unstable();
        println!(
            "amx-cd 1000 checked resolutions among {MAX_USER_PLACES} own places: median={}us p95={}us; excludes process start and the filesystem",
            timings[50], timings[95]
        );
        // The file read and validation that precede every explicit use.
        let root = tempfile::tempdir().unwrap();
        let mut text = String::from("version = 1\n[places]\n");
        for (name, value) in &pairs {
            text.push_str(&format!("{name} = '{value}'\n"));
        }
        std::fs::write(root.path().join("amx.toml"), &text).unwrap();
        let mut timings = Vec::new();
        for _ in 0..100 {
            let start = std::time::Instant::now();
            for _ in 0..100 {
                let loaded = load_definitions(root.path()).unwrap();
                assert_eq!(loaded.len(), MAX_USER_PLACES);
            }
            timings.push(start.elapsed().as_micros());
        }
        timings.sort_unstable();
        println!(
            "amx-cd 100 checked loads of a {MAX_USER_PLACES}-place amx.toml: median={}us p95={}us; warm file cache",
            timings[50], timings[95]
        );
    }
}
