//! The process that holds a Unix terminal, for close warnings.

use crate::foreground::{is_named, is_shell, program_name, Foreground};
#[cfg(target_os = "macos")]
use std::mem::MaybeUninit;
use std::os::fd::RawFd;

/// What closing this terminal would interrupt. Call it for a user's close
/// request only: it reads process information from the system.
pub fn foreground(main_fd: RawFd, shell_pid: u32) -> Foreground {
    let spawned = shell_pid as libc::pid_t;
    if spawned <= 1 {
        return Foreground::Unknown;
    }
    // SAFETY: tcgetpgrp only reads kernel state for the given descriptor.
    let group = unsafe { libc::tcgetpgrp(main_fd) };
    let leader = (group > 0 && group != spawned)
        .then(|| process_entry(group))
        .flatten();
    classify_unix(
        spawned,
        group,
        process_entry(spawned).as_ref(),
        leader.as_ref(),
    )
}

#[cfg(not(target_os = "macos"))]
fn process_entry(pid: libc::pid_t) -> Option<UnixProcess> {
    #[cfg(not(target_os = "freebsd"))]
    let path = format!("/proc/{pid}/stat");
    #[cfg(target_os = "freebsd")]
    let path = format!("/compat/linux/proc/{pid}/stat");
    parse_stat(&std::fs::read(path).ok()?)
}

/// The name and parent in a `/proc/<pid>/stat` line. The name sits between the
/// first `(` and the last `)` and may hold either character itself.
#[cfg(not(target_os = "macos"))]
fn parse_stat(line: &[u8]) -> Option<UnixProcess> {
    let open = line.iter().position(|&byte| byte == b'(')?;
    let close = line.iter().rposition(|&byte| byte == b')')?;
    let name = String::from_utf8_lossy(line.get(open + 1..close)?).into_owned();
    let mut fields = std::str::from_utf8(line.get(close + 1..)?)
        .ok()?
        .split_ascii_whitespace();
    let _state = fields.next()?;
    let parent = fields.next()?.parse().ok()?;
    Some(UnixProcess { parent, name })
}

#[cfg(target_os = "macos")]
fn process_entry(pid: libc::pid_t) -> Option<UnixProcess> {
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: libproc writes at most `size` bytes into this zeroed record.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if written != size {
        return None;
    }
    // SAFETY: every byte was initialized, by zeroing and then by libproc.
    let info = unsafe { info.assume_init() };
    let text = |bytes: &[libc::c_char]| {
        let bytes: Vec<u8> = bytes
            .iter()
            .take_while(|&&byte| byte != 0)
            .map(|&byte| byte as u8)
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    // `pbi_name` holds more than `pbi_comm` but may be empty.
    let mut name = text(&info.pbi_name);
    if name.is_empty() {
        name = text(&info.pbi_comm);
    }
    Some(UnixProcess {
        parent: info.pbi_ppid as i32,
        name,
    })
}

/// One Unix process, as much of it as the classification needs.
struct UnixProcess {
    parent: i32,
    name: String,
}

/// Decide from the terminal's foreground process group. `spawned` is the
/// program the terminal started and `leader` the group's first process; either
/// is `None` when the system will not describe it.
fn classify_unix(
    spawned_pid: i32,
    group: i32,
    spawned: Option<&UnixProcess>,
    leader: Option<&UnixProcess>,
) -> Foreground {
    // A group of zero is one this process cannot see, as inside a sandbox.
    if spawned_pid <= 1 || group <= 0 {
        return Foreground::Unknown;
    }
    if group == spawned_pid {
        return match spawned {
            None => Foreground::Unknown,
            // The real shell is on the host, out of sight.
            Some(process) if is_named(&process.name, "flatpak-spawn") => {
                Foreground::Unknown
            }
            // `login` holds the terminal only until its shell takes it.
            Some(process)
                if is_shell(&process.name) || is_named(&process.name, "login") =>
            {
                Foreground::Shell
            }
            // Something other than a shell was started directly.
            Some(process) => Foreground::Program(program_name(&process.name).to_owned()),
        };
    }
    let Some(leader) = leader else {
        // A pipeline outlives its first program.
        return Foreground::Program(String::new());
    };
    // macOS starts the login shell as a child of `login`, which runs as root
    // and may not be describable.
    if leader.parent == spawned_pid
        && is_shell(&leader.name)
        && spawned.is_none_or(|process| is_named(&process.name, "login"))
    {
        return Foreground::Shell;
    }
    Foreground::Program(program_name(&leader.name).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unix(parent: i32, name: &str) -> UnixProcess {
        UnixProcess {
            parent,
            name: name.to_owned(),
        }
    }

    fn program(name: &str) -> Foreground {
        Foreground::Program(name.to_owned())
    }

    #[test]
    fn a_shell_holding_its_own_terminal_is_idle() {
        let shell = unix(1, "zsh");
        assert_eq!(classify_unix(40, 40, Some(&shell), None), Foreground::Shell);
        // A program started directly, as a profile may do, is the work itself.
        let ssh = unix(1, "ssh");
        assert_eq!(classify_unix(40, 40, Some(&ssh), None), program("ssh"));
    }

    #[test]
    fn a_job_in_the_foreground_is_running() {
        let shell = unix(1, "bash");
        let editor = unix(40, "vim");
        assert_eq!(
            classify_unix(40, 57, Some(&shell), Some(&editor)),
            program("vim")
        );
        // A second shell started from the first is a program too.
        let nested = unix(40, "bash");
        assert_eq!(
            classify_unix(40, 57, Some(&shell), Some(&nested)),
            program("bash")
        );
        // The first program of a pipeline has exited; the rest still runs.
        assert_eq!(classify_unix(40, 57, Some(&shell), None), program(""));
    }

    #[test]
    fn a_login_shell_is_the_shell() {
        let login = unix(1, "login");
        let shell = unix(40, "zsh");
        for spawned in [Some(&login), None] {
            assert_eq!(
                classify_unix(40, 41, spawned, Some(&shell)),
                Foreground::Shell
            );
        }
        let top = unix(41, "top");
        assert_eq!(
            classify_unix(40, 90, Some(&login), Some(&top)),
            program("top")
        );
        assert_eq!(classify_unix(40, 40, Some(&login), None), Foreground::Shell);
    }

    #[test]
    fn what_cannot_be_seen_is_unknown() {
        let bridge = unix(1, "flatpak-spawn");
        assert_eq!(
            classify_unix(40, 40, Some(&bridge), None),
            Foreground::Unknown
        );
        assert_eq!(classify_unix(40, 0, None, None), Foreground::Unknown);
        assert_eq!(classify_unix(40, -1, None, None), Foreground::Unknown);
        assert_eq!(classify_unix(40, 40, None, None), Foreground::Unknown);
        // Placeholder identifiers of a session that never started.
        for spawned in [0, 1] {
            assert_eq!(classify_unix(spawned, 40, None, None), Foreground::Unknown);
        }
    }
}
