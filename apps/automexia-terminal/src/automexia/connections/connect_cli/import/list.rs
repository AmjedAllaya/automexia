//! A list of servers on the standard input, such as another tool prints it.
//!
//! Each line is what `amx connect add` takes: a name and an address, or a whole
//! `ssh` command. Empty lines and lines that start with `#` are skipped.
use super::super::{read_server, split_words, ConnectError};
use super::{ImportError, Machine, Reading};
use std::io::Read;

const MAX_LIST_BYTES: u64 = 1024 * 1024;
/// Lines named in a message before the rest is only counted.
const MAX_LINES_SHOWN: usize = 8;

pub(super) fn read(input: impl Read) -> Result<Reading, ImportError> {
    let mut text = Vec::new();
    input
        .take(MAX_LIST_BYTES + 1)
        .read_to_end(&mut text)
        .map_err(|_| ImportError::ListUnreadable)?;
    if text.len() as u64 > MAX_LIST_BYTES {
        return Err(ImportError::ListTooLong);
    }
    let text = String::from_utf8(text).map_err(|_| ImportError::ListUnreadable)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut reading = Reading::default();
    let mut bad = 0_usize;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match machine(line) {
            Ok(machine) => reading.machines.push(machine),
            Err(error) => {
                bad += 1;
                if bad <= MAX_LINES_SHOWN {
                    reading
                        .notes
                        .push(format!("Line {} was skipped: {error}", index + 1));
                }
            }
        }
    }
    if bad > MAX_LINES_SHOWN {
        reading.notes.push(format!(
            "{} more lines were skipped.",
            bad - MAX_LINES_SHOWN
        ));
    }
    Ok(reading)
}

fn machine(line: &str) -> Result<Machine, ConnectError> {
    let (name, line) = read_server(&split_words(line)?)?;
    Ok(Machine {
        key: name.clone().unwrap_or_else(|| line.host.clone()),
        fallback_name: line.host.clone(),
        name,
        line,
        usual_user: None,
        tags: Vec::new(),
    })
}
