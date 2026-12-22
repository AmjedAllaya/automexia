//! What a package records about how it was delivered, so that an installed copy
//! knows which release file replaces it.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::TaskResult;

/// Writes the receipt of the portable archive built for `target` into `staging`.
pub(super) fn write_portable_receipt(staging: &Path, target: &str) -> TaskResult<()> {
    fs::write(
        staging.join("install-receipt.json"),
        portable_receipt(target)?,
    )
    .map_err(|error| format!("could not stage the install receipt: {error}"))
}

pub(super) fn portable_receipt(target: &str) -> TaskResult<String> {
    let system = ["windows", "linux"]
        .into_iter()
        .find(|system| target.split('-').any(|part| part == *system));
    let (Some(system), Some(arch)) = (system, arch(target)) else {
        return Err(format!("no portable archive is published for {target}"));
    };
    Ok(receipt(&format!("{system}-portable"), arch))
}

/// Writes the receipts of the DEB and the RPM built for `target` into `output`,
/// in that order.
pub(super) fn write_system_receipts(
    output: &Path,
    target: &str,
) -> TaskResult<[PathBuf; 2]> {
    let write = |format: &str| {
        let path = output.join(format!("install-receipt-{format}.json"));
        fs::write(&path, system_receipt(format, target)?)
            .map_err(|error| format!("could not stage the install receipt: {error}"))?;
        Ok::<_, String>(path)
    };
    Ok([write("deb")?, write("rpm")?])
}

pub(super) fn system_receipt(format: &str, target: &str) -> TaskResult<String> {
    match (format, arch(target)) {
        ("deb" | "rpm", Some(arch)) if target.split('-').any(|part| part == "linux") => {
            Ok(receipt(&format!("linux-{format}"), arch))
        }
        _ => Err(format!("no {format} package is published for {target}")),
    }
}

fn arch(target: &str) -> Option<&'static str> {
    match target.split('-').next() {
        Some("x86_64") => Some("x64"),
        Some("aarch64") => Some("arm64"),
        _ => None,
    }
}

fn receipt(package: &str, arch: &str) -> String {
    format!("{{\"schema\":1,\"package\":\"{package}\",\"arch\":\"{arch}\"}}\n")
}
