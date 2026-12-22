//! The release public keys this build trusts.
//!
//! The list is the only trust anchor for updates. Rotating a key means adding
//! the successor here in a release signed by the old key, then limiting or
//! revoking the old one in a later release.

/// One trusted minisign public key.
#[derive(Clone, Copy, Debug)]
pub struct ReleaseKey {
    /// The key in minisign's base64 form.
    pub public_key: &'static str,
    /// The first release version this key may sign.
    pub first_version: &'static str,
    /// The last release version this key may sign, when it has been replaced.
    pub last_version: Option<&'static str>,
    /// A revoked key is refused for every release.
    pub revoked: bool,
}

/// The key that signs Automexia releases, as published in the release notes.
pub const RELEASE_KEYS: &[ReleaseKey] = &[ReleaseKey {
    public_key: "RWTO3NFbh6cxrzSTATcR6SBkp/bHhwCdR48B+G7IS83pkW8XPqVDrNkN",
    first_version: "0.0.1-alpha",
    last_version: None,
    revoked: false,
}];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::version::Version;

    #[test]
    fn every_pinned_key_is_usable() {
        assert!(!RELEASE_KEYS.is_empty());
        for key in RELEASE_KEYS {
            assert!(minisign_verify::PublicKey::from_base64(key.public_key).is_ok());
            let first = Version::parse(key.first_version).unwrap();
            if let Some(last) = key.last_version {
                assert!(Version::parse(last).unwrap() >= first);
            }
        }
    }
}
