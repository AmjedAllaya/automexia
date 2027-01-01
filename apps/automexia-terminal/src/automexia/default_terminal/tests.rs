use std::collections::BTreeMap;

use super::*;

/// The registry as a sorted map of (key, value) to data.
#[derive(Clone, Debug, Default, PartialEq)]
struct Memory(BTreeMap<(String, String), String>);

impl Memory {
    fn with_choice(console: &str, terminal: &str) -> Self {
        let mut memory = Self::default();
        memory.write(CHOICE_KEY, CONSOLE_VALUE, console).unwrap();
        memory.write(CHOICE_KEY, TERMINAL_VALUE, terminal).unwrap();
        memory
    }

    fn get(&self, key: &str, value: &str) -> Option<&str> {
        self.0.get(&(key.into(), value.into())).map(String::as_str)
    }
}

impl Registry for Memory {
    fn read(&self, key: &str, value: &str) -> io::Result<Option<String>> {
        Ok(self.get(key, value).map(str::to_owned))
    }

    fn write(&mut self, key: &str, value: &str, data: &str) -> io::Result<()> {
        self.0.insert((key.into(), value.into()), data.into());
        Ok(())
    }

    fn remove_value(&mut self, key: &str, value: &str) -> io::Result<()> {
        self.0.remove(&(key.into(), value.into()));
        Ok(())
    }

    fn remove_key(&mut self, key: &str) -> io::Result<()> {
        let below = format!("{key}\\");
        self.0
            .retain(|(at, _), _| at != key && !at.starts_with(&below));
        Ok(())
    }
}

const PROGRAM: &str = r"C:\Program Files\Automexia\automexia.exe";
const CONSOLE: &str = EDITIONS[0].console_class;

fn run(memory: &mut Memory, action: Action) -> String {
    apply(memory, action, PROGRAM, || Ok(CONSOLE)).unwrap()
}

#[test]
fn the_class_is_registered_under_one_identifier() {
    assert_eq!(
        CLASS_KEY,
        format!(r"Software\Classes\CLSID\{TERMINAL_CLASS}")
    );
    assert_eq!(SERVER_KEY, format!(r"{CLASS_KEY}\LocalServer32"));
}

#[test]
fn enabling_registers_the_class_and_makes_the_choice() {
    let mut memory = Memory::default();
    assert!(run(&mut memory, Action::Status).contains("is not"));
    run(&mut memory, Action::Enable);

    assert_eq!(memory.get(CHOICE_KEY, CONSOLE_VALUE), Some(CONSOLE));
    assert_eq!(memory.get(CHOICE_KEY, TERMINAL_VALUE), Some(TERMINAL_CLASS));
    assert_eq!(
        memory.get(SERVER_KEY, ""),
        Some(r#""C:\Program Files\Automexia\automexia.exe""#)
    );
    assert_eq!(state(&memory, PROGRAM).unwrap(), State::Active);
    assert_eq!(
        run(&mut memory, Action::Status),
        "Automexia is the default terminal."
    );
}

#[test]
fn disabling_puts_the_earlier_choice_back_and_leaves_nothing_behind() {
    for before in [
        Memory::default(),
        Memory::with_choice("{console}", "{terminal}"),
    ] {
        let mut memory = before.clone();
        run(&mut memory, Action::Enable);
        // A second time must not record Automexia as the earlier choice.
        run(&mut memory, Action::Enable);
        assert!(run(&mut memory, Action::Disable).contains("earlier default"));
        assert_eq!(memory, before);
    }
}

#[test]
fn a_terminal_chosen_since_stays_chosen() {
    let mut memory = Memory::default();
    run(&mut memory, Action::Enable);
    memory.write(CHOICE_KEY, CONSOLE_VALUE, "{later}").unwrap();
    memory.write(CHOICE_KEY, TERMINAL_VALUE, "{later}").unwrap();

    assert!(run(&mut memory, Action::Disable).contains("nothing changed"));
    assert_eq!(memory, Memory::with_choice("{later}", "{later}"));
}

#[test]
fn another_copy_is_named_and_can_be_replaced() {
    let mut memory = Memory::with_choice("{console}", "{terminal}");
    enable(&mut memory, r"D:\portable\automexia.exe", CONSOLE).unwrap();
    assert!(run(&mut memory, Action::Status).contains(r"D:\portable"));

    run(&mut memory, Action::Enable);
    assert_eq!(state(&memory, PROGRAM).unwrap(), State::Active);
    // The choice from before either copy is still the one that comes back.
    run(&mut memory, Action::Disable);
    assert_eq!(memory, Memory::with_choice("{console}", "{terminal}"));
}

#[test]
fn a_computer_that_cannot_hand_over_is_not_changed() {
    for blocker in [
        Blocker::Windows,
        Blocker::NoTerminal,
        Blocker::OldTerminal,
        Blocker::ConsoleFiles,
    ] {
        let mut memory = Memory::default();
        let refused =
            apply(&mut memory, Action::Enable, PROGRAM, || Err(blocker)).unwrap_err();
        assert_eq!(refused.to_string(), blocker.message());
        assert_eq!(memory, Memory::default());
    }
}

#[test]
fn the_release_edition_comes_first_when_both_can_hand_over() {
    let family = |packages: &[&str]| {
        edition_for(&Computer {
            windows: Some((22_631, 0)),
            console_files: true,
            packages: packages.iter().map(|name| (*name).into()).collect(),
        })
        .map(|edition| edition.family)
    };
    let release = |version| format!("Microsoft.WindowsTerminal_{version}_x64__hash");
    let preview =
        |version| format!("Microsoft.WindowsTerminalPreview_{version}_x64__hash");
    assert_eq!(family(&[]), Err(Blocker::NoTerminal));
    assert_eq!(family(&[&release("1.21.1.0")]), Err(Blocker::OldTerminal));
    assert_eq!(
        family(&[&preview("1.23.1.0"), &release("1.22.1.0")]),
        Ok(EDITIONS[0].family)
    );
    assert_eq!(
        family(&[&release("1.21.1.0"), &preview("1.23.1.0")]),
        Ok(EDITIONS[1].family)
    );
}

#[test]
fn old_windows_and_missing_console_files_come_before_the_terminal() {
    let blocked = |windows, console_files| {
        edition_for(&Computer {
            windows,
            console_files,
            packages: Vec::new(),
        })
        .map(|edition| edition.family)
    };
    assert_eq!(blocked(None, true), Err(Blocker::Windows));
    assert_eq!(blocked(Some((19_044, 9_999)), true), Err(Blocker::Windows));
    assert_eq!(
        blocked(Some((22_000, 0)), false),
        Err(Blocker::ConsoleFiles)
    );
}

#[test]
fn versions_and_builds_are_read_as_numbers() {
    assert_eq!(
        package_version("Microsoft.WindowsTerminal_1.22.10352.0_x64__8wekyb3d8bbwe"),
        Some((1, 22))
    );
    assert_eq!(package_version("Microsoft.WindowsTerminal"), None);
    assert_eq!(package_version("Name_one.two_x64__hash"), None);

    assert!(windows_can_hand_over(22_000, 0));
    assert!(windows_can_hand_over(26_100, 1));
    assert!(windows_can_hand_over(19_045, 3_031));
    assert!(!windows_can_hand_over(19_045, 3_030));
    assert!(!windows_can_hand_over(19_044, 9_999));
}

#[test]
fn only_the_launch_that_windows_makes_is_a_handoff() {
    let launch =
        |arguments: &[&str]| is_handoff_launch(arguments.iter().map(OsString::from));
    assert!(launch(&["automexia.exe", "-Embedding"]));
    assert!(launch(&["automexia.exe", "/embedding"]));
    assert!(!launch(&["automexia.exe"]));
    assert!(!launch(&["automexia.exe", "-e", "-Embedding"]));
    assert!(!launch(&["automexia.exe", "-Embedding", "more"]));
    assert!(!launch(&["-Embedding"]));
}

#[test]
fn an_ordinary_launch_waits_for_nothing() {
    let arguments = [OsString::from("automexia"), OsString::from("--help")];
    assert_eq!(receive_launch(arguments), Launch::Ordinary);
}

#[test]
fn an_ordinary_process_hosts_no_handoff() {
    assert!(!hosts_handoff());
}

#[test]
fn a_handed_over_program_is_not_covered_by_the_welcome_screen() {
    use rio_backend::config::ConfigError;

    assert!(startup_error(true, Some(ConfigError::PathNotFound)).is_none());
    assert!(matches!(
        startup_error(false, Some(ConfigError::PathNotFound)),
        Some(ConfigError::PathNotFound)
    ));
    // A configuration that cannot be read is still reported.
    let invalid = ConfigError::ErrLoadingConfig(String::from("line 1"));
    assert!(matches!(
        startup_error(true, Some(invalid)),
        Some(ConfigError::ErrLoadingConfig(_))
    ));
}
