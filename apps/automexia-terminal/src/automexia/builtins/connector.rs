//! Host bindings for the first-party AI app connector.
//!
//! The extension lives in its own crate and knows nothing of this application.
//! This file is the whole of what the application says to it: which switches in
//! the extension list are on, how help text is wrapped, where drafted comments
//! and saved chats live, and the one registration the extension host accepts.
//! It offers the `mcp` command and nothing else, so it runs only when the
//! person, or an AI app they set up, starts it.

pub use automexia_connector::{ID, MANIFEST};

use automexia_connector::command::{provider, HostFacts};
use automexia_connector::tools::Switches;

use super::{chats, review};
use crate::automexia::extension_host::Registration;
use crate::automexia::{desktop_open, state};

/// The person's explicit choice in the extension list, or the manifest's
/// default. A machine without a configuration directory keeps the default.
fn enabled() -> bool {
    state::explicit_choice(&MANIFEST).unwrap_or(MANIFEST.default_enabled)
}

/// The extension's offer to the extension host.
pub fn registration() -> Registration {
    Registration {
        extension_id: ID,
        environment: None,
        command: Some(provider(HostFacts {
            switches: Switches {
                connector: enabled,
                reviews: review::enabled,
                chats: chats::enabled,
            },
            present_help: crate::cli::present_help,
            open_address: desktop_open::open,
            drafts: review::drafts,
            draft_files: review::FILES,
            chats: chats::folder,
            chat_files: chats::FILES,
        })),
        decisions: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automexia::extension_host::ExtensionHost;

    #[test]
    fn it_offers_the_mcp_command_and_is_off_until_turned_on() {
        let host = ExtensionHost::new(vec![registration()]).expect("a registry");
        let names: Vec<_> = host.commands().map(|surface| surface.name).collect();
        assert_eq!(names, ["mcp"]);
        assert_eq!(host.assigned_variable_names().count(), 0);
        assert!(!std::hint::black_box(MANIFEST).default_enabled);
    }
}
