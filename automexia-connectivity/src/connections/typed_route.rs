//! How a typed server is reached when its address alone is not enough: through
//! other servers, and with a key file of its own.
//!
//! Both parts belong to commands a person runs. The managed launch grammar in
//! `direct_openssh` does not know them, so a reviewed launch refuses a profile
//! that has either one instead of reaching another machine or another key.
//!
//! A key file is a path and nothing more. This crate never opens it.
use super::direct_openssh::{
    validate_jump_token, MAX_DIRECT_OPENSSH_JUMPS, MAX_DIRECT_OPENSSH_ROUTE_BYTES,
};
use super::model::{
    ConnectionModelError, ConnectionModelErrorCode, ConnectionProfileV1, IdentityKind,
    IdentityReference, OpaqueReference,
};
use serde::Serialize;

/// The identity owner of a profile whose `public_label` is a key file path.
///
/// The reference of an identity holds identifiers only, and the version that
/// introduced it refuses a whole library over anything else there. The label
/// is free text to every version, so an older one still opens the library and
/// connects without the key.
pub const KEY_FILE_IDENTITY_OWNER: &str = "open-ssh-key-file";
/// The longest key file path, in bytes.
pub const MAX_KEY_FILE_BYTES: usize = 1024;

/// Options that reset a configured route. OpenSSH refuses `-J` after either of
/// them, and `-J` alone already wins over a configured route.
const ROUTE_RESETS: [&str; 2] = ["-oProxyCommand=none", "-oProxyJump=none"];

fn error(
    code: ConnectionModelErrorCode,
    field: &'static str,
    detail: &'static str,
) -> ConnectionModelError {
    ConnectionModelError::new(code, field, detail)
}

/// Check every server a typed route goes through, first one first.
pub fn validate_jump_route(jumps: &[String]) -> Result<(), ConnectionModelError> {
    if jumps.len() > MAX_DIRECT_OPENSSH_JUMPS {
        return Err(error(
            ConnectionModelErrorCode::LimitExceeded,
            "typed_route.proxy_jump",
            "the SSH route exceeds the fixed jump ceiling",
        ));
    }
    if jumps.iter().map(String::len).sum::<usize>() > MAX_DIRECT_OPENSSH_ROUTE_BYTES {
        return Err(error(
            ConnectionModelErrorCode::LimitExceeded,
            "typed_route.proxy_jump",
            "the SSH route exceeds the fixed byte ceiling",
        ));
    }
    jumps.iter().try_for_each(|jump| validate_jump_token(jump))
}

/// Check that a key file path means the same thing to `ssh` and, between double
/// quotes, to every shell a pane can run: POSIX shells, fish, PowerShell and
/// `cmd`. That leaves letters, digits, spaces and plain punctuation. `$`, `%`
/// and a backquote are expanded by one of them, and a backslash is an escape in
/// some and a separator in others.
pub fn validate_key_file(path: &str) -> Result<(), ConnectionModelError> {
    if path.len() > MAX_KEY_FILE_BYTES {
        return Err(error(
            ConnectionModelErrorCode::LimitExceeded,
            "typed_route.key_file",
            "the key file path exceeds the fixed byte ceiling",
        ));
    }
    let plain = |character: char| {
        character.is_alphanumeric()
            || matches!(
                character,
                ' ' | '/'
                    | '.'
                    | '_'
                    | '-'
                    | '~'
                    | ':'
                    | '@'
                    | '+'
                    | '='
                    | ','
                    | '('
                    | ')'
            )
    };
    if path.is_empty()
        || path.starts_with(['-', ' '])
        || path.ends_with([' ', '/'])
        || !path.chars().all(plain)
    {
        return Err(error(
            ConnectionModelErrorCode::UnsafeText,
            "typed_route.key_file",
            "the key file must be one plain path",
        ));
    }
    Ok(())
}

/// The identity of a profile that signs in with the key file at `path`.
pub fn key_file_identity(path: &str) -> Result<IdentityReference, ConnectionModelError> {
    validate_key_file(path)?;
    Ok(IdentityReference {
        kind: IdentityKind::EncryptedFile,
        reference: OpaqueReference::new(KEY_FILE_IDENTITY_OWNER),
        public_label: path.to_owned(),
        owner: KEY_FILE_IDENTITY_OWNER.into(),
    })
}

/// The key file path an identity holds, if it holds one.
pub fn key_file(identity: &IdentityReference) -> Option<&str> {
    (identity.owner == KEY_FILE_IDENTITY_OWNER
        && identity.kind == IdentityKind::EncryptedFile)
        .then_some(identity.public_label.as_str())
}

/// What a typed profile adds to its address.
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
pub(super) struct TypedRoute {
    jumps: Vec<String>,
    key_file: Option<String>,
}

impl TypedRoute {
    pub(super) fn read(
        profile: &ConnectionProfileV1,
        jumps: &[String],
    ) -> Result<Self, ConnectionModelError> {
        validate_jump_route(jumps)?;
        let key_file = key_file(&profile.identity).map(str::to_owned);
        if let Some(path) = &key_file {
            validate_key_file(path)?;
        } else if profile.identity.owner == KEY_FILE_IDENTITY_OWNER {
            return Err(error(
                ConnectionModelErrorCode::InvalidPolicy,
                "typed_route.key_file",
                "a key file identity must be of the file kind",
            ));
        }
        Ok(Self {
            jumps: jumps.to_vec(),
            key_file,
        })
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.jumps.is_empty() && self.key_file.is_none()
    }

    pub(super) const fn jump_count(&self) -> usize {
        self.jumps.len()
    }

    /// Add the route and the key to the validated arguments of a direct one,
    /// before their last argument, which is the destination.
    pub(super) fn extend(&self, mut arguments: Vec<String>) -> Vec<String> {
        let destination = arguments.pop();
        if !self.jumps.is_empty() {
            arguments.retain(|argument| !ROUTE_RESETS.contains(&argument.as_str()));
            arguments.extend(["-J".into(), self.jumps.join(",")]);
        }
        if let Some(path) = &self.key_file {
            // Without this, an agent offers its own keys first, and a server
            // that allows few attempts closes the connection before this one.
            arguments.extend(["-oIdentitiesOnly=yes".into(), "-i".into(), path.clone()]);
        }
        arguments.extend(destination);
        arguments
    }
}

/// Write one argument so that any shell a pane can run passes it on unchanged.
///
/// A space splits a word and a bracket is a pattern in some of them, and a comma
/// list after a dash is a syntax error in PowerShell. `=` and `@` mean something
/// at the start of a word only. Everything written here was validated, so nothing
/// in it is special between double quotes.
pub(super) fn push_argument(text: &mut String, argument: &str) {
    let option = argument.starts_with('-');
    let bare = |character: char| {
        character.is_ascii_alphanumeric()
            || matches!(
                character,
                '/' | '.' | '_' | '-' | '~' | ':' | '@' | '+' | '='
            )
            || character == ',' && !option
    };
    let plain = argument.chars().all(bare) && !argument.starts_with(['=', '@', '+']);
    let quote = if plain { "" } else { "\"" };
    text.push_str(quote);
    text.push_str(argument);
    text.push_str(quote);
}
