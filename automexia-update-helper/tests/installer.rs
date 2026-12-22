//! Installing through Windows Installer: what is handed over, what the helper
//! copy checks before it runs the installer, and on Windows the real program.

mod common;

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use automexia_update::protocol::{ApplyResult, Failure};
use automexia_update::{Arch, Version};
use automexia_update_helper::{apply, finish, rollback, stage, System};
use common::*;

const INSTALLED: &str = "1.2.2-alpha";

fn installed() -> Version {
    Version::parse(INSTALLED).unwrap()
}

/// An installer copy of the older version with its update waiting.
fn waiting() -> (tempfile::TempDir, Installed, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let helper = folder.path().join("automexia-update-helper.exe");
    fs::write(&helper, "this helper").unwrap();
    let finisher = folder.path().join("finisher");
    fs::create_dir(&finisher).unwrap();
    let mut copy = Installed::with(INSTALLER);
    copy.program = Some(folder.path().to_path_buf());
    copy.finisher = Some(finisher);
    stage(&release(), &copy, installed(), KEYS);
    (folder, copy, helper)
}

/// Applies, noting what was started.
fn hand_over(
    copy: &Installed,
    helper: &Path,
    refuse: bool,
) -> (ApplyResult, Vec<(PathBuf, String)>) {
    let started = RefCell::new(Vec::new());
    let start = |program: &Path, argument: &str| {
        if refuse {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        started
            .borrow_mut()
            .push((program.to_path_buf(), argument.to_owned()));
        Ok(())
    };
    let system = System {
        version_of: &|_| None,
        helper,
        start: &start,
        system_programs: Path::new("/usr/bin"),
        elevate: &|_, _| panic!("an installer package is not installed as root"),
    };
    let result = apply(copy, installed(), KEYS, &system).result;
    (result, started.into_inner())
}

#[test]
fn an_installer_package_is_handed_to_a_copy_of_the_helper() {
    let (folder, copy, helper) = waiting();
    assert_eq!(copy.kept()[0].0, MSI);

    let (result, started) = hand_over(&copy, &helper, false);
    assert_eq!(
        result,
        ApplyResult::Installer {
            version: "1.2.3-alpha".to_owned()
        }
    );
    let copied = folder.path().join("finisher/automexia-update-helper.exe");
    assert_eq!(started, [(copied.clone(), "finish".to_owned())]);
    assert_eq!(fs::read_to_string(copied).unwrap(), "this helper");
    // Asking again replaces the copy.
    assert_eq!(hand_over(&copy, &helper, false).1.len(), 1);
    // Going back is not something the helper does for an installer copy.
    assert_eq!(rollback(&copy, installed()).result, ApplyResult::Manual);
}

#[test]
fn nothing_is_started_for_a_package_that_cannot_be_used() {
    let failed = |failure| ApplyResult::Failed { failure };
    let (_folder, copy, helper) = waiting();
    assert_eq!(
        hand_over(&copy, &helper, true).0,
        failed(Failure::Installer)
    );

    copy.kept.borrow_mut()[0].1[0] ^= 1;
    let (result, started) = hand_over(&copy, &helper, false);
    assert_eq!(result, failed(Failure::DownloadMismatch));
    assert!(started.is_empty());

    let (_folder, mut copy, helper) = waiting();
    copy.finisher = None;
    assert_eq!(hand_over(&copy, &helper, false).0, failed(Failure::Storage));
}

#[test]
fn the_copy_verifies_again_before_it_runs_the_installer() {
    let (_folder, copy, _) = waiting();
    let asked = RefCell::new(Vec::new());
    let install = |package: &Path| {
        asked.borrow_mut().push(package.to_path_buf());
        Ok(3010)
    };
    let run = |installed: &str, arch| {
        let installed = Version::parse(installed).unwrap();
        finish(&copy, installed, arch, KEYS, &install)
    };
    assert_eq!(run(INSTALLED, Arch::X64), Ok(3010));
    assert_eq!(*asked.borrow(), [PathBuf::from(MSI)]);

    // Not newer any more, or nothing for this kind of computer.
    assert_eq!(
        run("1.2.3-alpha", Arch::X64),
        Err(Failure::VerificationFailed)
    );
    assert_eq!(
        run(INSTALLED, Arch::Arm64),
        Err(Failure::VerificationFailed)
    );
    copy.kept.borrow_mut()[0].1[0] ^= 1;
    assert_eq!(run(INSTALLED, Arch::X64), Err(Failure::DownloadMismatch));
    copy.kept.borrow_mut().clear();
    assert_eq!(run(INSTALLED, Arch::X64), Err(Failure::Storage));
    assert_eq!(asked.borrow().len(), 1);
}

/// CI builds the package in `installer/test.wxs` and runs this.
#[cfg(windows)]
#[test]
#[ignore = "installs a package: needs a disposable machine and AUTOMEXIA_TEST_MSI"]
fn windows_installer_installs_a_package_that_is_held_open() {
    use automexia_update_helper::{open_unchangeable, run_installer};

    let variable = |name| PathBuf::from(std::env::var_os(name).expect("set by CI"));
    // The canonical form, which is what the program hands over.
    let package = fs::canonicalize(variable("AUTOMEXIA_TEST_MSI")).unwrap();
    let installs = variable("AUTOMEXIA_TEST_MSI_INSTALLS");
    assert!(!installs.exists());

    let held = open_unchangeable(&package).unwrap();
    // Nobody can change or remove it while it is held.
    assert!(fs::OpenOptions::new().write(true).open(&package).is_err());
    assert!(fs::remove_file(&package).is_err());
    assert_eq!(run_installer(&package).unwrap(), 0);
    assert!(installs.is_file());
    drop(held);
}
