//! The package a given installation would download.
//!
//! The names are the public names `tools/ci/release_downloads.py` assigns, and
//! the shared conformance vectors keep the two in step.

use crate::version::Version;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Arch {
    X64,
    Arm64,
}

impl Arch {
    fn label(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
        }
    }
}

/// How an installation was delivered, which decides what replaces it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Package {
    WindowsMsi(Arch),
    WindowsPortable(Arch),
    /// One universal image serves both Mac processor families.
    MacOsDmg,
    LinuxDeb(Arch),
    LinuxRpm(Arch),
    LinuxPortable(Arch),
}

impl Package {
    /// The release asset name of this package for `version`.
    pub fn file_name(self, version: Version) -> String {
        let suffix = match self {
            Self::WindowsMsi(arch) => format!("windows-{}-installer.msi", arch.label()),
            Self::WindowsPortable(arch) => {
                format!("windows-{}-portable.zip", arch.label())
            }
            Self::MacOsDmg => "macos-apple-silicon-and-intel.dmg".to_owned(),
            Self::LinuxDeb(arch) => format!("linux-debian-ubuntu-{}.deb", arch.label()),
            Self::LinuxRpm(arch) => format!("linux-fedora-opensuse-{}.rpm", arch.label()),
            Self::LinuxPortable(arch) => {
                format!("linux-{}-portable.tar.gz", arch.label())
            }
        };
        format!("automexia-{version}-{suffix}")
    }
}
