//! The update helper's executable. All of it lives in `automexia-update-helper`.

#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    automexia_update_helper::run(std::env::args_os().skip(1))
}
