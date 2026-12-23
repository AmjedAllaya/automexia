//! The accounts that can be asked: one for each service whose program is
//! installed and signed in.

use std::io;
use std::path::PathBuf;
use std::thread;

use crate::azure::cli as az;
use crate::forge::Source;
use crate::gh::Cli;
use crate::gitlab::cli as glab;

/// What to say when no service can be asked.
pub const NONE_FOUND: &str = "Reviews work through the GitHub CLI (gh), the GitLab CLI \
(glab) or the Azure CLI (az), and none was found on PATH. Install gh from \
https://cli.github.com, glab from https://gitlab.com/gitlab-org/cli or az from \
https://aka.ms/installazurecli, sign in, then try again.";

/// The programs of the services that are installed.
pub struct Installed {
    github: Option<Cli>,
    gitlab: Option<PathBuf>,
    azure: Option<az::Launch>,
}

impl Installed {
    /// Look for `gh`, `glab` and `az` on `PATH`.
    pub fn find() -> Self {
        Self {
            github: Cli::find().ok(),
            gitlab: glab::find().ok(),
            azure: az::find().ok(),
        }
    }

    pub fn any(&self) -> bool {
        self.github.is_some() || self.gitlab.is_some() || self.azure.is_some()
    }

    /// Every signed-in account of each of them, asked at once.
    pub fn accounts(self, open: fn(&str) -> io::Result<()>) -> Vec<Source> {
        let Self {
            github,
            gitlab,
            azure,
        } = self;
        thread::scope(|scope| {
            let gitlab = scope.spawn(|| {
                gitlab.map_or_else(Vec::new, |program| glab::sources(&program))
            });
            let azure = scope.spawn(|| {
                azure.map_or_else(Vec::new, |launch| az::sources(&launch, open))
            });
            let mut sources = github.map_or_else(Vec::new, |github| github.sources());
            sources.extend(gitlab.join().unwrap_or_default());
            sources.extend(azure.join().unwrap_or_default());
            sources
        })
    }
}
