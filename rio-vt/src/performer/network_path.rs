//! Which paths leave this computer when Windows reads them.

/// Whether looking at `path` on Windows would contact another computer and send
/// it the user's sign-in.
///
/// Two leading separators, in either spelling, name a network share or a device,
/// and `\??\` hands the rest to the NT object manager, `UNC` included. The
/// `wsl.localhost` and `wsl$` shares stay on this machine.
///
/// This reads only the text. Elsewhere than on Windows such a path is an
/// ordinary local one, so callers apply the answer there only.
pub fn names_another_machine(path: &str) -> bool {
    match path.as_bytes() {
        [b'/' | b'\\', b'?', b'?', ..] => true,
        [b'/' | b'\\', b'/' | b'\\', ..] => {
            !path[2..].split(['/', '\\']).next().is_some_and(|server| {
                server.eq_ignore_ascii_case("wsl.localhost")
                    || server.eq_ignore_ascii_case("wsl$")
            })
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::names_another_machine;

    #[test]
    fn only_the_wsl_share_is_a_network_path_that_may_be_read() {
        for path in [
            r"\\server\share\a",
            "//server/share/a",
            r"\/server\a",
            r"/\server/a",
            r"\\?\C:\a",
            r"\\?\UNC\server\share\a",
            r"\\.\pipe\a",
            r"\??\UNC\server\share\a",
            "/??/UNC/server/share/a",
            "///server/share",
            r"\\wsl.localhost.example\share",
        ] {
            assert!(names_another_machine(path), "{path}");
        }
        for path in [
            r"\\wsl.localhost\Example\a",
            "//wsl.localhost/Example/a",
            r"\\WSL$\Example\a",
            r"C:\a",
            "C:/a",
            r"\a",
            "/home/a",
            "a",
            "",
        ] {
            assert!(!names_another_machine(path), "{path}");
        }
    }
}
