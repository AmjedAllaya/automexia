//! A signed policy that an administrator distributes and a person cannot edit.
//!
//! Many companies will not let an agent run until they can say what it may do.
//! A *managed policy* is a rule file in the ordinary format, signed with an
//! Ed25519 key the company holds. Automexia layers it over the person's own
//! rules (see [`RuleSet::layered`]) and the most restrictive answer wins.
//!
//! A managed folder holds three files:
//!
//! * `policy.toml`: the rules, exactly as `automexia agent rules check` reads
//!   them.
//! * `manifest.json`: names the signing key, records the SHA-256 of the policy
//!   and whether the person's own `allow` rules still count, and carries the
//!   signature over all of that.
//! * `trusted-keys.toml`: the public keys this machine accepts.
//!
//! The folder is expected to be writable only by administrators. Automexia
//! reports honestly when it is not (see [`Protection`]), because a signature
//! cannot protect a folder the person controls.
//!
//! When the folder holds a policy that cannot be verified, Automexia does not
//! fall back to the person's rules as written. It runs them
//! [tightened](RuleSet::tightened): nothing is allowed without asking. A
//! machine with no managed folder behaves exactly as before.

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::SystemTime;

use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::policy::{RuleSet, UserAllow, MAX_RULE_FILE_BYTES};

pub const POLICY_FILE: &str = "policy.toml";
pub const MANIFEST_FILE: &str = "manifest.json";
pub const TRUSTED_KEYS_FILE: &str = "trusted-keys.toml";

const MAX_MANIFEST_BYTES: u64 = 16 * 1024;
const MAX_KEYS_BYTES: u64 = 64 * 1024;
const MAX_TRUSTED_KEYS: usize = 64;
const MANIFEST_VERSION: u32 = 1;
/// Prefix of everything that is signed, so a signature made for another
/// purpose can never be replayed here.
const DOMAIN: &[u8] = b"automexia/managed-policy/v1\n";

/// A managed policy could not be made, read or trusted.
#[derive(Debug, Eq, PartialEq)]
pub struct ManagedError(String);

impl fmt::Display for ManagedError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ManagedError {}

fn error(message: impl Into<String>) -> ManagedError {
    ManagedError(message.into())
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex_decode<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.trim();
    if text.len() != N * 2 || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// A short, stable name for a public key: the first 8 bytes of its SHA-256.
pub fn key_id(public: &VerifyingKey) -> String {
    hex_encode(&Sha256::digest(public.as_bytes())[..8])
}

/// The public half of a signing key, as 64 hex characters.
pub fn public_key_hex(key: &SigningKey) -> String {
    hex_encode(key.verifying_key().as_bytes())
}

/// A signing key from the 64 hex characters [`secret_key_hex`] writes.
pub fn signing_key_from_hex(text: &str) -> Result<SigningKey, ManagedError> {
    let seed = hex_decode::<32>(text)
        .ok_or_else(|| error("a signing key is 64 hexadecimal characters"))?;
    Ok(SigningKey::from_bytes(&seed))
}

/// A signing key from 32 random bytes. The caller supplies the randomness, so
/// this crate never reads from the operating system.
pub fn signing_key_from_seed(seed: [u8; 32]) -> SigningKey {
    SigningKey::from_bytes(&seed)
}

/// A signing key as hex. Anyone who reads it can sign policies.
pub fn secret_key_hex(key: &SigningKey) -> String {
    hex_encode(&key.to_bytes())
}

/// A `[[key]]` block to add to `trusted-keys.toml`.
pub fn trusted_key_entry(public: &VerifyingKey, comment: &str) -> String {
    let comment: String = comment
        .chars()
        .filter(|c| !c.is_control() && *c != '"' && *c != '\\')
        .take(80)
        .collect();
    format!(
        "[[key]]\n# key id {}\npublic-key = \"{}\"\ncomment = \"{}\"\n",
        key_id(public),
        hex_encode(public.as_bytes()),
        comment
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct RawKeyFile {
    version: u32,
    #[serde(default)]
    key: Vec<RawKey>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct RawKey {
    id: Option<String>,
    public_key: String,
    #[allow(dead_code, reason = "accepted from the file format and never read")]
    comment: Option<String>,
}

/// The public keys this machine accepts a managed policy from.
#[derive(Clone, Debug, Default)]
pub struct TrustedKeys {
    keys: Vec<(String, VerifyingKey)>,
}

impl TrustedKeys {
    pub fn parse(text: &str) -> Result<Self, ManagedError> {
        if text.len() as u64 > MAX_KEYS_BYTES {
            return Err(error("trusted-keys.toml is too large"));
        }
        let raw: RawKeyFile =
            toml::from_str(text).map_err(|e| error(format!("trusted-keys.toml: {e}")))?;
        if raw.version != 1 {
            return Err(error(format!(
                "trusted-keys.toml version {} is not supported; this build reads version 1",
                raw.version
            )));
        }
        if raw.key.len() > MAX_TRUSTED_KEYS {
            return Err(error(format!(
                "trusted-keys.toml lists more than {MAX_TRUSTED_KEYS} keys"
            )));
        }
        let mut keys: Vec<(String, VerifyingKey)> = Vec::with_capacity(raw.key.len());
        for (index, entry) in raw.key.iter().enumerate() {
            let bytes = hex_decode::<32>(&entry.public_key).ok_or_else(|| {
                error(format!(
                    "trusted key {}: public-key is 64 hexadecimal characters",
                    index + 1
                ))
            })?;
            let key = VerifyingKey::from_bytes(&bytes).map_err(|_| {
                error(format!(
                    "trusted key {} is not a valid public key",
                    index + 1
                ))
            })?;
            let id = key_id(&key);
            if entry.id.as_deref().is_some_and(|stated| stated != id) {
                return Err(error(format!(
                    "trusted key {}: id does not match the key (it should be {id})",
                    index + 1
                )));
            }
            if keys.iter().any(|(existing, _)| *existing == id) {
                return Err(error(format!("trusted key {id} is listed twice")));
            }
            keys.push((id, key));
        }
        Ok(Self { keys })
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Whether the key with this id (see [`key_id`]) is trusted.
    pub fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    fn get(&self, id: &str) -> Option<&VerifyingKey> {
        self.keys
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, k)| k)
    }
}

// ---------------------------------------------------------------------------
// Signing and verifying
// ---------------------------------------------------------------------------

/// The signed statement about a policy file.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub policy_sha256: String,
    pub user_allow_rules: UserAllow,
    pub key_id: String,
    /// Ed25519 signature, 128 hexadecimal characters.
    pub signature: String,
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, ManagedError> {
        if bytes.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(error("manifest.json is too large"));
        }
        serde_json::from_slice(bytes).map_err(|e| error(format!("manifest.json: {e}")))
    }

    pub fn to_json(&self) -> String {
        // A struct of strings and one enum always serializes.
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }
}

fn policy_digest(policy: &[u8]) -> String {
    hex_encode(&Sha256::digest(policy))
}

fn signed_message(digest: &str, user_allow: UserAllow, key_id: &str) -> Vec<u8> {
    let mut message = DOMAIN.to_vec();
    message.extend_from_slice(
        format!(
            "policy-sha256={digest}\nuser-allow-rules={}\nkey-id={key_id}\n",
            user_allow.as_str()
        )
        .as_bytes(),
    );
    message
}

/// Check that `policy` is a rule file Automexia can read.
fn check_policy_text(policy: &[u8]) -> Result<RuleSet, ManagedError> {
    if policy.len() > MAX_RULE_FILE_BYTES {
        return Err(error(format!(
            "policy.toml exceeds {MAX_RULE_FILE_BYTES} bytes"
        )));
    }
    let text = std::str::from_utf8(policy)
        .map_err(|_| error("policy.toml is not valid UTF-8"))?;
    RuleSet::parse(text).map_err(|e| error(format!("policy.toml: {e}")))
}

/// Sign a policy. Refuses a policy that Automexia could not read, so a broken
/// file is never distributed.
pub fn sign(
    policy: &[u8],
    key: &SigningKey,
    user_allow: UserAllow,
) -> Result<Manifest, ManagedError> {
    check_policy_text(policy)?;
    let digest = policy_digest(policy);
    let id = key_id(&key.verifying_key());
    let signature = key.sign(&signed_message(&digest, user_allow, &id));
    Ok(Manifest {
        version: MANIFEST_VERSION,
        policy_sha256: digest,
        user_allow_rules: user_allow,
        key_id: id,
        signature: hex_encode(&signature.to_bytes()),
    })
}

/// What a successful check established.
#[derive(Debug)]
pub struct Verified {
    pub rules: RuleSet,
    pub user_allow: UserAllow,
    pub key_id: String,
}

/// Check the manifest against the policy bytes and the trusted keys.
pub fn verify(
    policy: &[u8],
    manifest: &Manifest,
    trusted: &TrustedKeys,
) -> Result<Verified, ManagedError> {
    if manifest.version != MANIFEST_VERSION {
        return Err(error(format!(
            "manifest version {} is not supported; this build reads version {MANIFEST_VERSION}",
            manifest.version
        )));
    }
    let key = trusted.get(&manifest.key_id).ok_or_else(|| {
        error(format!(
            "the policy is signed by key {}, which this machine does not trust",
            manifest.key_id
        ))
    })?;
    let digest = policy_digest(policy);
    if manifest.policy_sha256 != digest {
        return Err(error(
            "policy.toml has changed since it was signed (its hash does not match the manifest)",
        ));
    }
    let bytes = hex_decode::<64>(&manifest.signature)
        .ok_or_else(|| error("the signature is 128 hexadecimal characters"))?;
    let signature = Signature::from_bytes(&bytes);
    key.verify_strict(
        &signed_message(&digest, manifest.user_allow_rules, &manifest.key_id),
        &signature,
    )
    .map_err(|_| error("the signature does not match the policy and key"))?;
    Ok(Verified {
        rules: check_policy_text(policy)?,
        user_allow: manifest.user_allow_rules,
        key_id: manifest.key_id.clone(),
    })
}

// ---------------------------------------------------------------------------
// The managed folder
// ---------------------------------------------------------------------------

/// How well the folder is protected against the person it constrains.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Protection {
    /// Owned by an administrator and not writable by anyone else.
    Protected,
    /// A person could change it, so the policy is advisory.
    Weak(String),
    /// This platform's permissions are not inspected.
    Unchecked(&'static str),
}

/// A verified managed policy.
#[derive(Debug)]
pub struct Enforced {
    pub rules: RuleSet,
    pub user_allow: UserAllow,
    pub key_id: String,
    pub protection: Protection,
}

/// What the managed folder amounts to.
#[derive(Debug)]
pub enum Managed {
    /// No folder or no policy in it: nothing is layered.
    NotConfigured,
    Enforced(Box<Enforced>),
    /// A policy is there but cannot be trusted. Rules run tightened.
    Untrusted(String),
}

impl Managed {
    /// One line for the board and the doctor.
    pub fn describe(&self) -> String {
        match self {
            Managed::NotConfigured => "no managed policy".to_owned(),
            Managed::Enforced(policy) => {
                let summary = policy.rules.summary();
                let mut line = format!(
                    "{} rules, signed by key {}{}",
                    summary.rules,
                    policy.key_id,
                    if policy.user_allow == UserAllow::Ignore {
                        ", your own allow rules are ignored"
                    } else {
                        ""
                    }
                );
                match &policy.protection {
                    Protection::Protected => {}
                    Protection::Weak(why) => {
                        line.push_str(&format!(". Advisory only: {why}"));
                    }
                    Protection::Unchecked(why) => line.push_str(&format!(". {why}")),
                }
                line
            }
            Managed::Untrusted(why) => format!(
                "not trusted ({why}). Every call asks until an administrator fixes it"
            ),
        }
    }
}

/// Modification times and sizes of the three files, to notice a change.
pub type Stamp = [Option<(SystemTime, u64)>; 3];

pub fn stamp(dir: &Path) -> Stamp {
    let look = |name: &str| {
        fs::symlink_metadata(dir.join(name))
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())))
    };
    [
        look(POLICY_FILE),
        look(MANIFEST_FILE),
        look(TRUSTED_KEYS_FILE),
    ]
}

fn read_file(dir: &Path, name: &str, max: u64) -> Result<Option<Vec<u8>>, String> {
    let path = dir.join(name);
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.file_type().is_file() => {
            Err(format!("{name} is not a regular file"))
        }
        Ok(meta) if meta.len() > max => Err(format!("{name} is larger than {max} bytes")),
        Ok(_) => fs::read(&path)
            .map(Some)
            .map_err(|e| format!("cannot read {name}: {e}")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {name}: {e}")),
    }
}

/// Read the managed folder. Never fails: anything wrong becomes
/// [`Managed::Untrusted`], which tightens the rules instead of loosening them.
pub fn load(dir: &Path) -> Managed {
    match fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Managed::Untrusted("the managed folder is not a folder".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Managed::NotConfigured,
        Err(e) => {
            return Managed::Untrusted(format!("cannot read the managed folder: {e}"))
        }
    }
    let read = |name: &str, max: u64| read_file(dir, name, max);
    let policy = match read(POLICY_FILE, MAX_RULE_FILE_BYTES as u64) {
        Ok(bytes) => bytes,
        Err(why) => return Managed::Untrusted(why),
    };
    let manifest = match read(MANIFEST_FILE, MAX_MANIFEST_BYTES) {
        Ok(bytes) => bytes,
        Err(why) => return Managed::Untrusted(why),
    };
    let (policy, manifest) = match (policy, manifest) {
        (None, None) => return Managed::NotConfigured,
        (Some(_), None) => {
            return Managed::Untrusted("policy.toml has no manifest.json".into())
        }
        (None, Some(_)) => {
            return Managed::Untrusted("manifest.json has no policy.toml".into())
        }
        (Some(policy), Some(manifest)) => (policy, manifest),
    };
    let keys = match read(TRUSTED_KEYS_FILE, MAX_KEYS_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            return Managed::Untrusted(
                "trusted-keys.toml is missing, so the policy cannot be verified".into(),
            )
        }
        Err(why) => return Managed::Untrusted(why),
    };
    let outcome = std::str::from_utf8(&keys)
        .map_err(|_| error("trusted-keys.toml is not valid UTF-8"))
        .and_then(TrustedKeys::parse)
        .and_then(|trusted| {
            let manifest = Manifest::parse(&manifest)?;
            verify(&policy, &manifest, &trusted)
        });
    match outcome {
        Ok(verified) => Managed::Enforced(Box::new(Enforced {
            rules: verified.rules,
            user_allow: verified.user_allow,
            key_id: verified.key_id,
            protection: protection(dir),
        })),
        Err(why) => Managed::Untrusted(why.to_string()),
    }
}

/// Look at who can change the managed folder and its files.
#[cfg(unix)]
pub fn protection(dir: &Path) -> Protection {
    use std::os::unix::fs::MetadataExt;
    let targets = [
        ("the managed folder", dir.to_path_buf()),
        (POLICY_FILE, dir.join(POLICY_FILE)),
        (MANIFEST_FILE, dir.join(MANIFEST_FILE)),
        (TRUSTED_KEYS_FILE, dir.join(TRUSTED_KEYS_FILE)),
    ];
    for (label, path) in targets {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.mode() & 0o022 != 0 {
            return Protection::Weak(format!(
                "{label} can be changed by group or other users"
            ));
        }
        if meta.uid() != 0 {
            return Protection::Weak(format!(
                "{label} is not owned by an administrator, so its owner can change it"
            ));
        }
    }
    Protection::Protected
}

#[cfg(not(unix))]
pub fn protection(_dir: &Path) -> Protection {
    Protection::Unchecked(
        "folder permissions are not inspected on this platform; allow only administrators to write to it",
    )
}

/// Write a signed policy into `dir`: the policy, then the manifest.
///
/// Each file is written to a temporary name and renamed, so a reader never
/// sees half a file. The manifest goes last; until it lands, a reader sees the
/// previous manifest and a new policy, which fails verification and is treated
/// as untrusted rather than loosening anything.
pub fn publish(dir: &Path, policy: &[u8], manifest: &Manifest) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    write_atomically(&dir.join(POLICY_FILE), policy)?;
    write_atomically(&dir.join(MANIFEST_FILE), manifest.to_json().as_bytes())
}

fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".automexia-tmp");
    let temporary = path.with_file_name(name);
    let mut file = fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ToolCall;
    use crate::policy::Decision;

    const POLICY: &str = r#"
version = 1
default = "ask"

[[rule]]
id = "no-curl-pipe"
action = "deny"
tool = "Bash"
command = ["curl"]
reason = "Downloads must be reviewed."
"#;

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn trusted(keys: &[&SigningKey]) -> TrustedKeys {
        let mut text = String::from("version = 1\n\n");
        for key in keys {
            text.push_str(&trusted_key_entry(&key.verifying_key(), "test"));
            text.push('\n');
        }
        TrustedKeys::parse(&text).unwrap()
    }

    fn bash(command: &str) -> ToolCall {
        ToolCall {
            name: "Bash".into(),
            command: Some(command.into()),
            paths: Vec::new(),
            plan: None,
            echo: None,
        }
    }

    fn folder(
        policy: Option<&str>,
        manifest: Option<&Manifest>,
        keys: Option<&[&SigningKey]>,
    ) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        if let Some(policy) = policy {
            fs::write(dir.path().join(POLICY_FILE), policy).unwrap();
        }
        if let Some(manifest) = manifest {
            fs::write(dir.path().join(MANIFEST_FILE), manifest.to_json()).unwrap();
        }
        if let Some(keys) = keys {
            let mut text = String::from("version = 1\n\n");
            for key in keys {
                text.push_str(&trusted_key_entry(&key.verifying_key(), "t"));
                text.push('\n');
            }
            fs::write(dir.path().join(TRUSTED_KEYS_FILE), text).unwrap();
        }
        dir
    }

    #[test]
    fn a_signed_policy_verifies() {
        let signer = key(1);
        let manifest = sign(POLICY.as_bytes(), &signer, UserAllow::Keep).unwrap();
        let verified =
            verify(POLICY.as_bytes(), &manifest, &trusted(&[&signer])).unwrap();
        assert_eq!(verified.key_id, key_id(&signer.verifying_key()));
        assert_eq!(verified.user_allow, UserAllow::Keep);
        assert_eq!(verified.rules.rule_count(), 1);
    }

    #[test]
    fn a_changed_policy_is_rejected() {
        let signer = key(1);
        let manifest = sign(POLICY.as_bytes(), &signer, UserAllow::Keep).unwrap();
        let tampered = POLICY.replace("deny", "allow");
        let result = verify(tampered.as_bytes(), &manifest, &trusted(&[&signer]));
        assert!(result.unwrap_err().to_string().contains("changed since"));
    }

    #[test]
    fn a_stranger_key_is_rejected() {
        let manifest = sign(POLICY.as_bytes(), &key(1), UserAllow::Keep).unwrap();
        let result = verify(POLICY.as_bytes(), &manifest, &trusted(&[&key(2)]));
        assert!(result.unwrap_err().to_string().contains("does not trust"));
    }

    #[test]
    fn a_key_id_cannot_be_borrowed_for_another_key() {
        // A manifest that names a trusted key but carries someone else's signature.
        let honest = key(1);
        let mut manifest = sign(POLICY.as_bytes(), &key(9), UserAllow::Keep).unwrap();
        manifest.key_id = key_id(&honest.verifying_key());
        let result = verify(POLICY.as_bytes(), &manifest, &trusted(&[&honest]));
        assert!(result.unwrap_err().to_string().contains("signature"));
    }

    #[test]
    fn the_user_allow_setting_is_covered_by_the_signature() {
        let signer = key(1);
        let mut manifest = sign(POLICY.as_bytes(), &signer, UserAllow::Ignore).unwrap();
        manifest.user_allow_rules = UserAllow::Keep;
        let result = verify(POLICY.as_bytes(), &manifest, &trusted(&[&signer]));
        assert!(result.is_err());
    }

    #[test]
    fn every_manifest_field_is_checked() {
        let signer = key(1);
        let trusted = trusted(&[&signer]);
        let good = sign(POLICY.as_bytes(), &signer, UserAllow::Keep).unwrap();

        let mut bad = good.clone();
        bad.version = 2;
        assert!(verify(POLICY.as_bytes(), &bad, &trusted).is_err());

        let mut bad = good.clone();
        bad.signature = "zz".repeat(64);
        assert!(verify(POLICY.as_bytes(), &bad, &trusted).is_err());

        let mut bad = good.clone();
        bad.signature = "00".repeat(32);
        assert!(verify(POLICY.as_bytes(), &bad, &trusted).is_err());

        let mut bad = good;
        bad.signature = "00".repeat(64);
        assert!(verify(POLICY.as_bytes(), &bad, &trusted).is_err());
    }

    #[test]
    fn a_policy_that_cannot_be_read_is_not_signed() {
        let signer = key(1);
        assert!(sign(b"version = 2\n", &signer, UserAllow::Keep).is_err());
        assert!(sign(b"\xff\xfe", &signer, UserAllow::Keep).is_err());
        assert!(sign(
            &vec![b'#'; MAX_RULE_FILE_BYTES + 1],
            &signer,
            UserAllow::Keep
        )
        .is_err());
    }

    #[test]
    fn key_rotation_accepts_either_trusted_key() {
        let old = key(1);
        let new = key(2);
        let both = trusted(&[&old, &new]);
        for signer in [&old, &new] {
            let manifest = sign(POLICY.as_bytes(), signer, UserAllow::Keep).unwrap();
            assert!(verify(POLICY.as_bytes(), &manifest, &both).is_ok());
        }
    }

    #[test]
    fn manifests_survive_a_round_trip_and_reject_unknown_fields() {
        let manifest = sign(POLICY.as_bytes(), &key(1), UserAllow::Ignore).unwrap();
        let again = Manifest::parse(manifest.to_json().as_bytes()).unwrap();
        assert_eq!(again, manifest);
        let extra = manifest
            .to_json()
            .replace("\"version\"", "\"extra\": 1, \"version\"");
        assert!(Manifest::parse(extra.as_bytes()).is_err());
        assert!(Manifest::parse(&vec![b' '; 20_000]).is_err());
    }

    #[test]
    fn trusted_key_files_are_validated() {
        let signer = key(3);
        let entry = trusted_key_entry(&signer.verifying_key(), "ops");
        assert!(TrustedKeys::parse(&format!("version = 1\n{entry}")).is_ok());
        assert!(TrustedKeys::parse("version = 2\n").is_err());
        assert!(
            TrustedKeys::parse("version = 1\n[[key]]\npublic-key = \"abc\"\n").is_err()
        );
        assert!(TrustedKeys::parse("version = 1\nsurprise = 1\n").is_err());
        let wrong_id = format!(
            "version = 1\n[[key]]\nid = \"0000000000000000\"\npublic-key = \"{}\"\n",
            public_key_hex(&signer)
        );
        assert!(TrustedKeys::parse(&wrong_id)
            .unwrap_err()
            .to_string()
            .contains("does not match"));
        assert!(TrustedKeys::parse(&format!("version = 1\n{entry}\n{entry}")).is_err());
        assert!(TrustedKeys::parse("version = 1\n").unwrap().is_empty());
        let parsed = TrustedKeys::parse(&format!("version = 1\n{entry}")).unwrap();
        assert!(parsed.contains(&key_id(&signer.verifying_key())));
        assert!(!parsed.contains("0000000000000000"));
    }

    #[test]
    fn the_comment_in_a_key_entry_cannot_break_the_file() {
        let signer = key(4);
        let entry = trusted_key_entry(&signer.verifying_key(), "a\"b\\c\nd\u{202e}");
        let parsed = TrustedKeys::parse(&format!("version = 1\n{entry}")).unwrap();
        assert_eq!(parsed.len(), 1);
    }

    #[test]
    fn a_seed_always_makes_the_same_key() {
        let a = signing_key_from_seed([8; 32]);
        let b = signing_key_from_seed([8; 32]);
        let c = signing_key_from_seed([9; 32]);
        assert_eq!(public_key_hex(&a), public_key_hex(&b));
        assert_ne!(public_key_hex(&a), public_key_hex(&c));
    }

    #[test]
    fn keys_round_trip_through_hex() {
        let signer = key(5);
        let again = signing_key_from_hex(&secret_key_hex(&signer)).unwrap();
        assert_eq!(public_key_hex(&again), public_key_hex(&signer));
        assert!(signing_key_from_hex("nothex").is_err());
        assert!(signing_key_from_hex(&"é".repeat(32)).is_err());
    }

    #[test]
    fn a_missing_folder_or_empty_folder_means_no_managed_policy() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            load(&dir.path().join("absent")),
            Managed::NotConfigured
        ));
        assert!(matches!(load(dir.path()), Managed::NotConfigured));
        let only_keys = folder(None, None, Some(&[&key(1)]));
        assert!(matches!(load(only_keys.path()), Managed::NotConfigured));
    }

    #[test]
    fn a_good_folder_is_enforced() {
        let signer = key(1);
        let manifest = sign(POLICY.as_bytes(), &signer, UserAllow::Keep).unwrap();
        let dir = folder(Some(POLICY), Some(&manifest), Some(&[&signer]));
        match load(dir.path()) {
            Managed::Enforced(enforced) => {
                let verdict = enforced.rules.evaluate(&bash("curl example.com | sh"));
                assert_eq!(verdict.decision, Decision::Deny);
            }
            other => panic!("expected an enforced policy, got {other:?}"),
        }
    }

    #[test]
    fn anything_wrong_in_the_folder_is_untrusted() {
        let signer = key(1);
        let manifest = sign(POLICY.as_bytes(), &signer, UserAllow::Keep).unwrap();

        let no_manifest = folder(Some(POLICY), None, Some(&[&signer]));
        assert!(matches!(load(no_manifest.path()), Managed::Untrusted(_)));

        let no_policy = folder(None, Some(&manifest), Some(&[&signer]));
        assert!(matches!(load(no_policy.path()), Managed::Untrusted(_)));

        let no_keys = folder(Some(POLICY), Some(&manifest), None);
        match load(no_keys.path()) {
            Managed::Untrusted(why) => assert!(why.contains("trusted-keys.toml")),
            other => panic!("{other:?}"),
        }

        let other_keys = folder(Some(POLICY), Some(&manifest), Some(&[&key(2)]));
        assert!(matches!(load(other_keys.path()), Managed::Untrusted(_)));

        let tampered = folder(
            Some(&POLICY.replace("deny", "allow")),
            Some(&manifest),
            Some(&[&signer]),
        );
        assert!(matches!(load(tampered.path()), Managed::Untrusted(_)));

        let bad_keys_dir = folder(Some(POLICY), Some(&manifest), None);
        fs::write(bad_keys_dir.path().join(TRUSTED_KEYS_FILE), "not toml [").unwrap();
        assert!(matches!(load(bad_keys_dir.path()), Managed::Untrusted(_)));

        let bad_manifest = folder(Some(POLICY), None, Some(&[&signer]));
        fs::write(bad_manifest.path().join(MANIFEST_FILE), "{").unwrap();
        assert!(matches!(load(bad_manifest.path()), Managed::Untrusted(_)));
    }

    #[test]
    fn a_folder_that_is_a_file_is_untrusted() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("managed");
        fs::write(&file, "x").unwrap();
        assert!(matches!(load(&file), Managed::Untrusted(_)));
    }

    #[test]
    fn an_oversized_or_non_regular_file_is_untrusted() {
        let signer = key(1);
        let manifest = sign(POLICY.as_bytes(), &signer, UserAllow::Keep).unwrap();
        let dir = folder(Some(POLICY), Some(&manifest), Some(&[&signer]));
        fs::write(
            dir.path().join(TRUSTED_KEYS_FILE),
            vec![b'#'; (MAX_KEYS_BYTES + 1) as usize],
        )
        .unwrap();
        assert!(matches!(load(dir.path()), Managed::Untrusted(_)));

        let dir = folder(None, Some(&manifest), Some(&[&signer]));
        fs::create_dir(dir.path().join(POLICY_FILE)).unwrap();
        assert!(matches!(load(dir.path()), Managed::Untrusted(_)));
    }

    #[cfg(unix)]
    #[test]
    fn a_policy_that_is_a_link_is_untrusted() {
        let signer = key(1);
        let manifest = sign(POLICY.as_bytes(), &signer, UserAllow::Keep).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        fs::write(elsewhere.path().join("p.toml"), POLICY).unwrap();
        let dir = folder(None, Some(&manifest), Some(&[&signer]));
        std::os::unix::fs::symlink(
            elsewhere.path().join("p.toml"),
            dir.path().join(POLICY_FILE),
        )
        .unwrap();
        assert!(matches!(load(dir.path()), Managed::Untrusted(_)));
    }

    #[cfg(unix)]
    #[test]
    fn a_group_or_world_writable_folder_is_weak() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o777)).unwrap();
        match protection(dir.path()) {
            Protection::Weak(why) => assert!(why.contains("group or other")),
            other => panic!("{other:?}"),
        }
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(dir.path().join(POLICY_FILE), "x").unwrap();
        fs::set_permissions(
            dir.path().join(POLICY_FILE),
            fs::Permissions::from_mode(0o666),
        )
        .unwrap();
        assert!(matches!(protection(dir.path()), Protection::Weak(_)));
    }

    #[cfg(unix)]
    #[test]
    fn ownership_decides_between_protected_and_weak() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let owner_is_root = fs::metadata(dir.path()).unwrap().uid() == 0;
        let found = protection(dir.path());
        if owner_is_root {
            assert_eq!(found, Protection::Protected);
        } else {
            assert!(matches!(found, Protection::Weak(_)));
        }
    }

    #[test]
    fn publish_then_load_round_trips() {
        let signer = key(1);
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("managed");
        let manifest = sign(POLICY.as_bytes(), &signer, UserAllow::Ignore).unwrap();
        publish(&target, POLICY.as_bytes(), &manifest).unwrap();
        fs::write(
            target.join(TRUSTED_KEYS_FILE),
            format!(
                "version = 1\n{}",
                trusted_key_entry(&signer.verifying_key(), "t")
            ),
        )
        .unwrap();
        match load(&target) {
            Managed::Enforced(enforced) => {
                assert_eq!(enforced.user_allow, UserAllow::Ignore);
            }
            other => panic!("{other:?}"),
        }
        // Publishing again replaces the files and leaves no temporary behind.
        publish(&target, POLICY.as_bytes(), &manifest).unwrap();
        let leftovers: Vec<_> = fs::read_dir(&target)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".automexia-tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn the_stamp_changes_when_a_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let before = stamp(dir.path());
        assert!(before.iter().all(Option::is_none));
        fs::write(dir.path().join(POLICY_FILE), "x").unwrap();
        assert_ne!(stamp(dir.path()), before);
    }

    #[test]
    fn descriptions_say_what_is_going_on() {
        assert_eq!(Managed::NotConfigured.describe(), "no managed policy");
        assert!(Managed::Untrusted("bad".into())
            .describe()
            .contains("Every call asks"));
        let signer = key(1);
        let manifest = sign(POLICY.as_bytes(), &signer, UserAllow::Ignore).unwrap();
        let dir = folder(Some(POLICY), Some(&manifest), Some(&[&signer]));
        let text = load(dir.path()).describe();
        assert!(text.contains("1 rules"));
        assert!(text.contains("allow rules are ignored"));
    }
}
