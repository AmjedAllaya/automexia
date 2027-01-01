use std::cell::RefCell;

use super::*;

/// GSettings and `kwriteconfig` as far as these tests use them: user values over
/// system defaults, and the real `kdeglobals` file.
#[derive(Default)]
struct Fake {
    defaults: BTreeMap<(String, String), String>,
    user: RefCell<BTreeMap<(String, String), String>>,
    config_home: PathBuf,
    /// A `set` of this key fails.
    failing: Option<&'static str>,
}

impl Fake {
    fn value(&self, schema: &str, key: &str) -> String {
        let at = (schema.to_owned(), key.to_owned());
        self.user
            .borrow()
            .get(&at)
            .or_else(|| self.defaults.get(&at))
            .cloned()
            .unwrap_or_else(|| "''".into())
    }
}

impl Tools for Fake {
    fn run(&self, program: &Path, arguments: &[&str]) -> io::Result<String> {
        let name = program.file_name().unwrap().to_str().unwrap();
        if name == "gsettings" {
            return Ok(match arguments {
                ["writable", schema, key] => {
                    let at = ((*schema).to_owned(), (*key).to_owned());
                    format!("{}\n", self.defaults.contains_key(&at))
                }
                ["get", schema, key] => format!("{}\n", self.value(schema, key)),
                ["set", schema, key, value] => {
                    if self.failing == Some(*key) {
                        return Err(io::Error::other("refused"));
                    }
                    assert!(from_variant(value).is_some(), "not GVariant: {value}");
                    self.user.borrow_mut().insert(
                        ((*schema).to_owned(), (*key).to_owned()),
                        (*value).to_owned(),
                    );
                    String::new()
                }
                ["reset", schema, key] => {
                    self.user
                        .borrow_mut()
                        .remove(&((*schema).to_owned(), (*key).to_owned()));
                    String::new()
                }
                other => panic!("unexpected gsettings {other:?}"),
            });
        }
        assert_eq!(name, "kwriteconfig6");
        let ["--file", "kdeglobals", "--group", "General", "--key", key, rest @ ..] =
            arguments
        else {
            panic!("unexpected kwriteconfig {arguments:?}");
        };
        if self.failing == Some(*key) {
            return Err(io::Error::other("refused"));
        }
        let path = self.config_home.join("kdeglobals");
        let text =
            std::fs::read_to_string(&path).unwrap_or_else(|_| "[General]\n".into());
        let mut lines: Vec<String> = text
            .lines()
            .filter(|line| !line.starts_with(&format!("{key}=")))
            .map(str::to_owned)
            .collect();
        if let ["--", value] = rest {
            let at = lines.iter().position(|line| line == "[General]").unwrap();
            lines.insert(at + 1, format!("{key}={value}"));
        } else {
            assert_eq!(rest, ["--delete"]);
        }
        std::fs::write(path, lines.join("\n") + "\n")?;
        Ok(String::new())
    }
}

const GNOME: &str = "org.gnome.desktop.default-applications.terminal";

struct Computer {
    root: tempfile::TempDir,
    env: Environment,
    tools: Fake,
}

impl Computer {
    fn new(desktop: &str, programs: &[&str]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("usr/bin");
        std::fs::create_dir_all(&bin).unwrap();
        for program in programs.iter().chain(&["automexia"]) {
            let path = bin.join(program);
            std::fs::write(&path, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        let share = root.path().join("usr/share");
        std::fs::create_dir_all(share.join("applications")).unwrap();
        std::fs::write(
            share.join("applications").join(ENTRY),
            "[Desktop Entry]\nType=Application\nExec=automexia\n\
             [Desktop Action NewWindow]\nExec=other\n",
        )
        .unwrap();
        let config_home = root.path().join("home/.config");
        std::fs::create_dir_all(&config_home).unwrap();
        let env = Environment {
            config_home: config_home.clone(),
            data_home: root.path().join("home/.local/share"),
            data_dirs: vec![share],
            desktops: desktop
                .split(':')
                .filter(|name| !name.is_empty())
                .map(str::to_ascii_lowercase)
                .collect(),
            search_path: vec![bin],
            record_folder: offer::folder_in(&root.path().join("automexia")).unwrap(),
            flatpak: false,
            root: false,
        };
        let mut defaults = BTreeMap::new();
        for (key, value) in [("exec", "'x-terminal-emulator'"), ("exec-arg", "'-e'")] {
            defaults.insert((GNOME.to_owned(), key.to_owned()), value.to_owned());
        }
        let tools = Fake {
            defaults,
            config_home,
            ..Fake::default()
        };
        Self { root, env, tools }
    }

    fn standing(&self) -> Standing {
        standing_in(&self.env, &self.tools).unwrap()
    }

    fn enable(&self) -> io::Result<()> {
        enable_in(&self.env, &self.tools)
    }

    fn disable(&self) -> bool {
        disable_in(&self.env, &self.tools).unwrap()
    }

    fn config(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.env.config_home.join(name)).ok()
    }

    fn put_config(&self, name: &str, text: &str) {
        let path = self.env.config_home.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn launcher(&self) -> String {
        command_line(&self.env.launcher()).unwrap()
    }
}

#[test]
fn gnome_is_switched_and_put_back() {
    let computer = Computer::new("ubuntu:GNOME", &["gsettings"]);
    assert_eq!(computer.standing(), Standing::Other);
    computer.enable().unwrap();
    assert_eq!(computer.standing(), Standing::Chosen);
    assert_eq!(
        computer.tools.value(GNOME, "exec"),
        variant(&computer.launcher())
    );
    assert_eq!(computer.tools.value(GNOME, "exec-arg"), "'-e'");
    assert!(is_program(&computer.env.launcher()));
    // Choosing twice keeps the first answer about what was there before.
    computer.enable().unwrap();

    assert!(computer.disable());
    assert_eq!(computer.standing(), Standing::Other);
    // The person had set nothing, so nothing of theirs is left behind.
    assert!(computer.tools.user.borrow().is_empty());
    assert!(!computer.env.launcher().exists());
    assert!(!computer.disable());
}

#[test]
fn a_terminal_the_person_had_set_comes_back() {
    let computer = Computer::new("GNOME", &["gsettings"]);
    for (key, value) in [("exec", "'kitty --single-instance'"), ("exec-arg", "''")] {
        computer
            .tools
            .user
            .borrow_mut()
            .insert((GNOME.into(), key.into()), value.into());
    }
    computer.enable().unwrap();
    assert!(computer.disable());
    assert_eq!(
        computer.tools.value(GNOME, "exec"),
        "'kitty --single-instance'"
    );
    assert_eq!(computer.tools.value(GNOME, "exec-arg"), "''");
}

#[test]
fn a_later_choice_of_the_person_is_left_alone() {
    let computer = Computer::new("GNOME", &["gsettings"]);
    computer.enable().unwrap();
    computer
        .tools
        .user
        .borrow_mut()
        .insert((GNOME.into(), "exec".into()), "'foot'".into());
    assert_eq!(computer.standing(), Standing::Other);
    assert!(!computer.disable());
    assert_eq!(computer.tools.value(GNOME, "exec"), "'foot'");
}

#[test]
fn a_half_made_change_is_undone() {
    let mut computer = Computer::new("GNOME", &["gsettings"]);
    computer.tools.failing = Some("exec");
    assert!(computer.enable().is_err());
    assert!(computer.tools.user.borrow().is_empty());
    assert_eq!(computer.standing(), Standing::Other);
}

#[test]
fn cinnamon_and_mate_use_their_own_settings() {
    for (desktop, schema) in [
        (
            "X-Cinnamon",
            "org.cinnamon.desktop.default-applications.terminal",
        ),
        ("MATE", "org.mate.applications-terminal"),
    ] {
        let mut computer = Computer::new(desktop, &["gsettings"]);
        for (key, value) in [("exec", "'x-terminal-emulator'"), ("exec-arg", "'-x'")] {
            computer
                .tools
                .defaults
                .insert((schema.into(), key.into()), value.into());
        }
        computer.enable().unwrap();
        assert_eq!(
            computer.tools.value(schema, "exec"),
            variant(&computer.launcher())
        );
        assert_eq!(computer.tools.value(GNOME, "exec"), "'x-terminal-emulator'");
        assert!(computer.disable());
        assert!(computer.tools.user.borrow().is_empty());
    }
}

#[test]
fn kde_keys_are_set_and_removed_again() {
    let computer = Computer::new("KDE", &["kwriteconfig6"]);
    computer.put_config("kdeglobals", "[General]\nColorScheme=BreezeDark\n");
    computer.enable().unwrap();
    assert_eq!(computer.standing(), Standing::Chosen);
    let set = computer.config("kdeglobals").unwrap();
    assert!(set.contains(&format!("TerminalApplication={}", computer.launcher())));
    // A named service would make Plasma skip the launcher.
    assert!(!set.contains("TerminalService"));
    assert!(computer.disable());
    assert_eq!(
        computer.config("kdeglobals").unwrap(),
        "[General]\nColorScheme=BreezeDark\n"
    );
}

#[test]
fn a_terminal_chosen_since_in_plasma_stays() {
    let computer = Computer::new("KDE", &["kwriteconfig6"]);
    computer.enable().unwrap();
    let set = computer.config("kdeglobals").unwrap();
    computer.put_config(
        "kdeglobals",
        &set.replace("[General]\n", "[General]\nTerminalService=kitty.desktop\n"),
    );
    assert_eq!(computer.standing(), Standing::Other);
    assert!(computer.disable());
    let restored = computer.config("kdeglobals").unwrap();
    assert!(restored.contains("TerminalService=kitty.desktop"));
    // The launcher is removed, so nothing may still name it.
    assert!(!restored.contains("TerminalApplication"));
}

#[test]
fn kde_keys_the_person_had_set_come_back() {
    let computer = Computer::new("KDE", &["kwriteconfig6"]);
    computer.put_config(
        "kdeglobals",
        "[General]\nTerminalService=org.kde.konsole.desktop\nTerminalApplication[$e]=konsole\n",
    );
    computer.enable().unwrap();
    // `kwriteconfig` replaces the marked key; the fake keeps both, so drop it.
    let set = computer
        .config("kdeglobals")
        .unwrap()
        .replace("TerminalApplication[$e]=konsole\n", "");
    computer.put_config("kdeglobals", &set);
    assert!(computer.disable());
    let restored = computer.config("kdeglobals").unwrap();
    assert!(restored.contains("TerminalApplication=konsole"));
    assert!(restored.contains("TerminalService=org.kde.konsole.desktop"));
}

#[test]
fn xfce_gets_a_helper_of_its_own() {
    let computer = Computer::new("XFCE", &[]);
    computer.put_config(
        "xfce4/helpers.rc",
        "WebBrowser=firefox\nTerminalEmulator=xterm\n",
    );
    assert_eq!(computer.standing(), Standing::Other);
    computer.enable().unwrap();
    assert_eq!(computer.standing(), Standing::Chosen);
    assert_eq!(
        computer.config("xfce4/helpers.rc").unwrap(),
        "WebBrowser=firefox\nTerminalEmulator=automexia\n"
    );
    let helper = std::fs::read_to_string(computer.env.xfce_helper()).unwrap();
    let command = shell_quote(computer.env.launcher().to_str().unwrap());
    assert!(helper.contains(&format!("X-XFCE-Commands={command};\n")));
    assert!(helper.contains(&format!("X-XFCE-CommandsWithParameter={command} -e %s;\n")));
    assert!(computer.disable());
    assert_eq!(
        computer.config("xfce4/helpers.rc").unwrap(),
        "WebBrowser=firefox\nTerminalEmulator=xterm\n"
    );
    assert!(!computer.env.xfce_helper().exists());
}

#[test]
fn the_terminal_list_is_kept_as_it_was() {
    let computer = Computer::new("Hyprland", &["xdg-terminal-exec"]);
    computer.put_config("xdg-terminals.list", "# mine\nfoot.desktop\n");
    assert_eq!(computer.standing(), Standing::Other);
    computer.enable().unwrap();
    assert_eq!(computer.standing(), Standing::Chosen);
    assert_eq!(
        computer.config("xdg-terminals.list").unwrap(),
        "automexia-terminal.desktop\n# mine\nfoot.desktop\n"
    );
    // An older xdg-terminal-exec looks for the listed entry here.
    let entry = std::fs::read_to_string(computer.env.older_list_entry()).unwrap();
    let launcher = computer.env.launcher();
    assert!(entry.contains(&format!("\nExec=\"{}\"\n", launcher.display())));
    assert!(computer.disable());
    assert!(!computer.env.older_list_entry().exists());
    assert_eq!(
        computer.config("xdg-terminals.list").unwrap(),
        "# mine\nfoot.desktop\n"
    );
}

#[test]
fn the_launcher_goes_back_to_the_xfce_terminal_first() {
    let computer = Computer::new("XFCE", &[]);
    computer.put_config("xfce4/helpers.rc", "TerminalEmulator=xfce4-terminal\n");
    computer.enable().unwrap();
    let script = std::fs::read_to_string(computer.env.launcher()).unwrap();
    let earlier = script.find("exec 'xfce4-terminal' '-x'").unwrap();
    assert!(earlier < script.find("exec 'x-terminal-emulator'").unwrap());
    assert_eq!(script.matches("exec 'xfce4-terminal'").count(), 2);
}

#[test]
fn a_list_that_automexia_made_goes_away() {
    let computer = Computer::new("sway", &["xdg-terminal-exec"]);
    computer.enable().unwrap();
    assert_eq!(
        computer.config("xdg-terminals.list").unwrap(),
        "automexia-terminal.desktop\n"
    );
    assert!(computer.disable());
    assert_eq!(computer.config("xdg-terminals.list"), None);
}

#[test]
fn the_desktop_list_decides_when_there_is_one() {
    let computer = Computer::new("ubuntu:GNOME", &["gsettings", "xdg-terminal-exec"]);
    computer.put_config(
        "ubuntu-xdg-terminals.list",
        "org.gnome.Ptyxis.desktop:new-window\n",
    );
    computer.enable().unwrap();
    assert!(computer
        .config("ubuntu-xdg-terminals.list")
        .unwrap()
        .starts_with("automexia-terminal.desktop\n"));
    assert_eq!(computer.standing(), Standing::Chosen);
    assert!(computer.disable());
    assert_eq!(
        computer.config("ubuntu-xdg-terminals.list").unwrap(),
        "org.gnome.Ptyxis.desktop:new-window\n"
    );
    assert_eq!(computer.config("xdg-terminals.list"), None);
    assert!(computer.tools.user.borrow().is_empty());
}

#[test]
fn a_linked_list_stays_a_link() {
    let computer = Computer::new("sway", &["xdg-terminal-exec"]);
    let dotfiles = computer.root.path().join("dotfiles-list");
    std::fs::write(&dotfiles, "foot.desktop\n").unwrap();
    let list = computer.env.config_home.join("xdg-terminals.list");
    std::os::unix::fs::symlink(&dotfiles, &list).unwrap();
    computer.enable().unwrap();
    assert!(std::fs::symlink_metadata(&list)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(std::fs::read_to_string(&dotfiles)
        .unwrap()
        .starts_with(ENTRY));
}

#[test]
fn says_why_it_cannot_be_changed() {
    let mut flatpak = Computer::new("GNOME", &["gsettings"]);
    flatpak.env.flatpak = true;
    assert_eq!(flatpak.standing(), Standing::Unavailable(FLATPAK));

    let mut root = Computer::new("GNOME", &["gsettings"]);
    root.env.root = true;
    assert_eq!(root.standing(), Standing::Unavailable(ROOT));

    // A build that was never installed, such as one in a source tree.
    let mut portable = Computer::new("GNOME", &["gsettings"]);
    portable.env.data_dirs.clear();
    assert_eq!(portable.standing(), Standing::Unavailable(NOT_INSTALLED));
    assert!(portable.enable().is_err());

    for desktop in ["sway", "", "KDE", "LXQt"] {
        let bare = Computer::new(desktop, &[]);
        assert_eq!(
            bare.standing(),
            Standing::Unavailable(NO_SETTING),
            "{desktop}"
        );
        assert!(bare.enable().is_err());
        assert!(!bare.env.launcher().exists());
    }
}

/// The launcher is run by a real shell.
#[test]
fn the_launcher_tries_each_terminal_once() {
    let computer = Computer::new("GNOME", &["gsettings"]);
    computer
        .tools
        .user
        .borrow_mut()
        .insert((GNOME.into(), "exec".into()), "'gnome-terminal'".into());
    computer.enable().unwrap();
    let script = std::fs::read_to_string(computer.env.launcher()).unwrap();
    // Once for a command and once for a plain start.
    assert_eq!(script.matches("exec 'gnome-terminal'").count(), 2);
}

#[test]
fn the_launcher_starts_automexia_and_falls_back_when_it_is_gone() {
    let computer = Computer::new("GNOME", &["gsettings"]);
    let bin = computer.env.search_path[0].clone();
    let echo = |name: &str, says: &str| {
        let path = bin.join(name);
        std::fs::write(
            &path,
            format!("#!/bin/sh\necho {says}\nfor a in \"$@\"; do echo \"<$a>\"; done\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    echo("automexia", "automexia");
    echo("previous terminal", "previous");
    for (key, value) in [
        (
            "exec",
            variant(&shell_quote(
                bin.join("previous terminal").to_str().unwrap(),
            )),
        ),
        ("exec-arg", "'--run'".into()),
    ] {
        computer
            .tools
            .user
            .borrow_mut()
            .insert((GNOME.into(), key.into()), value);
    }
    computer.enable().unwrap();
    let run = |arguments: &[&str]| {
        let output = Command::new(computer.env.launcher())
            .args(arguments)
            .env("PATH", &bin)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let words = ["-e", "sh", "-c", "a b; $(c) 'd'"];
    assert_eq!(
        run(&words),
        "automexia\n<-e>\n<sh>\n<-c>\n<a b; $(c) 'd'>\n"
    );
    std::fs::remove_file(bin.join("automexia")).unwrap();
    assert_eq!(
        run(&words),
        "previous\n<--run>\n<sh>\n<-c>\n<a b; $(c) 'd'>\n"
    );
    assert_eq!(run(&[]), "previous\n");
}

#[test]
fn command_lines_and_settings_text_round_trip() {
    for text in ["/usr/bin/x", "/home/a b/it's %s/x", "a\\b'c\"d"] {
        assert_eq!(from_variant(&variant(text)).as_deref(), Some(text));
    }
    assert_eq!(
        command_line(Path::new("/usr/bin/x-1_+")).unwrap(),
        "/usr/bin/x-1_+"
    );
    assert_eq!(
        command_line(Path::new("/home/a b/%x")).unwrap(),
        "'/home/a b/%%x'"
    );
    assert_eq!(
        split_words(r#""/opt/a b/x" --flag='c d' e\ f"#).unwrap(),
        ["/opt/a b/x", "--flag=c d", "e f"]
    );
    assert_eq!(split_words("\"unclosed"), None);
}
