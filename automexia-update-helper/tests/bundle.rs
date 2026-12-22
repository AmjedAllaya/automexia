//! Replacing a macOS application bundle, with the system's tools played by the
//! test.

mod common;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use automexia_update::protocol::{ApplyResult, Failure};
use automexia_update::Version;
use automexia_update_helper::{apply, rollback, stage, DiskImages, System};
use common::*;

const INSTALLED: &str = "1.0.0-alpha";
const RELEASED: &str = "1.2.3-alpha";
const APP: &str = "Automexia Terminal.app";
const STATE: &str = ".Automexia Terminal.app.update";

/// A disk image holding these applications, each of which answers with its
/// version.
struct Image {
    apps: &'static [(&'static str, &'static str)],
    mounts: bool,
}

const GOOD: Image = Image {
    apps: &[(APP, RELEASED)],
    mounts: true,
};

impl DiskImages for Image {
    fn mount(&self, image: &Path, at: &Path) -> io::Result<()> {
        assert_eq!(image.file_name().unwrap(), DMG);
        if !self.mounts {
            return Err(io::ErrorKind::Other.into());
        }
        for (app, version) in self.apps {
            write_app(&at.join(app), version);
        }
        Ok(())
    }

    fn unmount(&self, at: &Path) -> io::Result<()> {
        for entry in fs::read_dir(at)? {
            fs::remove_dir_all(entry?.path())?;
        }
        Ok(())
    }

    fn copy(&self, bundle: &Path, to: &Path) -> io::Result<()> {
        let programs = Path::new("Contents").join("MacOS");
        fs::create_dir_all(to.join(&programs))?;
        fs::copy(
            bundle.join(&programs).join("automexia"),
            to.join(&programs).join("automexia"),
        )?;
        Ok(())
    }
}

fn write_app(app: &Path, version: &str) {
    let programs = app.join("Contents").join("MacOS");
    fs::create_dir_all(&programs).unwrap();
    fs::write(programs.join("automexia"), version).unwrap();
}

fn says(program: &Path) -> Option<Version> {
    Version::parse(&fs::read_to_string(program).ok()?).ok()
}

fn version_in(app: &Path) -> String {
    fs::read_to_string(app.join("Contents").join("MacOS").join("automexia")).unwrap()
}

/// An installed bundle with the release's disk image waiting.
fn waiting() -> (tempfile::TempDir, PathBuf, Installed) {
    let folder = tempfile::tempdir().unwrap();
    let app = folder.path().join("My Applications").join(APP);
    write_app(&app, INSTALLED);
    let copy = Installed {
        program: Some(app.join("Contents").join("MacOS")),
        receipt: Some(DISK_IMAGE),
        ..Installed::default()
    };
    stage(&release(), &copy, Version::parse(INSTALLED).unwrap(), KEYS);
    assert_eq!(copy.kept()[0].0, DMG);
    (folder, app, copy)
}

fn install(copy: &Installed, images: &dyn DiskImages) -> ApplyResult {
    let system = System {
        version_of: &says,
        images,
        ..untouched()
    };
    apply(copy, Version::parse(INSTALLED).unwrap(), KEYS, &system).result
}

fn take_back(copy: &Installed, installed: &str) -> ApplyResult {
    let system = System {
        version_of: &says,
        ..untouched()
    };
    rollback(copy, Version::parse(installed).unwrap(), &system).result
}

fn failed(failure: Failure) -> ApplyResult {
    ApplyResult::Failed { failure }
}

/// The names left in the folder beside the bundle.
fn state(app: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(app.parent().unwrap().join(STATE))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn the_bundle_is_swapped_and_can_be_put_back_once() {
    let (_folder, app, copy) = waiting();
    assert_eq!(
        install(&copy, &GOOD),
        ApplyResult::Applied {
            version: RELEASED.to_owned()
        }
    );
    assert_eq!(version_in(&app), RELEASED);
    assert_eq!(state(&app), ["journal.json", "lock", "previous.app"]);

    assert_eq!(
        take_back(&copy, RELEASED),
        ApplyResult::Restored {
            version: INSTALLED.to_owned()
        }
    );
    assert_eq!(version_in(&app), INSTALLED);
    assert_eq!(state(&app), ["lock"]);
    assert_eq!(take_back(&copy, INSTALLED), ApplyResult::Nothing);
}

#[test]
fn a_bundle_that_does_not_report_the_release_is_never_swapped_in() {
    let (_folder, app, copy) = waiting();
    let other = Image {
        apps: &[(APP, "9.9.9")],
        mounts: true,
    };
    assert_eq!(install(&copy, &other), failed(Failure::Unstartable));
    assert_eq!(version_in(&app), INSTALLED);
    assert_eq!(state(&app), ["lock"]);
}

#[test]
fn an_image_without_exactly_one_application_is_refused() {
    for image in [
        Image {
            apps: &[],
            mounts: true,
        },
        Image {
            apps: &[(APP, RELEASED), ("Other.app", RELEASED)],
            mounts: true,
        },
        Image {
            apps: &[(APP, RELEASED)],
            mounts: false,
        },
    ] {
        let (_folder, app, copy) = waiting();
        assert_eq!(install(&copy, &image), failed(Failure::BadPackage));
        assert_eq!(version_in(&app), INSTALLED);
        assert_eq!(state(&app), ["lock"]);
    }
}

#[test]
fn going_back_leaves_a_version_installed_by_hand_alone() {
    let (_folder, app, copy) = waiting();
    install(&copy, &GOOD);
    write_app(&app, "1.5.0");
    for running in ["1.5.0", RELEASED] {
        assert_eq!(take_back(&copy, running), ApplyResult::Nothing, "{running}");
    }
    assert_eq!(version_in(&app), "1.5.0");
}

#[test]
fn an_interrupted_swap_is_put_right_first() {
    let (_folder, app, copy) = waiting();
    install(&copy, &GOOD);
    // As a stop between the two renames leaves it: no bundle, the old one kept.
    fs::remove_dir_all(&app).unwrap();
    assert_eq!(take_back(&copy, RELEASED), ApplyResult::Nothing);
    assert_eq!(version_in(&app), INSTALLED);
}

#[test]
fn only_a_bundle_the_person_installed_is_replaced() {
    let (folder, app, mut copy) = waiting();
    let translocated = folder
        .path()
        .join("AppTranslocation")
        .join("d")
        .join(APP)
        .join("Contents")
        .join("MacOS");
    for program in [folder.path().join("bin"), translocated] {
        copy.program = Some(program.clone());
        assert_eq!(install(&copy, &GOOD), ApplyResult::Manual, "{program:?}");
        assert_eq!(take_back(&copy, INSTALLED), ApplyResult::Manual);
    }
    assert_eq!(version_in(&app), INSTALLED);
}

#[test]
fn a_second_change_at_the_same_time_is_refused() {
    let (_folder, app, copy) = waiting();
    let state = app.parent().unwrap().join(STATE);
    fs::create_dir(&state).unwrap();
    let lock = fs::File::create(state.join("lock")).unwrap();
    lock.lock().unwrap();
    assert_eq!(install(&copy, &GOOD), failed(Failure::Busy));
    assert_eq!(take_back(&copy, INSTALLED), failed(Failure::Busy));
    assert_eq!(version_in(&app), INSTALLED);
}
