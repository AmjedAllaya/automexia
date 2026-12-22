//! The update helper's executable. The network and the rules live in
//! `automexia-update-helper`; this crate only lends it private file storage.

#![forbid(unsafe_code)]

use automexia_terminal::automexia::update_staging::ThisCopy;

fn main() -> std::process::ExitCode {
    automexia_update_helper::run(std::env::args_os().skip(1), &ThisCopy::current())
}
