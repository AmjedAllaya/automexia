//! In-app updates ([ADR 0114](../../../docs/adr/0114-in-app-updates.md)).

use serde::{Deserialize, Serialize};

/// Nothing here installs anything: installing is always the person's choice.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Updates {
    /// Ask once a day whether a newer release is published. Off until the
    /// person turns it on.
    #[serde(default, rename = "check-automatically")]
    pub check_automatically: bool,
}
