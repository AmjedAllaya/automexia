//! Finding the chats in what the user points at: an export file, the folder it
//! was unpacked to, or the downloaded archive itself.
//!
//! Lists are read one record at a time, so memory grows with the largest chat
//! and not with the size of the export.

use std::fmt;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use serde::de::value::MapAccessDeserializer;
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

use crate::formats::{self, Exchange, Record};
use crate::model::Chat;

/// Most bytes read of one export file, packed or not.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Most folder or archive entries looked at.
const MAX_ENTRIES: usize = 100_000;
/// How deep an unpacked export is searched.
const MAX_DEPTH: usize = 6;
/// Most Gemini prompts kept from one import.
const MAX_EXCHANGES: usize = 200_000;

const NOT_FOUND: &str = "no chat export was found. Expected conversations.json \
                         (ChatGPT, Claude) or the Gemini Apps activity JSON.";
const HTML_ONLY: &str = "this Gemini export is HTML. In Google Takeout, choose \
                         JSON as the format of My Activity and export again.";

/// Where the chats of an import go.
pub type Keep<'a> = dyn FnMut(Chat) -> Result<(), String> + 'a;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub chats: usize,
    /// Records that were not chats.
    pub skipped: usize,
}

struct Reading<'a, 'b> {
    keep: &'a mut Keep<'b>,
    exchanges: Vec<Exchange>,
    tally: Tally,
}

impl Reading<'_, '_> {
    fn record(&mut self, value: &Value) -> Result<(), String> {
        match formats::read(value) {
            Record::Chat(chat) => self.chat(chat)?,
            Record::Exchange(exchange) => {
                if self.exchanges.len() >= MAX_EXCHANGES {
                    return Err("the export holds too many prompts".to_owned());
                }
                self.exchanges.push(exchange);
            }
            Record::Other => self.tally.skipped += 1,
        }
        Ok(())
    }

    fn chat(&mut self, chat: Chat) -> Result<(), String> {
        self.tally.chats += 1;
        (self.keep)(chat)
    }

    fn stream(&mut self, name: &str, source: impl Read) -> Result<(), String> {
        let reader = BufReader::new(source.take(MAX_FILE_BYTES));
        let mut json = serde_json::Deserializer::from_reader(reader);
        json.deserialize_any(Records(self))
            .and_then(|()| json.end())
            .map_err(|error| format!("{name} could not be read: {error}"))
    }

    fn finish(mut self) -> Result<Tally, String> {
        let exchanges = std::mem::take(&mut self.exchanges);
        for chat in formats::conversations(exchanges) {
            self.chat(chat)?;
        }
        Ok(self.tally)
    }
}

/// A list of records, or one record on its own.
struct Records<'r, 'a, 'b>(&'r mut Reading<'a, 'b>);

impl<'de> Visitor<'de> for Records<'_, '_, '_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a list of chats or one chat")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut records: A) -> Result<(), A::Error> {
        while let Some(record) = records.next_element::<Value>()? {
            self.0.record(&record).map_err(de::Error::custom)?;
        }
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, record: A) -> Result<(), A::Error> {
        let record = Value::deserialize(MapAccessDeserializer::new(record))?;
        self.0.record(&record).map_err(de::Error::custom)
    }
}

/// Whether a file of an unpacked or packed export may hold chats. Google names
/// its folders and files in the account's language, but keeps "Gemini".
fn may_hold_chats(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let conversations = name == "conversations.json"
        || (name.starts_with("conversations-") && name.ends_with(".json"));
    conversations || (path.contains("Gemini") && name.ends_with(".json"))
}

fn is_gemini_page(path: &str) -> bool {
    path.contains("Gemini") && path.ends_with(".html")
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

/// Read every chat at `path` into `keep`.
pub fn read(path: &Path, keep: &mut Keep<'_>) -> Result<Tally, String> {
    let mut reading = Reading {
        keep,
        exchanges: Vec::new(),
        tally: Tally::default(),
    };
    let about = fs::metadata(path)
        .map_err(|error| format!("{} cannot be opened: {error}", shown(path)))?;
    if about.is_dir() {
        folder(&mut reading, path)?;
    } else if about.is_file() {
        file(&mut reading, path)?;
    } else {
        return Err(format!("{} is not a file or a folder", shown(path)));
    }
    let tally = reading.finish()?;
    if tally.chats == 0 {
        return Err(NOT_FOUND.to_owned());
    }
    Ok(tally)
}

fn open(path: &Path) -> Result<File, String> {
    File::open(path).map_err(|error| format!("{} cannot be opened: {error}", shown(path)))
}

fn file(reading: &mut Reading<'_, '_>, path: &Path) -> Result<(), String> {
    let mut start = [0_u8; 4];
    let read = open(path)?.read(&mut start).unwrap_or(0);
    if read == start.len() && start == *b"PK\x03\x04" {
        archive(reading, path)
    } else {
        reading.stream(&shown(path), open(path)?)
    }
}

fn archive(reading: &mut Reading<'_, '_>, path: &Path) -> Result<(), String> {
    let broken = |error| format!("{} is not a readable archive: {error}", shown(path));
    let mut archive =
        zip::ZipArchive::new(BufReader::new(open(path)?)).map_err(broken)?;
    let mut found = false;
    let mut pages = false;
    for index in 0..archive.len().min(MAX_ENTRIES) {
        let entry = archive.by_index(index).map_err(broken)?;
        // A name that is not text is not one of an export's files.
        let Ok(name) = entry.name().map(std::borrow::Cow::into_owned) else {
            continue;
        };
        pages |= is_gemini_page(&name);
        if entry.is_file() && may_hold_chats(&name) {
            found = true;
            reading.stream(&name, entry)?;
        }
    }
    missing(found, pages)
}

fn missing(found: bool, pages: bool) -> Result<(), String> {
    match (found, pages) {
        (true, _) => Ok(()),
        (false, true) => Err(HTML_ONLY.to_owned()),
        (false, false) => Err(NOT_FOUND.to_owned()),
    }
}

fn folder(reading: &mut Reading<'_, '_>, root: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    let mut pages = false;
    let mut folders = vec![(root.to_path_buf(), 0)];
    let mut seen = 0_usize;
    while let Some((folder, depth)) = folders.pop() {
        let entries = fs::read_dir(&folder)
            .map_err(|error| format!("{} cannot be read: {error}", shown(&folder)))?;
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                return Err(format!("{} holds too many files", shown(root)));
            }
            // Links are not followed, so the search stays inside the folder.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path: PathBuf = entry.path();
            let name = path.strip_prefix(root).map(shown).unwrap_or_default();
            if kind.is_dir() && depth < MAX_DEPTH {
                folders.push((path, depth + 1));
            } else if kind.is_file() {
                pages |= is_gemini_page(&name);
                if may_hold_chats(&name) {
                    files.push(path);
                }
            }
        }
    }
    files.sort();
    missing(!files.is_empty(), pages)?;
    for path in files {
        reading.stream(&shown(&path), open(&path)?)?;
    }
    Ok(())
}
