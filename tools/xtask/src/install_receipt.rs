//! What a package records about how it was delivered, so that an installed copy
//! knows which release file replaces it.

use std::{fs, path::Path};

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
    let arch = match target.split('-').next() {
        Some("x86_64") => Some("x64"),
        Some("aarch64") => Some("arm64"),
        _ => None,
    };
    let (Some(system), Some(arch)) = (system, arch) else {
        return Err(format!("no portable archive is published for {target}"));
    };
    Ok(format!(
        "{{\"schema\":1,\"package\":\"{system}-portable\",\"arch\":\"{arch}\"}}\n"
    ))
}
