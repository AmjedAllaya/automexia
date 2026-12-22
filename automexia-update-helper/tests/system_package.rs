//! Installing a DEB or RPM: what the helper asks for, and what the privileged
//! copy checks before it installs anything.

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use automexia_update::discovery::SIGNED_FILES;
use automexia_update::protocol::{ApplyResult, Failure};
use automexia_update::{Arch, Package, Version};
use automexia_update_helper::{apply, install_from, rollback, stage, Elevated, System};
use common::{
    release, Installed, CHECKSUMS, DEB, DEB_BYTES, KEYS, MANIFEST, PACKAGED, SIGNATURE,
};

const DEB_KIND: Package = Package::LinuxDeb(Arch::X64);

fn installed() -> Version {
    Version::parse("1.0.0-alpha").unwrap()
}

/// A packaged installation with the package and its proof waiting on disk, as
/// the privileged copy reads them.
fn waiting() -> (tempfile::TempDir, Installed) {
    let folder = tempfile::tempdir().unwrap();
    let staging = folder.path().join("staging");
    fs::create_dir(&staging).unwrap();
    fs::create_dir(folder.path().join("private")).unwrap();
    let copy = Installed {
        program: Some(PathBuf::from("/usr/bin")),
        receipt: Some(PACKAGED),
        staging: Some(staging.clone()),
        ..Installed::default()
    };
    stage(&release(), &copy, installed(), KEYS);
    for (name, bytes) in copy.kept() {
        fs::write(staging.join(name), bytes).unwrap();
    }
    for (name, bytes) in SIGNED_FILES.iter().zip([CHECKSUMS, SIGNATURE, MANIFEST]) {
        fs::write(staging.join(name), bytes).unwrap();
    }
    (folder, copy)
}

/// Runs `apply` and says which helper was run with rights, on which folder.
fn ask(
    copy: &Installed,
    ended: fn() -> Elevated,
) -> (ApplyResult, Vec<(PathBuf, PathBuf)>) {
    let asked = RefCell::new(Vec::new());
    let elevate = |helper: &Path, staging: &Path| {
        asked
            .borrow_mut()
            .push((helper.to_path_buf(), staging.to_path_buf()));
        Ok(ended())
    };
    let system = System {
        version_of: &|_| None,
        helper: Path::new("/somewhere/automexia-update-helper"),
        start: &|_, _| panic!("a system package starts no installer"),
        system_programs: Path::new("/usr/bin"),
        elevate: &elevate,
    };
    let result = apply(copy, installed(), KEYS, &system).result;
    (result, asked.into_inner())
}

#[test]
fn the_packaged_helper_is_the_one_run_with_rights() {
    let (folder, copy) = waiting();
    assert_eq!(copy.kept()[0].0, DEB);

    let (result, asked) = ask(&copy, || Elevated::Ended(0));
    assert_eq!(
        result,
        ApplyResult::SystemInstalled {
            version: "1.2.3-alpha".to_owned()
        }
    );
    assert_eq!(
        asked,
        [(
            PathBuf::from("/usr/bin/automexia-update-helper"),
            folder.path().join("staging")
        )]
    );

    let (result, _) = ask(&copy, || Elevated::Ended(126));
    assert_eq!(
        result,
        ApplyResult::Failed {
            failure: Failure::NotApproved
        }
    );
    let (result, _) = ask(&copy, || Elevated::Unavailable);
    let ApplyResult::Command { command, .. } = result else {
        panic!("expected a command, got {result:?}");
    };
    // Only Linux runs this command; other systems join the path their own way.
    let helper = Path::new("/usr/bin").join("automexia-update-helper");
    let expected = format!("sudo '{}' install-system ", helper.display());
    assert!(command.starts_with(&expected), "{command}");
    // There is no earlier package to go back to.
    assert_eq!(rollback(&copy, installed()).result, ApplyResult::Manual);
}

#[test]
fn a_copy_outside_the_system_folder_is_never_run_with_rights() {
    let (_folder, mut copy) = waiting();
    copy.program = Some(PathBuf::from("/home/someone/bin"));
    let (result, asked) = ask(&copy, || panic!("must not ask"));
    assert_eq!(result, ApplyResult::Manual);
    assert!(asked.is_empty());
}

/// What `install` was given: where the package was and what it held.
type Given = Vec<(PathBuf, Vec<u8>)>;

/// The privileged half, with `install` recording what it was given.
fn privileged(
    folder: &Path,
    kind: Package,
    version: Version,
    succeeds: bool,
) -> (Result<Version, Failure>, Given) {
    let given = RefCell::new(Vec::new());
    let install = |package: &Path| {
        given
            .borrow_mut()
            .push((package.to_path_buf(), fs::read(package)?));
        Ok(succeeds)
    };
    let outcome = install_from(
        &folder.join("staging"),
        kind,
        version,
        KEYS,
        &folder.join("private"),
        &install,
    );
    // Whatever happened, the working folder is gone again.
    assert_eq!(fs::read_dir(folder.join("private")).unwrap().count(), 0);
    (outcome, given.into_inner())
}

#[test]
fn the_privileged_copy_installs_its_own_verified_copy() {
    let (folder, _copy) = waiting();
    let (outcome, given) = privileged(folder.path(), DEB_KIND, installed(), true);
    assert_eq!(outcome, Ok(Version::parse("1.2.3-alpha").unwrap()));
    let [(path, bytes)] = given.as_slice() else {
        panic!("expected one installation, got {}", given.len());
    };
    assert!(path.starts_with(folder.path().join("private")), "{path:?}");
    assert_eq!(path.file_name().unwrap(), DEB);
    assert_eq!(bytes, DEB_BYTES);

    let (outcome, _) = privileged(folder.path(), DEB_KIND, installed(), false);
    assert_eq!(outcome, Err(Failure::Installer));
}

#[test]
fn nothing_the_release_did_not_sign_is_installed() {
    let refused = |change: &dyn Fn(&Path), kind, version, expected| {
        let (folder, _copy) = waiting();
        change(&folder.path().join("staging"));
        let (outcome, given) = privileged(folder.path(), kind, version, true);
        assert_eq!(outcome, Err(expected));
        assert!(given.is_empty());
    };
    let nothing = |_: &Path| {};
    let write = |name: &'static str, bytes: &'static [u8]| {
        move |staging: &Path| fs::write(staging.join(name), bytes).unwrap()
    };
    let longer = [DEB_BYTES, b"more"].concat();
    refused(
        &write(DEB, b"not a real packagE\n"),
        DEB_KIND,
        installed(),
        Failure::DownloadMismatch,
    );
    refused(
        &|staging| fs::write(staging.join(DEB), &longer).unwrap(),
        DEB_KIND,
        installed(),
        Failure::DownloadMismatch,
    );
    refused(
        &write("SHA256SUMS", b"tampered"),
        DEB_KIND,
        installed(),
        Failure::VerificationFailed,
    );
    refused(
        &write("release-manifest.json", b"{}"),
        DEB_KIND,
        installed(),
        Failure::VerificationFailed,
    );
    // Not newer than the helper that would install it.
    let same = Version::parse("1.2.3-alpha").unwrap();
    refused(&nothing, DEB_KIND, same, Failure::VerificationFailed);
    // The release has no RPM.
    let rpm = Package::LinuxRpm(Arch::X64);
    refused(&nothing, rpm, installed(), Failure::VerificationFailed);
    refused(
        &|staging| fs::remove_file(staging.join("SHA256SUMS.minisig")).unwrap(),
        DEB_KIND,
        installed(),
        Failure::Storage,
    );
    refused(
        &|staging| fs::remove_file(staging.join(DEB)).unwrap(),
        DEB_KIND,
        installed(),
        Failure::Storage,
    );
}

#[cfg(unix)]
#[test]
fn the_privileged_copy_follows_no_link() {
    let (folder, _copy) = waiting();
    let staging = folder.path().join("staging");
    let elsewhere = folder.path().join("elsewhere.deb");
    fs::rename(staging.join(DEB), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, staging.join(DEB)).unwrap();
    let (outcome, given) = privileged(folder.path(), DEB_KIND, installed(), true);
    assert_eq!(outcome, Err(Failure::Storage));
    assert!(given.is_empty());
}

/// Installs a real package with the system's package tool, through `sudo`. CI
/// runs this; it changes the machine, so it has to be asked for.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "installs a test package with sudo"]
fn linux_package_tool_installs_a_test_package() -> std::io::Result<()> {
    use std::process::Command;

    assert_eq!(
        std::env::var("AUTOMEXIA_TEST_SYSTEM_INSTALL").as_deref(),
        Ok("1"),
        "set AUTOMEXIA_TEST_SYSTEM_INSTALL=1 to let this test use sudo"
    );
    let folder = tempfile::tempdir()?;
    let tree = folder.path().join("tree");
    let marker = "usr/share/automexia-updater-test/marker";
    fs::create_dir_all(tree.join("DEBIAN"))?;
    fs::create_dir_all(tree.join("usr/share/automexia-updater-test"))?;
    fs::write(
        tree.join("DEBIAN/control"),
        "Package: automexia-updater-test\nVersion: 1.0\nArchitecture: all\n\
         Maintainer: Automexia tests <tests@example.invalid>\nDescription: test\n",
    )?;
    fs::write(tree.join(marker), "installed")?;
    let package = folder.path().join("test package.deb");
    let built = Command::new("dpkg-deb")
        .args(["--build", "--root-owner-group"])
        .arg(&tree)
        .arg(&package)
        .status()?;
    assert!(built.success());

    let command =
        automexia_update_helper::package_install_command(DEB_KIND, &package).unwrap();
    let as_root = |program: &std::ffi::OsStr| {
        let mut sudo = Command::new("sudo");
        sudo.arg("-n").arg(program);
        sudo
    };
    let installed = as_root(command.get_program())
        .args(command.get_args())
        .status()?;
    let marker = Path::new("/").join(marker);
    let found = fs::read_to_string(&marker);
    let removed = as_root("apt-get".as_ref())
        .args(["remove", "--yes", "automexia-updater-test"])
        .status()?;
    assert!(installed.success() && removed.success());
    assert_eq!(found?, "installed");
    Ok(())
}
