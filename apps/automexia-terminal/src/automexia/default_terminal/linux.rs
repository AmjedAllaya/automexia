//! Automexia as the default terminal on Linux and BSD desktops (ADR 0134).
//!
//! There is no single setting. Automexia uses the one that belongs to the
//! running desktop (GNOME, Cinnamon, MATE, KDE Plasma or Xfce) and the
//! `xdg-terminals.list` of the freedesktop.org terminal specification. It
//! writes only the person's own settings, keeps what was there before, and
//! points the desktop at a small launcher that starts the earlier terminal if
//! Automexia has been removed.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{offer, Standing};
use crate::automexia::private_fs;

const ENTRY: &str = "automexia-terminal.desktop";
const XFCE_HELPER: &str = "automexia";
const RECORD: &str = "previous.json";
const MAX_RECORD: usize = 16 * 1024;
const MAX_FILE: u64 = 256 * 1024;

const FLATPAK: &str =
    "Automexia cannot change the default terminal from inside a Flatpak.";
const ROOT: &str =
    "Automexia does not change the default terminal of the root account. Run it \
     as your own user.";
const NOT_INSTALLED: &str = "Install Automexia first, then make it the default terminal.";
const NO_SETTING: &str =
    "Your desktop has no default terminal setting that Automexia can change. \
     Choose the terminal in your desktop's or window manager's own settings.";

/// What of this computer the choice depends on.
#[derive(Debug, Default)]
struct Environment {
    config_home: PathBuf,
    data_home: PathBuf,
    data_dirs: Vec<PathBuf>,
    /// `XDG_CURRENT_DESKTOP`, lowercased, most specific first.
    desktops: Vec<String>,
    search_path: Vec<PathBuf>,
    record_folder: PathBuf,
    flatpak: bool,
    root: bool,
}

impl Environment {
    fn current() -> io::Result<Self> {
        let home =
            dirs::home_dir().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let absolute = |name: &str, fallback: PathBuf| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or(fallback)
        };
        let list = |value: Option<OsString>, fallback: &str| {
            let value = value
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| fallback.into());
            std::env::split_paths(&value)
                .filter(|path| path.is_absolute())
                .collect::<Vec<_>>()
        };
        Ok(Self {
            config_home: absolute("XDG_CONFIG_HOME", home.join(".config")),
            data_home: absolute("XDG_DATA_HOME", home.join(".local/share")),
            data_dirs: list(
                std::env::var_os("XDG_DATA_DIRS"),
                "/usr/local/share:/usr/share",
            ),
            desktops: std::env::var("XDG_CURRENT_DESKTOP")
                .unwrap_or_default()
                .split(':')
                .filter(|name| !name.is_empty() && !name.contains('/'))
                .map(str::to_ascii_lowercase)
                .collect(),
            search_path: list(std::env::var_os("PATH"), "/usr/local/bin:/usr/bin:/bin"),
            record_folder: offer::folder()?,
            flatpak: Path::new("/.flatpak-info").exists(),
            // SAFETY: `geteuid` takes no arguments and cannot fail.
            root: unsafe { libc::geteuid() } == 0,
        })
    }

    fn find(&self, program: &str) -> Option<PathBuf> {
        self.search_path
            .iter()
            .map(|folder| folder.join(program))
            .find(|path| is_program(path))
    }

    fn launcher(&self) -> PathBuf {
        self.data_home.join("automexia/default-terminal")
    }

    /// Where an older `xdg-terminal-exec`, such as the one in Ubuntu 24.04,
    /// looks for the entries that a list names.
    fn older_list_entry(&self) -> PathBuf {
        self.data_home.join("xdg-terminals").join(ENTRY)
    }

    fn xfce_helper(&self) -> PathBuf {
        self.data_home
            .join(format!("xfce4/helpers/{XFCE_HELPER}.desktop"))
    }

    /// The installed Automexia, as its desktop entry names it. The first entry
    /// found hides the others, as desktops read them.
    fn installed(&self) -> Option<PathBuf> {
        let entry = std::iter::once(&self.data_home)
            .chain(&self.data_dirs)
            .map(|folder| folder.join("applications").join(ENTRY))
            .find(|path| path.is_file())?;
        let program = first_word(entry_value(&read(&entry).ok()??, "Exec")?)?;
        if program.contains('/') {
            let program = PathBuf::from(program);
            (program.is_absolute() && is_program(&program)).then_some(program)
        } else {
            self.find(&program)
        }
    }
}

fn is_program(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|data| data.is_file() && data.permissions().mode() & 0o111 != 0)
}

/// The value of a key in the `[Desktop Entry]` group.
fn entry_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut main = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            main = line == "[Desktop Entry]";
        } else if main {
            if let Some((name, value)) = line.split_once('=') {
                if name.trim_end() == key {
                    return Some(value.trim_start());
                }
            }
        }
    }
    None
}

/// The program of a command line, which may be quoted.
fn first_word(command: &str) -> Option<String> {
    split_words(command)?.into_iter().next()
}

/// Split a command line as GLib and desktop entries do, without running
/// anything: quotes group and a backslash keeps the next character.
fn split_words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = None::<String>;
    let mut characters = command.chars();
    while let Some(next) = characters.next() {
        match next {
            ' ' | '\t' | '\n' => words.extend(word.take()),
            '\\' => word.get_or_insert_default().push(characters.next()?),
            quote @ ('"' | '\'') => {
                let word = word.get_or_insert_default();
                loop {
                    match characters.next()? {
                        end if end == quote => break,
                        '\\' if quote == '"' => word.push(characters.next()?),
                        other => word.push(other),
                    }
                }
            }
            other => word.get_or_insert_default().push(other),
        }
    }
    words.extend(word);
    Some(words)
}

/// One argument of a POSIX shell, quoted so that nothing in it is read.
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// A path as a command line that desktops parse.
fn command_line(path: &Path) -> io::Result<String> {
    let text = path
        .to_str()
        .filter(|text| !text.contains(['\n', '\r', '\0']));
    let text = text.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Your home folder's name cannot be written to the desktop's settings.",
        )
    })?;
    let plain = text
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"_./+-".contains(&byte));
    Ok(if plain {
        text.to_owned()
    } else {
        // Desktops read `%` as the start of a field code.
        shell_quote(text).replace('%', "%%")
    })
}

/// Offer the launcher where an older `xdg-terminal-exec` looks. A newer one
/// reads the installed entry and never this one.
fn write_older_list_entry(env: &Environment) -> io::Result<()> {
    let launcher = env.launcher();
    // Only a path that needs nothing more than quotes around it.
    let Some(text) = launcher
        .to_str()
        .filter(|text| !text.contains(['"', '`', '$', '\\', '\n', '\r']))
    else {
        return Ok(());
    };
    let text = text.replace('%', "%%");
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Automexia Terminal\n\
         Exec=\"{text}\"\nCategories=System;TerminalEmulator;\n"
    );
    write(&env.older_list_entry(), &entry, None)
}

/// A string as GVariant text, which `gsettings` reads and prints.
fn variant(text: &str) -> String {
    format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"))
}

fn from_variant(text: &str) -> Option<String> {
    let text = text.trim();
    let quote = text.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let inner = text.strip_prefix(quote)?.strip_suffix(quote)?;
    let mut value = String::new();
    let mut characters = inner.chars();
    while let Some(next) = characters.next() {
        value.push(match next {
            '\\' => match characters.next()? {
                'n' => '\n',
                't' => '\t',
                other => other,
            },
            other => other,
        });
    }
    Some(value)
}

/// A bounded text file, or `None` when there is none.
fn read(path: &Path) -> io::Result<Option<String>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut text = String::new();
    file.take(MAX_FILE + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_FILE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is too large to change safely.", path.display()),
        ));
    }
    Ok(Some(text))
}

/// Replace a file whole. A link, such as one into a dotfiles folder, is kept
/// and its target is written.
fn write(path: &Path, text: &str, mode: Option<u32>) -> io::Result<()> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let folder = target
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    std::fs::create_dir_all(folder)?;
    let permissions = match mode {
        Some(mode) => std::fs::Permissions::from_mode(mode),
        None => std::fs::metadata(&target)
            .map(|data| data.permissions())
            .unwrap_or_else(|_| std::fs::Permissions::from_mode(0o644)),
    };
    let mut staged = tempfile::NamedTempFile::new_in(folder)?;
    staged.write_all(text.as_bytes())?;
    staged.as_file().set_permissions(permissions)?;
    staged.as_file().sync_all()?;
    staged.persist(&target).map_err(|error| error.error)?;
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Runs the desktop's own settings tools.
trait Tools {
    /// The tool's output, when it succeeded.
    fn run(&self, program: &Path, arguments: &[&str]) -> io::Result<String>;
}

struct Processes;

impl Tools for Processes {
    fn run(&self, program: &Path, arguments: &[&str]) -> io::Result<String> {
        let mut command = Command::new(program);
        command.args(arguments);
        let captured = crate::automexia::cli_process::capture(
            command,
            crate::automexia::cli_process::Limits {
                timeout: Duration::from_secs(5),
                stdout: 16 * 1024,
                stderr: 4 * 1024,
            },
            || false,
        )?;
        if !captured.status.success() {
            let detail = String::from_utf8_lossy(&captured.stderr);
            return Err(io::Error::other(format!(
                "{} failed: {}",
                program.display(),
                detail.lines().next().unwrap_or("no reason given")
            )));
        }
        String::from_utf8(captured.stdout)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))
    }
}

/// One place where a desktop keeps its choice of terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Setting {
    /// GNOME and its relatives keep the command in GSettings.
    GSettings { tool: PathBuf, schema: String },
    /// KDE Plasma keeps it in `kdeglobals`, written with `kwriteconfig`.
    Kde { write: PathBuf },
    /// Xfce keeps the name of a helper in `helpers.rc`.
    Xfce,
    /// The list that `xdg-terminal-exec` reads.
    List,
}

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Record {
    /// Per GSettings schema, its `exec` and `exec-arg` before, as GVariant text.
    gsettings: BTreeMap<String, (String, String)>,
    kde: Option<KdeBefore>,
    xfce: Option<XfceBefore>,
    /// Lists that Automexia added itself to, and whether it created them.
    lists: BTreeMap<PathBuf, bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct KdeBefore {
    application: Option<String>,
    service: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct XfceBefore {
    helper: Option<String>,
}

const KDE_APPLICATION: &str = "TerminalApplication";
const KDE_SERVICE: &str = "TerminalService";

/// The GSettings schema of the running desktop, if it keeps a terminal there.
fn schema_of(desktops: &[String]) -> Option<&'static str> {
    let any = |names: &[&str]| desktops.iter().any(|d| names.contains(&d.as_str()));
    if any(&["x-cinnamon", "cinnamon"]) {
        Some("org.cinnamon.desktop.default-applications.terminal")
    } else if any(&["mate"]) {
        Some("org.mate.applications-terminal")
    } else if any(&["gnome", "unity", "budgie"]) {
        Some("org.gnome.desktop.default-applications.terminal")
    } else {
        None
    }
}

/// The settings that the running desktop reads.
fn settings(env: &Environment, tools: &impl Tools) -> Vec<Setting> {
    let mut found = Vec::new();
    if let (Some(schema), Some(tool)) = (schema_of(&env.desktops), env.find("gsettings"))
    {
        if tools
            .run(&tool, &["writable", schema, "exec"])
            .is_ok_and(|answer| answer.trim() == "true")
        {
            found.push(Setting::GSettings {
                tool,
                schema: schema.into(),
            });
        }
    }
    if env.desktops.iter().any(|d| d == "kde") {
        if let Some(write) = env
            .find("kwriteconfig6")
            .or_else(|| env.find("kwriteconfig5"))
        {
            found.push(Setting::Kde { write });
        }
    }
    if env.desktops.iter().any(|d| d == "xfce") && xfce_command(env).is_ok() {
        found.push(Setting::Xfce);
    }
    if env.find("xdg-terminal-exec").is_some() {
        found.push(Setting::List);
    }
    found
}

/// The launcher as a command of an Xfce helper, whose format reserves some
/// characters.
fn xfce_command(env: &Environment) -> io::Result<String> {
    let launcher = env.launcher();
    let text = launcher
        .to_str()
        .filter(|text| !text.contains([';', '%', '\\', '\n', '\r']));
    match text {
        Some(text) => Ok(shell_quote(text)),
        None => Err(io::Error::from(io::ErrorKind::InvalidData)),
    }
}

fn kde_value(env: &Environment, key: &str) -> io::Result<Option<String>> {
    let text = read(&env.config_home.join("kdeglobals"))?.unwrap_or_default();
    let mut general = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            general = line == "[General]";
        } else if general {
            if let Some((name, value)) = line.split_once('=') {
                // `[$e]` and `[$i]` mark how KDE reads a value.
                let name = name.trim_end();
                let name = name.split_once("[$").map_or(name, |(name, _)| name);
                if name == key {
                    return Ok(Some(value.trim_start().to_owned()));
                }
            }
        }
    }
    Ok(None)
}

fn kde_write(
    write: &Path,
    tools: &impl Tools,
    key: &str,
    value: Option<&str>,
) -> io::Result<()> {
    let mut arguments = vec!["--file", "kdeglobals", "--group", "General", "--key", key];
    match value {
        Some(value) => arguments.extend(["--", value]),
        None => arguments.push("--delete"),
    }
    tools.run(write, &arguments).map(drop)
}

fn xfce_choice(env: &Environment) -> io::Result<Option<String>> {
    let text = read(&env.config_home.join("xfce4/helpers.rc"))?.unwrap_or_default();
    Ok(text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("TerminalEmulator="))
        .next_back()
        .map(|value| value.trim().to_owned()))
}

fn set_xfce_choice(env: &Environment, helper: Option<&str>) -> io::Result<()> {
    let path = env.config_home.join("xfce4/helpers.rc");
    let existing = read(&path)?;
    let mut lines: Vec<&str> = existing
        .as_deref()
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().starts_with("TerminalEmulator="))
        .collect();
    let chosen = helper.map(|helper| format!("TerminalEmulator={helper}"));
    if let Some(chosen) = &chosen {
        lines.push(chosen);
    }
    if existing.is_none() && lines.is_empty() {
        return Ok(());
    }
    let mut text = lines.join("\n");
    text.push('\n');
    write(&path, &text, None)
}

/// The entry that a line of a terminal list names, if it names one.
fn list_entry(line: &str) -> Option<&str> {
    let line = line.trim();
    if line.is_empty() || line.starts_with(['#', '/', '-', '+']) {
        return None;
    }
    line.split(':').next()
}

/// The lists that decide for this desktop, the most specific first.
fn lists(env: &Environment) -> Vec<PathBuf> {
    let mut lists: Vec<PathBuf> = env
        .desktops
        .iter()
        .map(|desktop| {
            env.config_home
                .join(format!("{desktop}-xdg-terminals.list"))
        })
        .filter(|path| path.exists())
        .collect();
    lists.push(env.config_home.join("xdg-terminals.list"));
    lists
}

fn first_listed(env: &Environment) -> io::Result<Option<String>> {
    for list in lists(env) {
        let text = read(&list)?.unwrap_or_default();
        if let Some(entry) = text.lines().find_map(list_entry) {
            return Ok(Some(entry.to_owned()));
        }
    }
    Ok(None)
}

/// Put Automexia first in a list, keeping every other line.
fn add_to_list(path: &Path) -> io::Result<()> {
    let text = read(path)?.unwrap_or_default();
    let mut lines = vec![ENTRY];
    lines.extend(text.lines().filter(|line| list_entry(line) != Some(ENTRY)));
    let mut text = lines.join("\n");
    text.push('\n');
    write(path, &text, None)
}

fn remove_from_list(path: &Path, created: bool) -> io::Result<bool> {
    let Some(text) = read(path)? else {
        return Ok(false);
    };
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| list_entry(line) != Some(ENTRY))
        .collect();
    if lines.len() == text.lines().count() {
        return Ok(false);
    }
    if created && lines.iter().all(|line| line.trim().is_empty()) {
        remove(path)?;
    } else {
        let mut text = lines.join("\n");
        text.push('\n');
        write(path, &text, None)?;
    }
    Ok(true)
}

impl Setting {
    fn read_gsettings(
        tool: &Path,
        tools: &impl Tools,
        schema: &str,
        key: &str,
    ) -> io::Result<String> {
        Ok(tools.run(tool, &["get", schema, key])?.trim().to_owned())
    }

    /// Whether this setting already starts Automexia.
    fn is_ours(&self, env: &Environment, tools: &impl Tools) -> io::Result<bool> {
        let launcher = command_line(&env.launcher())?;
        Ok(match self {
            Self::GSettings { tool, schema } => {
                from_variant(&Self::read_gsettings(tool, tools, schema, "exec")?)
                    .as_deref()
                    == Some(&launcher)
            }
            // Plasma opens a named service instead of the command, so one set
            // since is a later choice.
            Self::Kde { .. } => {
                kde_value(env, KDE_APPLICATION)?.as_deref() == Some(&launcher)
                    && kde_value(env, KDE_SERVICE)?.unwrap_or_default().is_empty()
            }
            Self::Xfce => {
                xfce_choice(env)?.as_deref() == Some(XFCE_HELPER)
                    && env.xfce_helper().is_file()
            }
            Self::List => first_listed(env)?.as_deref() == Some(ENTRY),
        })
    }

    /// Note what is there now, unless it is already Automexia's.
    fn remember(
        &self,
        env: &Environment,
        tools: &impl Tools,
        record: &mut Record,
    ) -> io::Result<()> {
        if !matches!(self, Self::List) && self.is_ours(env, tools)? {
            return Ok(());
        }
        match self {
            Self::GSettings { tool, schema } => {
                let exec = Self::read_gsettings(tool, tools, schema, "exec")?;
                let argument = Self::read_gsettings(tool, tools, schema, "exec-arg")?;
                record.gsettings.insert(schema.clone(), (exec, argument));
            }
            Self::Kde { .. } => {
                record.kde = Some(KdeBefore {
                    application: kde_value(env, KDE_APPLICATION)?,
                    service: kde_value(env, KDE_SERVICE)?,
                });
            }
            Self::Xfce => {
                record.xfce = Some(XfceBefore {
                    helper: xfce_choice(env)?,
                });
            }
            Self::List => {
                for list in lists(env) {
                    let created = !list.exists();
                    record.lists.entry(list).or_insert(created);
                }
            }
        }
        Ok(())
    }

    fn choose(&self, env: &Environment, tools: &impl Tools) -> io::Result<()> {
        let launcher = command_line(&env.launcher())?;
        match self {
            Self::GSettings { tool, schema } => {
                for (key, value) in [("exec-arg", "-e"), ("exec", &launcher)] {
                    tools.run(tool, &["set", schema, key, &variant(value)])?;
                }
            }
            Self::Kde { write } => {
                kde_write(write, tools, KDE_APPLICATION, Some(&launcher))?;
                // With a service named, Plasma would skip the launcher and its
                // fallback.
                kde_write(write, tools, KDE_SERVICE, None)?;
            }
            Self::Xfce => {
                let command = xfce_command(env)?;
                let helper = format!(
                    "[Desktop Entry]\nVersion=1.0\nType=X-XFCE-Helper\n\
                     Name=Automexia Terminal\nIcon=automexia-terminal\n\
                     StartupNotify=false\nX-XFCE-Category=TerminalEmulator\n\
                     X-XFCE-Commands={command};\n\
                     X-XFCE-CommandsWithParameter={command} -e %s;\n"
                );
                write(&env.xfce_helper(), &helper, None)?;
                set_xfce_choice(env, Some(XFCE_HELPER))?;
            }
            Self::List => {
                write_older_list_entry(env)?;
                for list in lists(env) {
                    add_to_list(&list)?;
                }
            }
        }
        Ok(())
    }

    /// Put the earlier choice back if this one is still Automexia's. Says
    /// whether anything was changed.
    fn restore(
        &self,
        env: &Environment,
        tools: &impl Tools,
        record: &Record,
    ) -> io::Result<bool> {
        let changes = match self {
            // These remove only what Automexia added.
            Self::Xfce | Self::List => true,
            // The launcher is about to go, so no setting may still name it.
            Self::Kde { .. } => {
                let launcher = command_line(&env.launcher())?;
                kde_value(env, KDE_APPLICATION)? == Some(launcher)
            }
            _ => self.is_ours(env, tools)?,
        };
        if !changes {
            return Ok(false);
        }
        self.put_back(env, tools, record)
    }

    /// Put back what the record says was there, whatever is there now.
    fn put_back(
        &self,
        env: &Environment,
        tools: &impl Tools,
        record: &Record,
    ) -> io::Result<bool> {
        match self {
            Self::GSettings { tool, schema } => {
                let before = record.gsettings.get(schema);
                for (key, before) in [
                    ("exec", before.map(|(exec, _)| exec)),
                    ("exec-arg", before.map(|(_, argument)| argument)),
                ] {
                    // Removing the person's value shows the system's again,
                    // which is what was there unless they had set their own.
                    tools.run(tool, &["reset", schema, key])?;
                    if let Some(before) = before {
                        if &Self::read_gsettings(tool, tools, schema, key)? != before {
                            tools.run(tool, &["set", schema, key, before])?;
                        }
                    }
                }
            }
            Self::Kde { write } => {
                let before = record.kde.clone().unwrap_or_default();
                kde_write(write, tools, KDE_APPLICATION, before.application.as_deref())?;
                // A terminal chosen since in Plasma's settings stays.
                if kde_value(env, KDE_SERVICE)?.unwrap_or_default().is_empty() {
                    kde_write(write, tools, KDE_SERVICE, before.service.as_deref())?;
                }
            }
            Self::Xfce => {
                let ours = xfce_choice(env)?.as_deref() == Some(XFCE_HELPER);
                if ours {
                    let before = record.xfce.clone().unwrap_or_default();
                    set_xfce_choice(env, before.helper.as_deref())?;
                }
                remove(&env.xfce_helper())?;
                return Ok(ours);
            }
            Self::List => {
                let mut changed = false;
                let mut all: BTreeMap<PathBuf, bool> =
                    lists(env).into_iter().map(|list| (list, false)).collect();
                all.extend(record.lists.clone());
                remove(&env.older_list_entry())?;
                for (list, created) in all {
                    changed |= remove_from_list(&list, created)?;
                }
                return Ok(changed);
            }
        }
        Ok(true)
    }
}

/// The settings to put back: those the desktop reads now and those that were
/// changed while another desktop ran.
fn settings_to_restore(
    env: &Environment,
    tools: &impl Tools,
    record: &Record,
) -> Vec<Setting> {
    let mut all = settings(env, tools);
    if let Some(tool) = env.find("gsettings") {
        for schema in record.gsettings.keys() {
            all.push(Setting::GSettings {
                tool: tool.clone(),
                schema: schema.clone(),
            });
        }
    }
    if record.kde.is_some() {
        if let Some(write) = env
            .find("kwriteconfig6")
            .or_else(|| env.find("kwriteconfig5"))
        {
            all.push(Setting::Kde { write });
        }
    }
    if record.xfce.is_some() {
        all.push(Setting::Xfce);
    }
    if !record.lists.is_empty() {
        all.push(Setting::List);
    }
    let mut once = Vec::with_capacity(all.len());
    for setting in all {
        if !once.contains(&setting) {
            once.push(setting);
        }
    }
    once
}

/// A script that starts Automexia, or the terminal used before if Automexia
/// has been removed.
fn launcher_script(
    program: &Path,
    record: &Record,
    launcher: &Path,
) -> io::Result<String> {
    let program = program
        .to_str()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
    // (words, the argument before a command)
    let mut candidates: Vec<(Vec<String>, Option<String>)> = Vec::new();
    for (exec, argument) in record.gsettings.values() {
        if let Some(words) = from_variant(exec).and_then(|text| split_words(&text)) {
            candidates.push((words, from_variant(argument).filter(|a| !a.is_empty())));
        }
    }
    if let Some(words) = record
        .kde
        .as_ref()
        .and_then(|before| before.application.as_deref())
        .and_then(split_words)
    {
        candidates.push((words, Some("-e".into())));
    }
    let common = [
        ("x-terminal-emulator", "-e"),
        ("ptyxis", "--"),
        ("gnome-terminal", "--"),
        ("konsole", "-e"),
        ("xfce4-terminal", "-x"),
        ("xterm", "-e"),
    ];
    // Most of Xfce's helpers are named after the program that they start.
    if let Some(helper) = record
        .xfce
        .as_ref()
        .and_then(|before| before.helper.as_deref())
    {
        let argument = common
            .iter()
            .find_map(|(name, argument)| (*name == helper).then_some(*argument))
            .unwrap_or("-e");
        candidates.push((vec![helper.into()], Some(argument.into())));
    }
    for (name, argument) in common {
        candidates.push((vec![name.into()], Some(argument.into())));
    }
    // The earlier terminal is often one of the common ones: list each once.
    let mut listed = BTreeSet::new();
    candidates.retain(|(words, _)| {
        words.first().is_some_and(|first| {
            !first.is_empty()
                && Path::new(first) != launcher
                && !first.ends_with("automexia")
        }) && listed.insert(words.clone())
    });

    let mut with_command = String::new();
    let mut alone = String::new();
    for (words, argument) in candidates {
        let first = shell_quote(&words[0]);
        let words: Vec<String> = words.iter().map(|word| shell_quote(word)).collect();
        let words = words.join(" ");
        let argument = argument
            .map(|argument| format!(" {}", shell_quote(&argument)))
            .unwrap_or_default();
        with_command.push_str(&format!(
            "    command -v {first} >/dev/null 2>&1 && exec {words}{argument} \"$@\"\n"
        ));
        alone.push_str(&format!(
            "    command -v {first} >/dev/null 2>&1 && exec {words} \"$@\"\n"
        ));
    }
    let program = shell_quote(program);
    Ok(format!(
        "#!/bin/sh\n\
         # Written by Automexia when it was made the default terminal. It starts\n\
         # Automexia, or the terminal used before if Automexia has been removed.\n\
         # \"Restore Previous Default Terminal\" in Automexia removes it.\n\
         if [ -x {program} ]; then\n    exec {program} \"$@\"\nfi\n\
         if [ \"${{1-}}\" = -e ]; then\n    shift\n{with_command}else\n{alone}fi\n\
         exit 127\n"
    ))
}

fn read_record(env: &Environment) -> io::Result<Record> {
    let bytes =
        private_fs::read_bounded_regular(&env.record_folder.join(RECORD), MAX_RECORD)
            .map_err(offer::refused)?;
    match bytes {
        None => Ok(Record::default()),
        Some(bytes) => Ok(serde_json::from_slice(&bytes)?),
    }
}

fn write_record(env: &Environment, record: &Record) -> io::Result<()> {
    let bytes = serde_json::to_vec(record)?;
    private_fs::atomic_write_private(
        &env.record_folder,
        &env.record_folder.join(RECORD),
        &bytes,
        MAX_RECORD,
        ".previous-",
    )
    .map_err(offer::refused)
}

fn standing_in(env: &Environment, tools: &impl Tools) -> io::Result<Standing> {
    if env.flatpak {
        return Ok(Standing::Unavailable(FLATPAK));
    }
    if env.root {
        return Ok(Standing::Unavailable(ROOT));
    }
    if env.installed().is_none() {
        return Ok(Standing::Unavailable(NOT_INSTALLED));
    }
    let settings = settings(env, tools);
    if settings.is_empty() {
        return Ok(Standing::Unavailable(NO_SETTING));
    }
    for setting in &settings {
        if !setting.is_ours(env, tools)? {
            return Ok(Standing::Other);
        }
    }
    Ok(Standing::Chosen)
}

fn enable_in(env: &Environment, tools: &impl Tools) -> io::Result<()> {
    let program = env
        .installed()
        .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, NOT_INSTALLED))?;
    let settings = settings(env, tools);
    if settings.is_empty() {
        return Err(io::Error::new(io::ErrorKind::Unsupported, NO_SETTING));
    }
    let mut record = read_record(env)?;
    for setting in &settings {
        setting.remember(env, tools, &mut record)?;
    }
    // Kept before anything changes, so that an interrupted change can still be
    // undone.
    write_record(env, &record)?;
    write(
        &env.launcher(),
        &launcher_script(&program, &record, &env.launcher())?,
        Some(0o755),
    )?;
    let mut changed = Vec::with_capacity(settings.len());
    for setting in &settings {
        if setting.is_ours(env, tools)? {
            continue;
        }
        // A setting that fails may be half written, so it is undone too.
        changed.push(setting);
        if let Err(error) = setting.choose(env, tools) {
            for done in changed {
                if let Err(undo) = done.put_back(env, tools, &record) {
                    tracing::warn!("could not undo a default terminal setting: {undo}");
                }
            }
            return Err(error);
        }
    }
    Ok(())
}

/// Returns whether any setting was Automexia's and has been put back.
fn disable_in(env: &Environment, tools: &impl Tools) -> io::Result<bool> {
    let record = read_record(env)?;
    let mut changed = false;
    for setting in settings_to_restore(env, tools, &record) {
        changed |= setting.restore(env, tools, &record)?;
    }
    remove(&env.launcher())?;
    remove(&env.xfce_helper())?;
    remove(&env.older_list_entry())?;
    remove(&env.record_folder.join(RECORD))?;
    Ok(changed)
}

pub(super) fn standing() -> io::Result<Standing> {
    standing_in(&Environment::current()?, &Processes)
}

pub(super) fn enable() -> io::Result<Option<&'static str>> {
    enable_in(&Environment::current()?, &Processes)?;
    Ok(None)
}

pub(super) fn disable() -> io::Result<Option<Option<&'static str>>> {
    Ok(disable_in(&Environment::current()?, &Processes)?.then_some(None))
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
