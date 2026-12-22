//! Portable package contents, resource bounds, and staging preservation.

use super::*;

const WINDOWS_VENDOR_FILES: [&str; 11] = [
    "conpty.dll",
    "x64/OpenConsole.exe",
    "arm64/OpenConsole.exe",
    "powershell-modules/PSReadLine/2.4.5/PSReadLine.psd1",
    "powershell-modules/PSReadLine/2.4.5/PSReadLine.psm1",
    "powershell-modules/PSReadLine/2.4.5/PSReadLine.format.ps1xml",
    "powershell-modules/PSReadLine/2.4.5/Microsoft.PowerShell.PSReadLine.dll",
    "powershell-modules/PSReadLine/2.4.5/Microsoft.PowerShell.Pager.dll",
    "powershell-modules/PSReadLine/2.4.5/netstd/Microsoft.PowerShell.PSReadLine.Polyfiller.dll",
    "powershell-modules/PSReadLine/2.4.5/net6plus/Microsoft.PowerShell.PSReadLine.Polyfiller.dll",
    "powershell-modules/PSReadLine/2.4.5/License.txt",
];

#[test]
fn portable_resource_copy_is_bounded_and_preserves_layout() {
    let temporary = tempfile::tempdir().unwrap();
    let source = temporary.path().join("source");
    let destination = temporary.path().join("destination");
    fs::create_dir_all(source.join("nested")).unwrap();
    fs::write(source.join("root.ps1"), b"root").unwrap();
    fs::write(source.join("nested").join("child.cmd"), b"child").unwrap();

    copy_bounded_resource_tree(&source, &destination, 2, 9).unwrap();
    assert_eq!(fs::read(destination.join("root.ps1")).unwrap(), b"root");
    assert_eq!(
        fs::read(destination.join("nested").join("child.cmd")).unwrap(),
        b"child"
    );

    let error =
        copy_bounded_resource_tree(&source, &temporary.path().join("too-small"), 1, 9)
            .unwrap_err();
    assert!(error.contains("file-count or byte ceiling"));
}

#[test]
fn only_published_portable_targets_have_a_receipt() {
    for target in [
        "x86_64-apple-darwin",
        "riscv64gc-unknown-linux-gnu",
        "linux",
    ] {
        let receipt = super::install_receipt::portable_receipt(target);
        assert!(receipt.is_err(), "{target}");
    }
}

#[test]
fn system_packages_say_which_package_they_are() {
    use super::install_receipt::{system_receipt, write_system_receipts};

    let output = tempfile::tempdir().unwrap();
    let target = "aarch64-unknown-linux-gnu";
    let written = write_system_receipts(output.path(), target).unwrap();
    for (path, format) in written.iter().zip(["deb", "rpm"]) {
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            format!(
                "{{\"schema\":1,\"package\":\"linux-{format}\",\"arch\":\"arm64\"}}\n"
            )
        );
    }
    for (format, target) in [
        ("msi", "x86_64-unknown-linux-gnu"),
        ("deb", "x86_64-pc-windows-msvc"),
        ("rpm", "riscv64gc-unknown-linux-gnu"),
    ] {
        assert!(system_receipt(format, target).is_err(), "{format} {target}");
    }
}

#[test]
fn portable_packages_preserve_all_runtime_binaries_and_target_names() {
    // Windows ships bsdtar with ZIP support; GNU tar uses tar.gz here.
    let native_extension = if cfg!(windows) { "zip" } else { "tar.gz" };
    for (target, extension, suffix) in [
        ("x86_64-pc-windows-msvc", native_extension, ".exe"),
        ("aarch64-pc-windows-msvc", "tar.gz", ".exe"),
        ("x86_64-unknown-linux-gnu", "tar.gz", ""),
        ("aarch64-unknown-linux-gnu", native_extension, ""),
    ] {
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("release inputs");
        let output = temporary.path().join("package output");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&output).unwrap();
        let names = [
            "automexia",
            "amx",
            "automexia-suggestion-helper",
            "automexia-ssh-helper",
            "automexia-update-helper",
        ];
        for name in names {
            let path = source.join(format!("{name}{suffix}"));
            fs::write(&path, name).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        if target.contains("windows") {
            for relative in WINDOWS_VENDOR_FILES {
                let asset = source.join(relative);
                fs::create_dir_all(asset.parent().unwrap()).unwrap();
                fs::write(asset, relative.as_bytes()).unwrap();
            }
        }
        let identity = product_identity().unwrap();
        portable_archive(
            &identity,
            target,
            &source.join(format!("automexia{suffix}")),
            &output,
            extension,
        )
        .unwrap();
        let archive = output.join(format!(
            "{}-{}-{target}.{extension}",
            identity.package_name, identity.version
        ));
        let extracted = temporary.path().join("extracted");
        fs::create_dir_all(&extracted).unwrap();
        assert!(Command::new("tar")
            .arg("-xf")
            .arg(archive)
            .arg("-C")
            .arg(&extracted)
            .status()
            .unwrap()
            .success());
        if target.contains("windows") {
            for relative in WINDOWS_VENDOR_FILES {
                assert_eq!(
                    fs::read(extracted.join(relative)).unwrap(),
                    relative.as_bytes()
                );
            }
            assert!(!extracted.join("OpenConsole.exe").exists());
        }
        // The library an installed copy updates with has to read the receipt.
        let receipt = fs::read(extracted.join(automexia_update::RECEIPT_FILE)).unwrap();
        let arch = if target.starts_with("x86_64") {
            automexia_update::Arch::X64
        } else {
            automexia_update::Arch::Arm64
        };
        let package = if target.contains("windows") {
            automexia_update::Package::WindowsPortable(arch)
        } else {
            automexia_update::Package::LinuxPortable(arch)
        };
        assert_eq!(automexia_update::parse_receipt(&receipt), Ok(package));
        for name in names {
            let path = extracted.join(format!("{name}{suffix}"));
            assert_eq!(
                fs::read(&path).unwrap(),
                name.as_bytes(),
                "{target}: {name} must retain the exact supplied bytes"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    fs::metadata(path).unwrap().permissions().mode() & 0o777,
                    0o755
                );
            }
        }
    }
}

#[test]
fn portable_packages_reject_missing_vendor_runtime_before_replacing_staging() {
    for missing in WINDOWS_VENDOR_FILES {
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("release");
        let output = temporary.path().join("packages");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(output.join("portable")).unwrap();
        let retained = output.join("portable/retained.txt");
        fs::write(&retained, b"previous package").unwrap();
        for relative in [
            "automexia.exe",
            "amx.exe",
            "automexia-suggestion-helper.exe",
            "automexia-ssh-helper.exe",
            "automexia-update-helper.exe",
        ]
        .into_iter()
        .chain(WINDOWS_VENDOR_FILES)
        {
            if relative != missing {
                let asset = source.join(relative);
                fs::create_dir_all(asset.parent().unwrap()).unwrap();
                fs::write(asset, relative.as_bytes()).unwrap();
            }
        }
        assert!(portable_archive(
            &product_identity().unwrap(),
            "x86_64-pc-windows-msvc",
            &source.join("automexia.exe"),
            &output,
            "zip"
        )
        .is_err());
        assert_eq!(fs::read(retained).unwrap(), b"previous package");
    }
}

#[test]
fn portable_packages_reject_missing_companions_before_replacing_staging() {
    for missing in [
        "amx.exe",
        "automexia-suggestion-helper.exe",
        "automexia-ssh-helper.exe",
        "automexia-update-helper.exe",
    ] {
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("release");
        let output = temporary.path().join("packages");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(output.join("portable")).unwrap();
        let retained = output.join("portable/retained.txt");
        fs::write(&retained, b"previous package").unwrap();
        for name in [
            "automexia.exe",
            "amx.exe",
            "automexia-suggestion-helper.exe",
            "automexia-ssh-helper.exe",
            "automexia-update-helper.exe",
        ] {
            if name != missing {
                fs::write(source.join(name), name).unwrap();
            }
        }
        assert!(portable_archive(
            &product_identity().unwrap(),
            "x86_64-pc-windows-msvc",
            &source.join("automexia.exe"),
            &output,
            "zip",
        )
        .is_err());
        assert_eq!(fs::read(retained).unwrap(), b"previous package");
    }
}

#[test]
fn portable_archive_bytes_ignore_input_mtimes() {
    let temporary = tempfile::tempdir().unwrap();
    let source = temporary.path().join("inputs");
    let output = temporary.path().join("packages");
    fs::create_dir_all(&source).unwrap();
    fs::create_dir_all(&output).unwrap();
    for name in [
        "automexia",
        "amx",
        "automexia-suggestion-helper",
        "automexia-ssh-helper",
        "automexia-update-helper",
    ] {
        fs::write(source.join(name), b"unchanged fixture bytes").unwrap();
    }
    let identity = product_identity().unwrap();
    let archive = output.join(format!(
        "{}-{}-x86_64-unknown-linux-gnu.tar.gz",
        identity.package_name, identity.version
    ));
    portable_archive(
        &identity,
        "x86_64-unknown-linux-gnu",
        &source.join("automexia"),
        &output,
        "tar.gz",
    )
    .unwrap();
    let first = fs::read(&archive).unwrap();
    // Real wall-clock staging timestamps changed the previous tar writer even
    // when all bytes were identical. Cross the whole-second timestamp boundary.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    portable_archive(
        &identity,
        "x86_64-unknown-linux-gnu",
        &source.join("automexia"),
        &output,
        "tar.gz",
    )
    .unwrap();
    let second = fs::read(&archive).unwrap();
    assert!(
        first == second,
        "identical release payloads produced different archive bytes"
    );
}
