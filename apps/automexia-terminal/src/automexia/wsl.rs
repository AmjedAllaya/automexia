//! Windows WSL inventory adapter. Call only from a cancellable background worker.

pub mod keep_warm;
#[cfg(windows)]
pub mod setup;
pub mod startup;

/// A distribution name Automexia may pass to `wsl.exe --distribution`.
pub(crate) fn valid_distribution_name(name: &str) -> bool {
    name.len() <= 96
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
        })
}
#[cfg(windows)]
#[derive(Default)]
struct InventoryOwner {
    // An incomplete-retirement error owns the exact child/job handles. Keep it
    // across window closure and refuse replacement queries until cleanup passes.
    failure: Option<std::io::Error>,
}

#[cfg(windows)]
impl InventoryOwner {
    fn admit(&mut self) -> Result<(), &'static str> {
        use super::cli_process::{retirement_incomplete, retry_retirement};
        if let Some(error) = &self.failure {
            if retirement_incomplete(error)
                && !matches!(retry_retirement(error), Ok(true))
            {
                return Err(
                    "The previous WSL check is still stopping. Wait before retrying.",
                );
            }
        }
        self.failure = None;
        Ok(())
    }

    fn finish(
        &mut self,
        result: std::io::Result<super::cli_process::Captured>,
    ) -> Result<super::cli_process::Captured, &'static str> {
        result.map_err(|error| {
            self.failure = Some(error);
            "WSL did not answer within its limits, or cleanup failed. Run `wsl --list --verbose`, then retry."
        })
    }
}

/// Whether Windows lists a default distribution. It starts nothing, unlike
/// `wsl.exe`, which offers to install WSL on a PC without one.
#[cfg(windows)]
pub(crate) fn default_distribution_registered() -> bool {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ,
    };
    let wide = |value: &str| value.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Lxss");
    let name = wide("DefaultDistribution");
    let mut value = [0u16; 64];
    let mut bytes = std::mem::size_of_val(&value) as u32;
    // SAFETY: predefined read-only hive, NUL-terminated constant names,
    // and a live aligned buffer whose byte capacity is passed to
    // RegGetValueW.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    // One character and its terminator; the identifier itself is unused.
    result == ERROR_SUCCESS && bytes >= 4
}

/// One bounded `wsl.exe` query: whether it succeeded, and what it printed. A
/// background worker is the only caller.
#[cfg(windows)]
pub(crate) fn query(
    program: &std::path::Path,
    arguments: &[&str],
) -> Result<(bool, Vec<u8>), &'static str> {
    use super::cli_process::{capture_background, Limits};
    static OWNER: std::sync::Mutex<InventoryOwner> =
        std::sync::Mutex::new(InventoryOwner { failure: None });
    let mut owner = OWNER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    owner.admit()?;
    let mut command = std::process::Command::new(program);
    command.args(arguments);
    let output = owner.finish(capture_background(
        command,
        Limits {
            timeout: std::time::Duration::from_secs(5),
            stdout: 65536,
            stderr: 4096,
        },
        || false,
    ))?;
    Ok((output.status.success(), output.stdout))
}

#[cfg(windows)]
pub fn validate_distribution(
    program: &str,
    distro: &str,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<(), &'static str> {
    use super::cli_process::{capture_background, Limits};
    use std::{process::Command, sync::atomic::Ordering, time::Duration};
    // One app-wide process slot also bounds retained cleanup failures. Try-lock
    // fails promptly under contention; input/render never calls this adapter.
    static OWNER: std::sync::Mutex<InventoryOwner> =
        std::sync::Mutex::new(InventoryOwner { failure: None });
    let mut owner = OWNER
        .try_lock()
        .map_err(|_| "Another WSL check is running. Retry shortly.")?;
    if cancelled.load(Ordering::Acquire) {
        return Err("The WSL check was cancelled.");
    }
    owner.admit()?;
    let mut command = Command::new(program);
    command.args(["--list", "--quiet"]);
    // The existing process owner bounds both pipes, cancellation and cleanup.
    // This query never terminates a distro or another terminal's processes.
    let output = owner.finish(capture_background(
        command,
        Limits {
            timeout: Duration::from_secs(3),
            stdout: 65536,
            stderr: 4096,
        },
        || cancelled.load(Ordering::Acquire),
    ))?;
    if !output.status.success() {
        return Err(
            "WSL could not list distributions. Run `wsl --list --verbose`, then retry.",
        );
    }
    if inventory_contains(&output.stdout, distro)? {
        Ok(())
    } else {
        Err("The selected WSL distribution is unavailable. Restore it before cloning this session.")
    }
}

fn inventory_contains(bytes: &[u8], distro: &str) -> Result<bool, &'static str> {
    let decoded = decode_inventory(bytes)?;
    Ok(decoded
        .trim_start_matches('\u{feff}')
        .lines()
        .map(|line| line.trim().trim_start_matches('*').trim())
        .any(|installed| installed.eq_ignore_ascii_case(distro)))
}

/// The distribution that `wsl.exe --list --verbose` marks with `*` as WSL's
/// default. Windows reports this, never the distribution's own shell, so it is
/// a trustworthy host selection when several distributions are registered.
/// None when no row, or more than one row, carries the marker. A marked row
/// whose name Automexia would not pass back to `wsl.exe` is an error.
fn default_distribution(bytes: &[u8]) -> Result<Option<String>, &'static str> {
    let decoded = decode_inventory(bytes)?;
    let mut marked = decoded
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix('*'));
    let (Some(row), None) = (marked.next(), marked.next()) else {
        return Ok(None);
    };
    match row.split_whitespace().next() {
        Some(name) if valid_distribution_name(name) => Ok(Some(name.to_owned())),
        _ => Err("WSL returned an invalid distribution list."),
    }
}

pub(crate) fn decode_inventory(bytes: &[u8]) -> Result<String, &'static str> {
    let invalid = "WSL returned an invalid distribution list.";
    if bytes.len() > 65536 {
        return Err(invalid);
    }
    if bytes.contains(&0) || bytes.starts_with(&[0xff, 0xfe]) {
        if !bytes.len().is_multiple_of(2) {
            return Err(invalid);
        }
        let words: Vec<_> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16(&words).map_err(|_| invalid)
    } else {
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_is_exact_bounded_and_strictly_decoded() {
        let text = "\u{feff}* Fixture\r\nOther\r\n";
        let utf16: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        for bytes in [text.as_bytes(), &utf16] {
            assert_eq!(inventory_contains(bytes, "fixture"), Ok(true));
            assert_eq!(inventory_contains(bytes, "Fix"), Ok(false));
        }
        assert!(inventory_contains(&[0xff, 0xfe, 0], "Fixture").is_err());
        assert!(inventory_contains(&[0xff], "Fixture").is_err());
        assert!(inventory_contains(&vec![b'x'; 65537], "Fixture").is_err());
    }

    #[test]
    fn default_distribution_is_the_one_row_windows_marks_even_with_several_registered() {
        // Docker Desktop registers its own distributions beside the person's.
        let list = "\u{feff}  NAME              STATE           VERSION\r\n\
                    * Ubuntu-24.04      Running         2\r\n  \
                    docker-desktop    Stopped         2\r\n";
        let utf16: Vec<_> = list.encode_utf16().flat_map(u16::to_le_bytes).collect();
        for bytes in [list.as_bytes(), &utf16] {
            assert_eq!(
                default_distribution(bytes).unwrap().as_deref(),
                Some("Ubuntu-24.04")
            );
        }
        // A localized header and a marked row listed after another distribution.
        let localized =
            "  NOM            ÉTAT            VERSION\r\n  Debian  Stopped  2\r\n\
                         * Ubuntu  Running  2\r\n";
        assert_eq!(
            default_distribution(localized.as_bytes())
                .unwrap()
                .as_deref(),
            Some("Ubuntu")
        );
    }

    #[test]
    fn default_distribution_refuses_to_guess_or_to_pass_on_unsafe_names() {
        for list in [
            "  NAME STATE VERSION\r\n  Ubuntu Running 2\r\n  Debian Stopped 2\r\n",
            "* Ubuntu Running 2\r\n* Debian Stopped 2\r\n",
            "",
        ] {
            assert_eq!(default_distribution(list.as_bytes()), Ok(None), "{list:?}");
        }
        for list in [
            "* --exec Running 2\r\n",
            "* ..\\evil Running 2\r\n",
            "*\r\n",
        ] {
            assert!(default_distribution(list.as_bytes()).is_err(), "{list:?}");
        }
        assert!(default_distribution(&[0xff, 0xfe, 0]).is_err());
        assert!(default_distribution(&vec![b'x'; 65537]).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn failed_query_retains_its_error_owner_until_a_retry() {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };
        #[derive(Debug)]
        struct OwnedFailure(Arc<AtomicBool>);
        impl std::fmt::Display for OwnedFailure {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("fixture")
            }
        }
        impl std::error::Error for OwnedFailure {}
        impl Drop for OwnedFailure {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let mut owner = InventoryOwner::default();
        assert!(owner
            .finish(Err(std::io::Error::other(OwnedFailure(dropped.clone()))))
            .is_err());
        assert!(!dropped.load(Ordering::Acquire));
        // Ordinary failures have no remaining child. The process owner's own
        // tests cover incomplete retirement and retry against pinned handles.
        owner.admit().unwrap();
        assert!(dropped.load(Ordering::Acquire));
    }
}
