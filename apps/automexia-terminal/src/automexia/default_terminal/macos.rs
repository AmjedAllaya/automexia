//! Automexia as the default terminal on macOS (ADR 0134).
//!
//! macOS has no terminal setting. What opens a Unix program or a `.command`
//! script is the handler of those two content types, which Launch Services
//! keeps for each person. Automexia sets itself for both, and puts back what
//! was there before. A deleted app loses the choice on its own.
//!
//! macOS asks the person to confirm each change in a window of its own, and
//! keeps the earlier handler until they do. The call that asks for a change
//! succeeds either way, so what is in force is always read back.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{offer, Standing};
use crate::automexia::private_fs;

const BUNDLE_ID: &str = "io.github.AmjedAllaya.AutomexiaTerminal";
const CONTENT_TYPES: [&str; 2] =
    ["public.unix-executable", "com.apple.terminal.shell-script"];
/// What handles them when nobody chose anything.
const TERMINAL: &str = "com.apple.Terminal";
const RECORD: &str = "previous.json";
const MAX_RECORD: usize = 4 * 1024;

const CHOOSE: &str = "To finish, choose Automexia when macOS asks you.";
const CONFIRM: &str = "To finish, confirm the change when macOS asks you.";
const NOT_AN_APP: &str = "Install Automexia first, then make it the default terminal.";
const NOT_IN_PLACE: &str =
    "Move Automexia to your Applications folder first, then make it the default \
     terminal.";

/// Launch Services, as far as the choice needs it.
trait Handlers {
    fn handler(&self, content_type: &str) -> Option<String>;
    fn set_handler(&self, content_type: &str, bundle: &str) -> io::Result<()>;
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    handlers: BTreeMap<String, String>,
}

/// Whether the program is part of an installed Automexia app. One that runs
/// from its disk image, or from where macOS puts a quarantined copy, would not
/// be there at the next start.
fn check_bundle(program: &Path) -> Result<(), &'static str> {
    let contents = program
        .parent()
        .filter(|folder| folder.ends_with("Contents/MacOS"))
        .and_then(Path::parent)
        .ok_or(NOT_AN_APP)?;
    let information =
        std::fs::read(contents.join("Info.plist")).map_err(|_| NOT_AN_APP)?;
    let identifier = format!("<string>{BUNDLE_ID}</string>");
    if !information
        .windows(identifier.len())
        .any(|window| window == identifier.as_bytes())
    {
        return Err(NOT_AN_APP);
    }
    let path = program.to_string_lossy();
    if path.starts_with("/Volumes/") || path.contains("/AppTranslocation/") {
        return Err(NOT_IN_PLACE);
    }
    Ok(())
}

fn is_ours(handlers: &impl Handlers, content_type: &str) -> bool {
    handlers
        .handler(content_type)
        .is_some_and(|bundle| bundle.eq_ignore_ascii_case(BUNDLE_ID))
}

fn standing_in(program: &Path, handlers: &impl Handlers) -> Standing {
    if let Err(reason) = check_bundle(program) {
        return Standing::Unavailable(reason);
    }
    if CONTENT_TYPES
        .iter()
        .all(|content_type| is_ours(handlers, content_type))
    {
        Standing::Chosen
    } else {
        Standing::Other
    }
}

fn read_record(folder: &Path) -> io::Result<Record> {
    let bytes = private_fs::read_bounded_regular(&folder.join(RECORD), MAX_RECORD)
        .map_err(offer::refused)?;
    match bytes {
        None => Ok(Record::default()),
        Some(bytes) => Ok(serde_json::from_slice(&bytes)?),
    }
}

/// Returns what the person still has to do, if macOS waits for them.
fn enable_in(
    folder: &Path,
    handlers: &impl Handlers,
) -> io::Result<Option<&'static str>> {
    let mut record = read_record(folder)?;
    for content_type in CONTENT_TYPES {
        if !is_ours(handlers, content_type) {
            let before = handlers
                .handler(content_type)
                .unwrap_or_else(|| TERMINAL.into());
            record.handlers.insert(content_type.into(), before);
        }
    }
    let bytes = serde_json::to_vec(&record)?;
    private_fs::atomic_write_private(
        folder,
        &folder.join(RECORD),
        &bytes,
        MAX_RECORD,
        ".previous-",
    )
    .map_err(offer::refused)?;
    for (index, content_type) in CONTENT_TYPES.iter().enumerate() {
        if let Err(error) = handlers.set_handler(content_type, BUNDLE_ID) {
            for done in &CONTENT_TYPES[..index] {
                if let Some(before) = record.handlers.get(*done) {
                    if let Err(undo) = handlers.set_handler(done, before) {
                        tracing::warn!("could not undo a file handler: {undo}");
                    }
                }
            }
            return Err(error);
        }
    }
    let done = CONTENT_TYPES
        .iter()
        .all(|content_type| is_ours(handlers, content_type));
    Ok((!done).then_some(CHOOSE))
}

/// Returns `None` when nothing was Automexia's, and otherwise what the person
/// still has to do, if anything.
fn disable_in(
    folder: &Path,
    handlers: &impl Handlers,
) -> io::Result<Option<Option<&'static str>>> {
    let record = read_record(folder)?;
    let mut changed = false;
    for content_type in CONTENT_TYPES {
        // A terminal chosen since stays chosen.
        if is_ours(handlers, content_type) {
            let before = record
                .handlers
                .get(content_type)
                .map_or(TERMINAL, String::as_str);
            handlers.set_handler(content_type, before)?;
            changed = true;
        }
    }
    // Until the person confirms, Automexia still holds the type, and what was
    // there before is needed again if they do not.
    if CONTENT_TYPES
        .iter()
        .any(|content_type| is_ours(handlers, content_type))
    {
        return Ok(Some(Some(CONFIRM)));
    }
    match std::fs::remove_file(folder.join(RECORD)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(changed.then_some(None)),
    }
}

#[cfg(target_os = "macos")]
mod services {
    use std::io;

    use core_foundation::base::TCFType as _;
    use core_foundation::string::{CFString, CFStringRef};

    use super::Handlers;

    /// `kLSRolesAll`.
    const ALL_ROLES: u32 = u32::MAX;

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn LSCopyDefaultRoleHandlerForContentType(
            content_type: CFStringRef,
            role: u32,
        ) -> CFStringRef;
        fn LSSetDefaultRoleHandlerForContentType(
            content_type: CFStringRef,
            role: u32,
            bundle: CFStringRef,
        ) -> i32;
    }

    pub(super) struct LaunchServices;

    impl Handlers for LaunchServices {
        fn handler(&self, content_type: &str) -> Option<String> {
            let content_type = CFString::new(content_type);
            // SAFETY: the argument is a live string for the whole call, and the
            // result is either null or a string that this owns (Create rule).
            unsafe {
                let found = LSCopyDefaultRoleHandlerForContentType(
                    content_type.as_concrete_TypeRef(),
                    ALL_ROLES,
                );
                (!found.is_null())
                    .then(|| CFString::wrap_under_create_rule(found).to_string())
            }
        }

        fn set_handler(&self, content_type: &str, bundle: &str) -> io::Result<()> {
            let content_type = CFString::new(content_type);
            let bundle = CFString::new(bundle);
            // SAFETY: both arguments are live strings for the whole call.
            let status = unsafe {
                LSSetDefaultRoleHandlerForContentType(
                    content_type.as_concrete_TypeRef(),
                    ALL_ROLES,
                    bundle.as_concrete_TypeRef(),
                )
            };
            if status == 0 {
                Ok(())
            } else {
                Err(io::Error::other(format!(
                    "macOS did not change the default terminal (error {status})."
                )))
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn program() -> io::Result<PathBuf> {
    std::fs::canonicalize(std::env::current_exe()?)
}

#[cfg(target_os = "macos")]
pub(super) fn standing() -> io::Result<Standing> {
    Ok(standing_in(&program()?, &services::LaunchServices))
}

#[cfg(target_os = "macos")]
pub(super) fn enable() -> io::Result<Option<&'static str>> {
    enable_in(&offer::folder()?, &services::LaunchServices)
}

#[cfg(target_os = "macos")]
pub(super) fn disable() -> io::Result<Option<Option<&'static str>>> {
    disable_in(&offer::folder()?, &services::LaunchServices)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    struct Fake {
        handlers: RefCell<BTreeMap<String, String>>,
        failing: Option<&'static str>,
        /// Like macOS: a change waits until the person confirms it.
        asks: bool,
        asked: RefCell<BTreeMap<String, String>>,
    }

    impl Fake {
        /// The person answers every window with the new choice.
        fn confirm(&self) {
            let mut asked = self.asked.borrow_mut();
            self.handlers
                .borrow_mut()
                .extend(std::mem::take(&mut *asked));
        }
    }

    impl Handlers for Fake {
        fn handler(&self, content_type: &str) -> Option<String> {
            self.handlers.borrow().get(content_type).cloned()
        }

        fn set_handler(&self, content_type: &str, bundle: &str) -> io::Result<()> {
            if self.failing == Some(content_type) {
                return Err(io::Error::other("refused"));
            }
            let changes = if self.asks {
                &self.asked
            } else {
                &self.handlers
            };
            changes
                .borrow_mut()
                .insert(content_type.into(), bundle.into());
            Ok(())
        }
    }

    fn app(root: &Path, folder: &str, identifier: &str) -> PathBuf {
        let contents = root.join(folder).join("Automexia.app/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        std::fs::write(
            contents.join("Info.plist"),
            format!(
                "<dict><key>CFBundleIdentifier</key><string>{identifier}</string></dict>"
            ),
        )
        .unwrap();
        contents.join("MacOS/automexia")
    }

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let folder = offer::folder_in(&root.path().join("config")).unwrap();
        (root, folder)
    }

    #[test]
    fn the_app_manifest_offers_each_type_without_taking_it() {
        let manifest = include_str!("../../../../../packaging/macos/Info.plist");
        for content_type in CONTENT_TYPES {
            assert!(manifest.contains(&format!("<string>{content_type}</string>")));
        }
        assert_eq!(
            manifest.matches("<string>Alternate</string>").count(),
            CONTENT_TYPES.len()
        );
        assert!(manifest.contains(BUNDLE_ID));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_says_who_opens_programs() {
        // Reading changes nothing on the computer that runs the test.
        for content_type in CONTENT_TYPES {
            let handler = services::LaunchServices.handler(content_type);
            assert!(handler.is_none_or(|bundle| !bundle.is_empty()));
        }
    }

    #[test]
    fn only_an_installed_app_can_be_chosen() {
        let (root, _) = folder();
        let handlers = Fake::default();
        let installed = app(root.path(), "Applications", BUNDLE_ID);
        assert_eq!(standing_in(&installed, &handlers), Standing::Other);
        assert_eq!(
            standing_in(Path::new("/src/target/debug/automexia"), &handlers),
            Standing::Unavailable(NOT_AN_APP)
        );
        let other = app(root.path(), "Other", "org.example.other");
        assert_eq!(
            standing_in(&other, &handlers),
            Standing::Unavailable(NOT_AN_APP)
        );
        let translocated = app(root.path(), "AppTranslocation/x/d", BUNDLE_ID);
        assert_eq!(
            standing_in(&translocated, &handlers),
            Standing::Unavailable(NOT_IN_PLACE)
        );
    }

    #[test]
    fn both_kinds_of_file_are_switched_and_put_back() {
        let (root, folder) = folder();
        let program = app(root.path(), "Applications", BUNDLE_ID);
        let handlers = Fake::default();
        handlers
            .set_handler(CONTENT_TYPES[0], "com.googlecode.iterm2")
            .unwrap();
        assert_eq!(enable_in(&folder, &handlers).unwrap(), None);
        assert_eq!(standing_in(&program, &handlers), Standing::Chosen);
        // Choosing twice keeps what was there before the first time.
        enable_in(&folder, &handlers).unwrap();
        assert_eq!(disable_in(&folder, &handlers).unwrap(), Some(None));
        assert_eq!(
            handlers.handler(CONTENT_TYPES[0]).unwrap(),
            "com.googlecode.iterm2"
        );
        assert_eq!(handlers.handler(CONTENT_TYPES[1]).unwrap(), TERMINAL);
        assert_eq!(disable_in(&folder, &handlers).unwrap(), None);
    }

    #[test]
    fn a_change_waits_until_the_person_confirms_it() {
        let (root, folder) = folder();
        let program = app(root.path(), "Applications", BUNDLE_ID);
        let handlers = Fake {
            asks: true,
            ..Fake::default()
        };
        for content_type in CONTENT_TYPES {
            handlers
                .handlers
                .borrow_mut()
                .insert(content_type.into(), "com.googlecode.iterm2".into());
        }

        assert_eq!(enable_in(&folder, &handlers).unwrap(), Some(CHOOSE));
        assert_eq!(standing_in(&program, &handlers), Standing::Other);
        // Nothing is Automexia's yet, so there is nothing to put back.
        assert_eq!(disable_in(&folder, &handlers).unwrap(), None);

        assert_eq!(enable_in(&folder, &handlers).unwrap(), Some(CHOOSE));
        handlers.confirm();
        assert_eq!(standing_in(&program, &handlers), Standing::Chosen);

        // Keeping Automexia in the window keeps the way back for another try.
        for _ in 0..2 {
            assert_eq!(disable_in(&folder, &handlers).unwrap(), Some(Some(CONFIRM)));
        }
        handlers.confirm();
        assert_eq!(
            handlers.handler(CONTENT_TYPES[1]).unwrap(),
            "com.googlecode.iterm2"
        );
        assert_eq!(disable_in(&folder, &handlers).unwrap(), None);
        assert!(!folder.join(RECORD).exists());
    }

    #[test]
    fn a_later_choice_is_left_alone() {
        let (_root, folder) = folder();
        let handlers = Fake::default();
        enable_in(&folder, &handlers).unwrap();
        for content_type in CONTENT_TYPES {
            handlers
                .set_handler(content_type, "net.kovidgoyal.kitty")
                .unwrap();
        }
        assert_eq!(disable_in(&folder, &handlers).unwrap(), None);
        assert_eq!(
            handlers.handler(CONTENT_TYPES[0]).unwrap(),
            "net.kovidgoyal.kitty"
        );
    }

    #[test]
    fn a_half_made_change_is_undone() {
        let (_root, folder) = folder();
        let handlers = Fake {
            failing: Some(CONTENT_TYPES[1]),
            ..Fake::default()
        };
        handlers
            .handlers
            .borrow_mut()
            .insert(CONTENT_TYPES[0].into(), TERMINAL.into());
        assert!(enable_in(&folder, &handlers).is_err());
        assert_eq!(handlers.handler(CONTENT_TYPES[0]).unwrap(), TERMINAL);
    }
}
