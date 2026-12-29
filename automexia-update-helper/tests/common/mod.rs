//! A network, a signed release and an installation held in memory.

// Each test program uses its own part of this.
#![allow(dead_code, reason = "each test binary uses only some of these helpers")]

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use automexia_update::discovery::{RELEASES_API_URL, SIGNED_FILES};
use automexia_update::{ReleaseKey, Version};
use automexia_update_helper::{
    DiskImages, Download, Elevated, Fetch, FetchError, Held, Installation, Proof, Stored,
    System,
};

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

// A tiny release of two portable archives, signed with a throwaway key that was
// discarded after signing.
pub const KEYS: &[ReleaseKey] = &[ReleaseKey {
    public_key: "RWQyENZxPTmnqLcw3y5tyNkyX/UMvzqNfM6aWr0kyeUyBU4s6TvYeznI",
    first_version: "1.0.0-alpha",
    last_version: None,
    revoked: false,
}];
pub const CHECKSUMS: &[u8] = include_bytes!("../fixtures/throwaway-release/SHA256SUMS");
pub const SIGNATURE: &[u8] =
    include_bytes!("../fixtures/throwaway-release/SHA256SUMS.minisig");
pub const MANIFEST: &[u8] =
    include_bytes!("../fixtures/throwaway-release/release-manifest.json");
pub const TAG: &str = "v1.2.3-alpha";
pub const TARBALL: &str = "automexia-1.2.3-alpha-linux-x64-portable.tar.gz";
pub const TARBALL_BYTES: &[u8] = include_bytes!(
    "../fixtures/throwaway-release/automexia-1.2.3-alpha-linux-x64-portable.tar.gz"
);
pub const ZIP: &str = "automexia-1.2.3-alpha-windows-x64-portable.zip";
pub const ZIP_BYTES: &[u8] = include_bytes!(
    "../fixtures/throwaway-release/automexia-1.2.3-alpha-windows-x64-portable.zip"
);
pub const MSI: &str = "automexia-1.2.3-alpha-windows-x64-installer.msi";
pub const MSI_BYTES: &[u8] = include_bytes!(
    "../fixtures/throwaway-release/automexia-1.2.3-alpha-windows-x64-installer.msi"
);
pub const DEB: &str = "automexia-1.2.3-alpha-linux-debian-ubuntu-x64.deb";
pub const DEB_BYTES: &[u8] = include_bytes!(
    "../fixtures/throwaway-release/automexia-1.2.3-alpha-linux-debian-ubuntu-x64.deb"
);
pub const DMG: &str = "automexia-1.2.3-alpha-macos-apple-silicon-and-intel.dmg";
pub const DMG_BYTES: &[u8] = include_bytes!(
    "../fixtures/throwaway-release/automexia-1.2.3-alpha-macos-apple-silicon-and-intel.dmg"
);
pub const NOTES: &[u8] = include_bytes!("../fixtures/throwaway-release/update-info.json");
/// The release before [`TAG`], signed by the same key, with its own notes.
pub const EARLIER_TAG: &str = "v1.2.2-alpha";
pub const EARLIER: [(&str, &[u8]); 4] = [
    (
        "SHA256SUMS",
        include_bytes!("../fixtures/throwaway-release/earlier/SHA256SUMS"),
    ),
    (
        "SHA256SUMS.minisig",
        include_bytes!("../fixtures/throwaway-release/earlier/SHA256SUMS.minisig"),
    ),
    (
        "release-manifest.json",
        include_bytes!("../fixtures/throwaway-release/earlier/release-manifest.json"),
    ),
    (
        "update-info.json",
        include_bytes!("../fixtures/throwaway-release/earlier/update-info.json"),
    ),
];
pub const DISK_IMAGE: &str = r#"{"schema":1,"package":"macos-dmg"}"#;
pub const PACKAGED: &str = r#"{"schema":1,"package":"linux-deb","arch":"x64"}"#;
pub const INSTALLER: &str = r#"{"schema":1,"package":"windows-msi","arch":"x64"}"#;
pub const LINUX: &str = r#"{"schema":1,"package":"linux-portable","arch":"x64"}"#;
pub const WINDOWS: &str = r#"{"schema":1,"package":"windows-portable","arch":"x64"}"#;

pub fn url(name: &str) -> String {
    tagged_url(TAG, name)
}

pub fn tagged_url(tag: &str, name: &str) -> String {
    format!("https://github.com/AmjedAllaya/automexia/releases/download/{tag}/{name}")
}

fn listing(tags: &[&str]) -> Vec<u8> {
    let assets: Vec<String> = SIGNED_FILES
        .iter()
        .map(|name| format!(r#"{{"name":"{name}","state":"uploaded"}}"#))
        .collect();
    let releases: Vec<String> = tags
        .iter()
        .map(|tag| {
            format!(
                r#"{{"tag_name":"{tag}","draft":false,"assets":[{}]}}"#,
                assets.join(",")
            )
        })
        .collect();
    format!("[{}]", releases.join(",")).into_bytes()
}

/// The network as GitHub would answer it for that release and the one before.
pub fn two_releases() -> Memory {
    let mut memory = release();
    memory.serve(RELEASES_API_URL, &listing(&[TAG, EARLIER_TAG]));
    for (name, bytes) in EARLIER {
        memory.serve(&tagged_url(EARLIER_TAG, name), bytes);
    }
    memory
}

/// The network as GitHub would answer it for that release.
pub fn release() -> Memory {
    let mut memory = Memory::default();
    memory.serve(RELEASES_API_URL, &listing(&[TAG]));
    for (name, bytes) in SIGNED_FILES.iter().zip([CHECKSUMS, SIGNATURE, MANIFEST]) {
        memory.serve(&url(name), bytes);
    }
    memory.serve(&url(TARBALL), TARBALL_BYTES);
    memory.serve(&url(ZIP), ZIP_BYTES);
    memory.serve(&url(MSI), MSI_BYTES);
    memory.serve(&url(DEB), DEB_BYTES);
    memory.serve(&url(DMG), DMG_BYTES);
    memory.serve(&url("update-info.json"), NOTES);
    memory
}

/// Kept downloads as name and bytes, shared with the download that adds one.
pub type Kept = Rc<RefCell<Vec<(String, Vec<u8>)>>>;

/// What the installation holds and what it was asked to do.
#[derive(Default)]
pub struct Installed {
    pub program: Option<PathBuf>,
    pub receipt: Option<&'static str>,
    pub kept: Kept,
    pub proof: RefCell<Option<Proof>>,
    pub notes: RefCell<Option<Vec<u8>>>,
    /// Keeping the notes fails, for example on a full disk.
    pub notes_error: bool,
    pub created: RefCell<usize>,
    pub create_error: Option<io::ErrorKind>,
    pub keep_error: bool,
    /// Where a helper copy for the installer may be put.
    pub finisher: Option<PathBuf>,
    /// Where the downloads and their proof are, for a program to read.
    pub staging: Option<PathBuf>,
}

impl Installed {
    pub fn with(receipt: &'static str) -> Self {
        Self {
            receipt: Some(receipt),
            ..Self::default()
        }
    }

    pub fn holding(receipt: &'static str, name: &str, bytes: &[u8]) -> Self {
        let copy = Self::with(receipt);
        copy.kept
            .borrow_mut()
            .push((name.to_owned(), bytes.to_vec()));
        copy
    }

    pub fn kept(&self) -> Vec<(String, Vec<u8>)> {
        self.kept.borrow().clone()
    }
}

impl Installation for Installed {
    fn program(&self) -> Option<PathBuf> {
        self.program.clone()
    }

    fn receipt(&self) -> io::Result<Option<Vec<u8>>> {
        Ok(self.receipt.map(|text| text.as_bytes().to_vec()))
    }

    fn staged(&self, name: &str) -> io::Result<Option<Box<dyn Stored>>> {
        Ok(self
            .kept
            .borrow()
            .iter()
            .find(|(kept, _)| kept == name)
            .map(|(_, bytes)| {
                Box::new(io::Cursor::new(bytes.clone())) as Box<dyn Stored>
            }))
    }

    fn create(&self, name: &str) -> io::Result<Box<dyn Download>> {
        if let Some(kind) = self.create_error {
            return Err(kind.into());
        }
        *self.created.borrow_mut() += 1;
        self.kept.borrow_mut().clear();
        Ok(Box::new(Partial {
            name: name.to_owned(),
            bytes: Vec::new(),
            kept: Rc::clone(&self.kept),
            fail: self.keep_error,
        }))
    }

    fn keep_proof(&self, proof: &Proof) -> io::Result<()> {
        *self.proof.borrow_mut() = Some(proof.clone());
        Ok(())
    }

    fn proof(&self) -> io::Result<Option<Proof>> {
        Ok(self.proof.borrow().clone())
    }

    fn keep_notes(&self, notes: &[u8]) -> io::Result<()> {
        if self.notes_error {
            return Err(io::ErrorKind::StorageFull.into());
        }
        *self.notes.borrow_mut() = Some(notes.to_vec());
        Ok(())
    }

    fn held(&self, name: &str) -> io::Result<Option<Held>> {
        Ok(self.staged(name)?.map(|file| Held {
            path: PathBuf::from(name),
            file,
        }))
    }

    fn staging_folder(&self) -> io::Result<PathBuf> {
        self.staging
            .clone()
            .ok_or_else(|| io::ErrorKind::PermissionDenied.into())
    }

    fn finisher_folder(&self) -> io::Result<PathBuf> {
        self.finisher
            .clone()
            .ok_or_else(|| io::ErrorKind::PermissionDenied.into())
    }
}

struct Partial {
    name: String,
    bytes: Vec<u8>,
    kept: Kept,
    fail: bool,
}

impl Write for Partial {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // A short write, which the caller has to finish.
        let taken = bytes.len().min(3);
        self.bytes.extend_from_slice(&bytes[..taken]);
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Download for Partial {
    fn keep(self: Box<Self>) -> io::Result<()> {
        if self.fail {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.kept.borrow_mut().push((self.name, self.bytes));
        Ok(())
    }
}

/// A system on which nothing may be started, elevated or mounted.
pub fn untouched() -> System<'static> {
    fn starts_nothing(_: &Path) -> Option<Version> {
        None
    }
    fn start(_: &Path, _: &str) -> io::Result<()> {
        panic!("nothing is started here")
    }
    fn elevate(_: &Path, _: &Path) -> io::Result<Elevated> {
        panic!("nothing is run with rights here")
    }
    System {
        version_of: &starts_nothing,
        helper: Path::new("automexia-update-helper"),
        start: &start,
        system_programs: Path::new("/usr/bin"),
        elevate: &elevate,
        images: &NoImages,
    }
}

struct NoImages;

impl DiskImages for NoImages {
    fn mount(&self, _: &Path, _: &Path) -> io::Result<()> {
        panic!("no disk image is read here")
    }

    fn unmount(&self, _: &Path) -> io::Result<()> {
        panic!("no disk image is read here")
    }

    fn copy(&self, _: &Path, _: &Path) -> io::Result<()> {
        panic!("no disk image is read here")
    }
}
