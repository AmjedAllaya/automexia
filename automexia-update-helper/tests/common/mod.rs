//! A network held in memory.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;

use automexia_update_helper::{Fetch, FetchError};

#[derive(Default)]
pub struct Memory {
    pub files: HashMap<String, Result<Vec<u8>, FetchError>>,
    pub asked: RefCell<Vec<String>>,
}

impl Memory {
    pub fn serve(&mut self, url: &str, bytes: &[u8]) {
        self.files.insert(url.to_owned(), Ok(bytes.to_vec()));
    }

    pub fn fail(&mut self, url_end: &str, error: FetchError) {
        for (url, answer) in &mut self.files {
            if url.ends_with(url_end) {
                *answer = Err(error);
            }
        }
    }

    fn body(&self, url: &str, limit: u64) -> Result<Vec<u8>, FetchError> {
        self.asked.borrow_mut().push(url.to_owned());
        let body = self
            .files
            .get(url)
            .cloned()
            .unwrap_or(Err(FetchError::Status(404)))?;
        if body.len() as u64 > limit {
            return Err(FetchError::TooLarge);
        }
        Ok(body)
    }
}

impl Fetch for Memory {
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, FetchError> {
        self.body(url, limit as u64)
    }

    fn download(
        &self,
        url: &str,
        limit: u64,
        sink: &mut dyn Write,
    ) -> Result<(), FetchError> {
        // In pieces, as a real connection delivers it.
        for piece in self.body(url, limit)?.chunks(5) {
            sink.write_all(piece).map_err(|_| FetchError::Storage)?;
        }
        Ok(())
    }
}
