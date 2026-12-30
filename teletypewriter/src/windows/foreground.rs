//! The programs below a ConPTY's first process, for close warnings.

use crate::foreground::{is_named, is_shell, program_name, Foreground};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::{FILETIME, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
    TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// What closing this terminal would interrupt. Call it for a user's close
/// request only: it takes a snapshot of the system's processes.
pub fn foreground(shell_pid: u32) -> Foreground {
    if shell_pid == 0 {
        return Foreground::Unknown;
    }
    let Some(processes) = snapshot() else {
        return Foreground::Unknown;
    };
    classify_windows(&processes, shell_pid, &mut |parent, child| {
        // A child cannot be older than its parent. A time this process may not
        // read, as of an elevated child, leaves the relationship standing.
        match (created(parent.pid), created(child.pid)) {
            (Some(parent), Some(child)) => child >= parent,
            _ => true,
        }
    })
}

fn snapshot() -> Option<Vec<WindowsProcess>> {
    // SAFETY: the call takes no pointers and returns a handle or an error value.
    let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: the snapshot is a unique handle that this function now owns.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut processes = Vec::new();
    // SAFETY: the snapshot is live and `entry` records its own size.
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
    while more != 0 {
        let length = entry
            .szExeFile
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(entry.szExeFile.len());
        processes.push(WindowsProcess {
            pid: entry.th32ProcessID,
            parent: entry.th32ParentProcessID,
            name: String::from_utf16_lossy(&entry.szExeFile[..length]),
        });
        // SAFETY: as above; the call overwrites the same initialized record.
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
    }
    Some(processes)
}

/// When a process started, as a single comparable number.
fn created(pid: u32) -> Option<u64> {
    // SAFETY: the call takes no pointers and returns a handle or null.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    // SAFETY: the handle is unique and owned from here on.
    let process = unsafe { OwnedHandle::from_raw_handle(handle) };
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: all four records are writable for the duration of the call.
    let read = unsafe {
        GetProcessTimes(
            process.as_raw_handle(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    (read != 0).then(|| {
        u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime)
    })
}

/// One Windows process from a system snapshot.
#[derive(Debug)]
struct WindowsProcess {
    pid: u32,
    parent: u32,
    name: String,
}

/// Programs that carry a console or a WSL session and are never themselves the
/// work a person would lose.
const PLUMBING: &[&str] = &["conhost", "openconsole", "wslhost", "wslrelay"];

/// Programs whose work runs inside Linux, where Windows cannot see it.
const WSL_ENTRIES: &[&str] = &["wsl", "ubuntu", "debian", "kali", "archlinux"];

const MAX_DEPTH: usize = 8;

/// Decide from the processes below the one the terminal started. Closing the
/// terminal ends all of them. `started_by` says whether a child really was
/// started by that parent, since Windows reuses process identifiers.
fn classify_windows(
    processes: &[WindowsProcess],
    spawned_pid: u32,
    started_by: &mut dyn FnMut(&WindowsProcess, &WindowsProcess) -> bool,
) -> Foreground {
    let Some(spawned) = processes.iter().find(|process| process.pid == spawned_pid)
    else {
        return Foreground::Unknown;
    };
    let name = program_name(&spawned.name);
    if WSL_ENTRIES.iter().any(|entry| {
        name.to_ascii_lowercase()
            .strip_prefix(entry)
            // `ubuntu2404` is a distribution's own launcher.
            .is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
    }) {
        return Foreground::Unknown;
    }
    if !is_shell(&spawned.name) {
        return Foreground::Program(name.to_owned());
    }
    running_below(processes, spawned, started_by, 0)
        .map_or(Foreground::Shell, Foreground::Program)
}

fn running_below(
    processes: &[WindowsProcess],
    parent: &WindowsProcess,
    started_by: &mut dyn FnMut(&WindowsProcess, &WindowsProcess) -> bool,
    depth: usize,
) -> Option<String> {
    if depth >= MAX_DEPTH {
        return None;
    }
    for child in processes
        .iter()
        .filter(|child| child.parent == parent.pid && child.pid != parent.pid)
    {
        let name = program_name(&child.name);
        if PLUMBING
            .iter()
            .any(|entry| name.eq_ignore_ascii_case(entry))
        {
            continue;
        }
        // Git Bash and other launchers start a second copy of themselves, and
        // the legacy `bash.exe` starts `wsl.exe`. Look through both.
        if name.eq_ignore_ascii_case(program_name(&parent.name))
            || (is_named(&parent.name, "bash") && name.eq_ignore_ascii_case("wsl"))
        {
            if let Some(found) = running_below(processes, child, started_by, depth + 1) {
                return Some(found);
            }
            continue;
        }
        if started_by(parent, child) {
            return Some(name.to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{create_pty, ProcessReadWrite};
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    /// Wait for the answer while draining the pseudoconsole, which would
    /// otherwise stop the shell once its output buffer filled.
    fn wait_for(pty: &mut crate::Pty, shell: u32, wanted: &str) -> Foreground {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut output = [0; 4096];
        loop {
            let _ = pty.reader().read(&mut output);
            let found = foreground(shell);
            let matched = match &found {
                Foreground::Shell => wanted.is_empty(),
                Foreground::Program(name) => name.eq_ignore_ascii_case(wanted),
                Foreground::Unknown => false,
            };
            if matched || Instant::now() >= deadline {
                return found;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_command_prompt_is_busy_while_a_program_runs() {
        let mut pty = create_pty(
            Some("cmd.exe"),
            vec!["/d".into(), "/q".into()],
            &None,
            None,
            80,
            24,
        )
        .expect("ConPTY command prompt should start");
        let shell = pty.child_watcher().pid().expect("shell pid").get();
        assert_eq!(wait_for(&mut pty, shell, ""), Foreground::Shell);

        pty.writer().write_all(b"ping -n 8 127.0.0.1\r").unwrap();
        let busy = wait_for(&mut pty, shell, "ping");
        assert!(
            matches!(&busy, Foreground::Program(name) if name.eq_ignore_ascii_case("ping")),
            "{busy:?}"
        );
    }

    fn program(name: &str) -> Foreground {
        Foreground::Program(name.to_owned())
    }

    fn windows(tree: &[(u32, u32, &str)]) -> Vec<WindowsProcess> {
        tree.iter()
            .map(|&(pid, parent, name)| WindowsProcess {
                pid,
                parent,
                name: name.to_owned(),
            })
            .collect()
    }

    fn classify(tree: &[(u32, u32, &str)], spawned: u32) -> Foreground {
        classify_windows(&windows(tree), spawned, &mut |_, child| {
            child.name != "earlier.exe"
        })
    }

    #[test]
    fn a_windows_shell_is_busy_only_with_a_child() {
        let idle = [(10, 1, "pwsh.exe"), (11, 10, "conhost.exe")];
        assert_eq!(classify(&idle, 10), Foreground::Shell);
        assert_eq!(
            classify(&[(10, 1, "cmd.exe"), (11, 10, "ping.exe")], 10),
            program("ping")
        );
        // A process that only inherited a reused identifier is not a child.
        assert_eq!(
            classify(&[(10, 1, "cmd.exe"), (11, 10, "earlier.exe")], 10),
            Foreground::Shell
        );
        assert_eq!(
            classify(&[(10, 1, "powershell.exe"), (11, 10, "wsl.exe")], 10),
            program("wsl")
        );
        // Another terminal's process is not this one's child.
        assert_eq!(
            classify(&[(10, 1, "cmd.exe"), (11, 99, "ping.exe")], 10),
            Foreground::Shell
        );
    }

    #[test]
    fn a_windows_launcher_is_looked_through() {
        let git_bash = [(10, 1, "bash.exe"), (11, 10, "bash.exe")];
        assert_eq!(classify(&git_bash, 10), Foreground::Shell);
        let busy = [
            (10, 1, "bash.exe"),
            (11, 10, "bash.exe"),
            (12, 11, "sleep.exe"),
        ];
        assert_eq!(classify(&busy, 10), program("sleep"));
        assert_eq!(
            classify(&[(10, 1, "bash.exe"), (11, 10, "wsl.exe")], 10),
            Foreground::Shell
        );
    }

    #[test]
    fn a_windows_program_and_wsl_are_told_apart() {
        assert_eq!(classify(&[(10, 1, "ssh.exe")], 10), program("ssh"));
        for entry in ["wsl.exe", "ubuntu2404.exe", "Debian.exe"] {
            assert_eq!(classify(&[(10, 1, entry)], 10), Foreground::Unknown);
        }
        assert_eq!(classify(&[(10, 1, "cmd.exe")], 77), Foreground::Unknown);
    }

    #[test]
    fn a_process_tree_that_loops_ends() {
        let cycle = [(10, 11, "bash.exe"), (11, 10, "bash.exe")];
        assert_eq!(classify(&cycle, 10), Foreground::Shell);
    }
}
