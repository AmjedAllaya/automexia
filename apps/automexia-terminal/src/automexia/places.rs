//! Named places for `amx cd`: a short name such as `desktop` resolves to the real
//! folder of this session. Resolution is a pure function over a snapshot taken
//! when the command runs. There is no startup work, history, cache, database or
//! persistent state, and the command never changes the directory itself: only the
//! shell can, so integrated shells run `amx cd --print` and `cd` to the answer.
use super::{
    desktop_path::{valid_text, windows_directory_component},
    local_tools::ToolSession,
};
use crate::cli::CdCommand;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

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

struct Snapshot {
    /// Whether the asking shell is a Windows-backed WSL guest.
    guest: bool,
    entries: Vec<Entry>,
}

impl Snapshot {
    fn entry(&self, place: Place) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.place == place)
    }

    fn offered(&self) -> impl Iterator<Item = Place> + '_ {
        Place::ALL
            .into_iter()
            .filter(|place| self.guest || !place.guest_only())
    }
}

enum Lookup {
    Found(Place),
    Ambiguous(Vec<Place>),
    Unknown,
}

fn lookup(snapshot: &Snapshot, word: &str) -> Lookup {
    let word = word.to_ascii_lowercase();
    let offered: Vec<Place> = snapshot.offered().collect();
    if let Some(place) = offered.iter().copied().find(|place| place.name() == word) {
        return Lookup::Found(place);
    }
    if let Some((_, place)) = ALIASES
        .iter()
        .find(|(alias, place)| *alias == word && offered.contains(place))
    {
        return Lookup::Found(*place);
    }
    let matches: Vec<Place> = offered
        .iter()
        .copied()
        .filter(|place| place.name().starts_with(&word))
        .collect();
    match matches.as_slice() {
        [] => Lookup::Unknown,
        [place] => Lookup::Found(*place),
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
    let place = match lookup(snapshot, head) {
        Lookup::Found(place) => place,
        Lookup::Ambiguous(candidates) => {
            let names: Vec<&str> = candidates.iter().map(|place| place.name()).collect();
            return Err(invalid_input(format!(
                "that name fits {}; type more of it",
                names.join(", ")
            )));
        }
        Lookup::Unknown => {
            return Err(invalid_input(
                "unknown place; run amx cd to list the places",
            ))
        }
    };
    let entry = snapshot.entry(place).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "this place has no folder on this system; run amx cd to list the places",
        )
    })?;
    let target = join(&entry.path, &tail, snapshot.guest).ok_or_else(invalid_place)?;
    if !valid_text(&target) {
        return Err(invalid_place());
    }
    // A guest subfolder cannot be tested from the Windows side; the shell's own
    // `cd` reports it. Every other target is checked here.
    let probe = if tail.is_empty() {
        entry.probe.as_deref()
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
    writeln!(
        out,
        "Places (not case sensitive; a unique prefix works; add /subfolder to go deeper):"
    )?;
    for place in snapshot.offered() {
        let description = match snapshot.entry(place) {
            None => "(not available on this system)".to_owned(),
            Some(entry) if entry.probe.as_deref().is_some_and(|probe| !is_dir(probe)) => {
                format!("{} (not found)", entry.path)
            }
            Some(entry) => entry.path.clone(),
        };
        writeln!(out, "  {:<10} {description}", place.name())?;
    }
    Ok(())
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
    let snapshot = snapshot(session)?;
    run(command, &snapshot, &host_is_dir, &mut io::stdout().lock())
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
fn guest_path_from_windows(path: &str) -> Option<String> {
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
                matches!(lookup(&snapshot, word), Lookup::Found(found) if found == place),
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
            entries: Vec::new(),
        };
        assert!(matches!(
            lookup(&guest, "w"),
            Lookup::Found(Place::WindowsHome)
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
}
