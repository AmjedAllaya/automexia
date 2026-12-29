//! Keeps the signed notes of the releases an update crosses, so the new version
//! can show what changed. Nothing here stops an update: a release without
//! readable notes is left out.

use automexia_update::notes::{
    encode_kept, MAX_KEPT_RELEASES, MAX_NOTES_BYTES, NOTES_ASSET,
};
use automexia_update::{Candidate, ReleaseKey, ReleaseNotes, VerifiedRelease};

use crate::check::{asset, verified, Fetch, Found};
use crate::stage::Installation;

/// Replaces the kept notes with those of `found` and the newer releases before
/// it, newest first.
pub(crate) fn keep(
    fetch: &dyn Fetch,
    installation: &dyn Installation,
    found: &Found,
    keys: &[ReleaseKey],
) {
    let mut notes: Vec<ReleaseNotes> = read(fetch, found.candidate, &found.release)
        .into_iter()
        .collect();
    for candidate in found.earlier.iter().take(MAX_KEPT_RELEASES - 1) {
        if let Ok((release, _)) = verified(fetch, *candidate, keys) {
            notes.extend(read(fetch, *candidate, &release));
        }
    }
    if let Some(kept) = encode_kept(&notes) {
        // Without them the update is the same, only quieter.
        let _ = installation.keep_notes(&kept);
    }
}

fn read(
    fetch: &dyn Fetch,
    candidate: Candidate,
    release: &VerifiedRelease,
) -> Option<ReleaseNotes> {
    let bytes = asset(fetch, candidate, NOTES_ASSET, MAX_NOTES_BYTES).ok()?;
    release.notes(&bytes).ok()
}
