//! The whole update path with two published releases: their signed lists, their
//! real packages, the pinned release key and this system's own way of unpacking
//! a package and starting the program in it.
//!
//! It needs the files of two releases on disk, so it is ignored unless something
//! fetched them. `AUTOMEXIA_PUBLISHED_RELEASES` names a folder that holds one
//! folder per release tag, each with `SHA256SUMS`, `SHA256SUMS.minisig`,
//! `release-manifest.json` and that release's package for this system.
//! `.github/workflows/update-path.yml` runs it on each platform.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use automexia_update::discovery::{RELEASES_API_URL, SIGNED_FILES};
use automexia_update::protocol::{ApplyResult, CheckResult, StageResult};
use automexia_update::release::{verify_release, SignedRelease};
use automexia_update::{parse_receipt, Version, RELEASE_KEYS};
use automexia_update_helper::{
    apply, check, elevate_with_pkexec, rollback, stage, start_detached, started_version,
    Download, Fetch, FetchError, Held, HostDiskImages, Installation, Proof, Stored,
    System,
};

const ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x64"
};

/// The end of the name of the package this system updates itself with.
fn package_suffix() -> String {
    if cfg!(target_os = "macos") {
        "macos-apple-silicon-and-intel.dmg".to_owned()
    } else if cfg!(windows) {
        format!("windows-{ARCH}-portable.zip")
    } else {
        format!("linux-{ARCH}-portable.tar.gz")
    }
}

fn receipt() -> Vec<u8> {
    if cfg!(target_os = "macos") {
        br#"{"schema":1,"package":"macos-dmg"}"#.to_vec()
    } else {
        let system = if cfg!(windows) { "windows" } else { "linux" };
        format!(r#"{{"schema":1,"package":"{system}-portable","arch":"{ARCH}"}}"#)
            .into_bytes()
    }
}

/// The releases on disk, answering as GitHub would.
struct Published {
    folder: PathBuf,
    /// Oldest first.
    releases: Vec<(Version, String)>,
}

impl Published {
    fn open(folder: PathBuf) -> Self {
        let mut releases: Vec<(Version, String)> = fs::read_dir(&folder)
            .expect("the folder of releases")
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .map(|tag| (Version::from_tag(&tag).expect("a release tag"), tag))
            .collect();
        releases.sort();
        assert_eq!(releases.len(), 2, "two releases are needed");
        Self { folder, releases }
    }

    fn file(&self, url: &str) -> Result<File, FetchError> {
        let (_, path) = url
            .split_once("/releases/download/")
            .ok_or(FetchError::Refused)?;
        File::open(self.folder.join(path)).map_err(|_| FetchError::Status(404))
    }

    fn listing(&self) -> Vec<u8> {
        let assets: Vec<String> = SIGNED_FILES
            .iter()
            .map(|name| format!(r#"{{"name":"{name}","state":"uploaded"}}"#))
            .collect();
        let releases: Vec<String> = self
            .releases
            .iter()
            .map(|(_, tag)| {
                format!(
                    r#"{{"tag_name":"{tag}","draft":false,"assets":[{}]}}"#,
                    assets.join(",")
                )
            })
            .collect();
        format!("[{}]", releases.join(",")).into_bytes()
    }
}

impl Fetch for Published {
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, FetchError> {
        let body = if url == RELEASES_API_URL {
            self.listing()
        } else {
            let mut body = Vec::new();
            io::copy(&mut self.file(url)?, &mut body).map_err(|_| FetchError::Storage)?;
            body
        };
        if body.len() > limit {
            return Err(FetchError::TooLarge);
        }
        Ok(body)
    }

    fn download(
        &self,
        url: &str,
        limit: u64,
        sink: &mut dyn Write,
    ) -> Result<(), FetchError> {
        let mut file = self.file(url)?;
        if file.metadata().map_err(|_| FetchError::Storage)?.len() > limit {
            return Err(FetchError::TooLarge);
        }
        io::copy(&mut file, sink).map_err(|_| FetchError::Storage)?;
        Ok(())
    }
}

/// An installation in a folder of its own.
struct OnDisk {
    program: PathBuf,
    updates: PathBuf,
}

impl Installation for OnDisk {
    fn program(&self) -> Option<PathBuf> {
        Some(self.program.clone())
    }

    fn receipt(&self) -> io::Result<Option<Vec<u8>>> {
        Ok(Some(receipt()))
    }

    fn staged(&self, name: &str) -> io::Result<Option<Box<dyn Stored>>> {
        match File::open(self.updates.join(name)) {
            Ok(file) => Ok(Some(Box::new(file))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn create(&self, name: &str) -> io::Result<Box<dyn Download>> {
        let path = self.updates.join(name);
        Ok(Box::new(Kept(File::create(path)?)))
    }

    fn keep_proof(&self, proof: &Proof) -> io::Result<()> {
        let files = [&proof.checksums, &proof.signature, &proof.manifest];
        for (name, bytes) in SIGNED_FILES.iter().zip(files) {
            fs::write(self.updates.join(name), bytes)?;
        }
        Ok(())
    }

    fn keep_notes(&self, _: &[u8]) -> io::Result<()> {
        Ok(())
    }

    fn proof(&self) -> io::Result<Option<Proof>> {
        let read = |name| fs::read(self.updates.join(name));
        Ok(Some(Proof {
            checksums: read(SIGNED_FILES[0])?,
            signature: read(SIGNED_FILES[1])?,
            manifest: read(SIGNED_FILES[2])?,
        }))
    }

    fn held(&self, name: &str) -> io::Result<Option<Held>> {
        let path = self.updates.join(name);
        Ok(self.staged(name)?.map(|file| Held { path, file }))
    }

    fn finisher_folder(&self) -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn staging_folder(&self) -> io::Result<PathBuf> {
        Ok(self.updates.clone())
    }
}

struct Kept(File);

impl Write for Kept {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Download for Kept {
    fn keep(self: Box<Self>) -> io::Result<()> {
        self.0.sync_all()
    }
}

/// Stops unless the older package is the one its release signed, so that
/// nothing unverified is unpacked or started.
fn assert_signed(folder: &Path, package: &Path) {
    let read = |name| fs::read(folder.join(name)).unwrap();
    let [checksums, signature, manifest] = SIGNED_FILES.map(read);
    let release = verify_release(
        RELEASE_KEYS,
        SignedRelease {
            checksums: &checksums,
            signature: &signature,
            manifest: &manifest,
        },
    )
    .expect("the older release's signature");
    let artifact = release
        .package(parse_receipt(&receipt()).unwrap())
        .expect("this system's package");
    let mut check = artifact.check();
    check.update(&fs::read(package).unwrap());
    assert!(check.matches(), "the older package is not the signed one");
}

/// Installs a release as a person would, and returns the folder its programs
/// are in.
#[cfg(not(target_os = "macos"))]
fn install(package: &Path, home: &Path) -> PathBuf {
    let folder = home.join("Automexia");
    fs::create_dir(&folder).unwrap();
    let file = File::open(package).unwrap();
    #[cfg(windows)]
    zip::ZipArchive::new(file)
        .unwrap()
        .extract(&folder)
        .unwrap();
    #[cfg(not(windows))]
    tar::Archive::new(flate2::read::GzDecoder::new(file))
        .unpack(&folder)
        .unwrap();
    folder
}

#[cfg(target_os = "macos")]
fn install(package: &Path, home: &Path) -> PathBuf {
    use automexia_update_helper::DiskImages as _;

    let mounted = home.join("image");
    let applications = home.join("Applications");
    fs::create_dir(&mounted).unwrap();
    fs::create_dir(&applications).unwrap();
    HostDiskImages.mount(package, &mounted).unwrap();
    let found = fs::read_dir(&mounted)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))
        .expect("an application on the image");
    let app = applications.join(found.file_name().unwrap());
    let copied = HostDiskImages.copy(&found, &app);
    HostDiskImages.unmount(&mounted).unwrap();
    copied.unwrap();
    app.join("Contents").join("MacOS")
}

#[test]
#[ignore = "needs the files of two published releases"]
fn the_previous_release_updates_to_the_newest_and_back() {
    let folder = std::env::var_os("AUTOMEXIA_PUBLISHED_RELEASES")
        .expect("AUTOMEXIA_PUBLISHED_RELEASES");
    let published = Published::open(folder.into());
    let [(old, old_tag), (new, _)] = published.releases.as_slice() else {
        unreachable!("two releases were counted");
    };
    let (old, new) = (*old, *new);

    let home = tempfile::tempdir().unwrap();
    let package = published
        .folder
        .join(old_tag)
        .join(format!("automexia-{old}-{}", package_suffix()));
    assert_signed(&published.folder.join(old_tag), &package);
    let copy = OnDisk {
        program: install(&package, home.path()),
        updates: home.path().join("updates"),
    };
    fs::create_dir(&copy.updates).unwrap();
    let program = copy.program.join(if cfg!(windows) {
        "automexia.exe"
    } else {
        "automexia"
    });
    assert_eq!(
        started_version(&program),
        Some(old),
        "the installed release"
    );

    assert!(matches!(
        check(&published, old, RELEASE_KEYS).result,
        CheckResult::Available { ref version, .. } if *version == new.to_string()
    ));
    assert_eq!(
        stage(&published, &copy, old, RELEASE_KEYS).result,
        StageResult::Staged {
            version: new.to_string()
        }
    );

    let system = System {
        version_of: &started_version,
        helper: Path::new("automexia-update-helper"),
        start: &start_detached,
        system_programs: Path::new("/usr/bin"),
        elevate: &elevate_with_pkexec,
        images: &HostDiskImages,
    };
    assert_eq!(
        apply(&copy, old, RELEASE_KEYS, &system).result,
        ApplyResult::Applied {
            version: new.to_string()
        }
    );
    assert_eq!(started_version(&program), Some(new), "after the update");
    assert_eq!(
        rollback(&copy, new, &system).result,
        ApplyResult::Restored {
            version: old.to_string()
        }
    );
    assert_eq!(started_version(&program), Some(old), "after going back");
}
