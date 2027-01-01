//! The server in the SSH picker's search field.
//!
//! The picker has one field. Text in it is a search until it reads as an address
//! or as an `ssh` command; then it is also a server that can be used or saved as
//! it stands. Pure: nothing here resolves a name or starts anything.
use super::direct_openssh::{
    prepare_literal_server, split_literal_destination, LiteralServer,
};
use super::ssh_line::{parse_words, split_words, without_program, SshLine, SshLineError};
use automexia_connectivity::connections::{
    AuthState, DirectOpenSshPreparation, EnvironmentRisk, ProviderKind,
};
use automexia_ui_model::connection_hub::{ConnectionSummary, UNCLASSIFIED_ENVIRONMENT};
use std::borrow::Cow;

/// The identifier of the typed server's row. Saved and configured connections
/// have a prefix, so it never stands for one of them.
pub const TYPED_SERVER_ID: &str = "typed-server";

/// A server as typed or pasted, not saved anywhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedServer {
    line: SshLine,
    address: String,
    /// The text can only be an address, so its row comes before any match.
    leads: bool,
}

impl TypedServer {
    /// `[user@]host[:port]`.
    pub fn address(&self) -> &str {
        &self.address
    }

    pub(super) const fn line(&self) -> &SshLine {
        &self.line
    }

    /// The jump hosts it goes through, first one first.
    pub fn jumps(&self) -> &[String] {
        &self.line.jumps
    }

    /// Whether a saved connection with this address and way to sign in is the
    /// same one. Its route is not in the lists, so one that is typed is new.
    pub(super) fn is(&self, saved: &ConnectionSummary) -> bool {
        self.line.jumps.is_empty()
            && self
                .line
                .key_file
                .as_ref()
                .is_none_or(|path| *path == saved.identity)
            && [&saved.target, &saved.display_name]
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&self.address))
    }

    /// Options of a pasted command that neither the prepared command nor a saved
    /// connection keeps, by name.
    pub fn left_out(&self) -> Vec<String> {
        let mut options = self.line.left_out.clone();
        if !self.line.forwards.is_empty() {
            options.push("port forwards".into());
        }
        options
    }

    pub(super) const fn leads(&self) -> bool {
        self.leads
    }

    /// The same preparation as for a host entered field by field.
    pub(super) fn prepare(&self) -> Option<DirectOpenSshPreparation> {
        prepare(&self.line).ok()
    }

    pub(super) fn summary(&self) -> ConnectionSummary {
        ConnectionSummary {
            id: TYPED_SERVER_ID.into(),
            display_name: self.address.clone(),
            provider: ProviderKind::Ssh,
            target: self.address.clone(),
            identity: self
                .line
                .key_file
                .clone()
                .unwrap_or_else(|| "OpenSSH agent or default identity".into()),
            environment: UNCLASSIFIED_ENVIRONMENT.into(),
            risk: EnvironmentRisk::Production,
            auth_state: AuthState::Unknown,
            favorite: false,
        }
    }
}

fn prepare(line: &SshLine) -> Result<DirectOpenSshPreparation, SshLineError> {
    prepare_literal_server(&LiteralServer {
        host: &line.host,
        user: line.user.as_deref().unwrap_or_default(),
        port: &line.port.map(|port| port.to_string()).unwrap_or_default(),
        jumps: &line.jumps,
        key_file: line.key_file.as_deref(),
    })
    .map_err(SshLineError::Destination)
}

/// Read the text as a server. `None` means it is only a search. A problem is
/// reported only for a whole `ssh` command, because half an address is just a
/// person still typing.
pub(super) fn read(text: &str) -> Option<Result<TypedServer, SshLineError>> {
    let words = match split_words(text) {
        Ok(words) => words,
        Err(error) => return starts_with_ssh(text).then_some(Err(error)),
    };
    let rest = without_program(&words);
    let whole_command = !rest.is_empty() && rest.len() < words.len();
    if !whole_command && words.len() != 1 {
        return None;
    }
    let server = parse_words(&words).and_then(|line| {
        let address = prepare(&line)?.profile().public_target.clone();
        Ok(TypedServer {
            leads: whole_command || only_an_address(&words[0], &line),
            line,
            address,
        })
    });
    match server {
        Ok(server) => Some(Ok(server)),
        Err(error) => whole_command.then_some(Err(error)),
    }
}

fn starts_with_ssh(text: &str) -> bool {
    text.split_whitespace()
        .find(|word| !matches!(*word, "$" | "%" | "#" | ">"))
        .is_some_and(super::ssh_line::names_ssh)
}

/// A user, a port or a numeric address; a bare name may also be a search.
fn only_an_address(word: &str, line: &SshLine) -> bool {
    word.contains("://")
        || split_literal_destination(word).is_some()
        || line.host.parse::<std::net::IpAddr>().is_ok()
}

/// A copied command often ends with a line break, or is continued with a
/// backslash. Text that is one command becomes one line; anything else is left
/// for the field to refuse.
pub(super) fn one_line(text: &str) -> Cow<'_, str> {
    if !text.contains(['\n', '\r']) {
        return Cow::Borrowed(text);
    }
    let joined = text
        .trim()
        .replace("\\\r\n", " ")
        .replace("\\\n", " ")
        .replace('\t', " ");
    Cow::Owned(joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(text: &str) -> TypedServer {
        read(text).unwrap().unwrap()
    }

    #[test]
    fn an_address_or_a_command_is_a_server_and_leads_the_list() {
        for (text, address) in [
            ("deploy@web.example.com", "deploy@web.example.com"),
            ("web.example.com:2222", "web.example.com:2222"),
            ("192.0.2.7", "192.0.2.7"),
            ("2001:db8::7", "[2001:db8::7]"),
            ("[2001:db8::7]:2222", "[2001:db8::7]:2222"),
            (
                "ssh://deploy@web.example.com:2222",
                "deploy@web.example.com:2222",
            ),
            (
                "ssh -p 2222 deploy@web.example.com",
                "deploy@web.example.com:2222",
            ),
            ("$ ssh web", "web"),
            ("  deploy@web  ", "deploy@web"),
        ] {
            let server = server(text);
            assert_eq!(server.address(), address, "{text}");
            assert!(server.leads(), "{text}");
            assert!(server.prepare().is_some(), "{text}");
        }
    }

    #[test]
    fn a_bare_name_is_a_server_that_gives_way_to_matches() {
        for text in ["web", "web.example.com"] {
            assert!(!server(text).leads(), "{text}");
        }
    }

    #[test]
    fn a_search_or_half_an_address_is_not_a_server() {
        for text in [
            "", "  ", "web prod", "deploy@", "web:", "web:0", "it's", "é", "-v", "ssh",
        ] {
            assert!(read(text).is_none(), "{text}");
        }
    }

    #[test]
    fn only_a_whole_command_reports_a_problem() {
        assert_eq!(
            read("ssh -W web:22 bastion").unwrap(),
            Err(SshLineError::ProxyCommand)
        );
        assert_eq!(read("ssh 'web").unwrap(), Err(SshLineError::UnclosedQuote));
        assert_eq!(read("ssh -p").unwrap(), Err(SshLineError::MissingValue));
    }

    #[test]
    fn what_the_command_loses_is_named() {
        assert_eq!(
            server("ssh -C -L 8080:db:80 ec2-user@web.example.com").left_out(),
            ["-C", "port forwards"]
        );
        assert!(server("ssh web").left_out().is_empty());
    }

    #[test]
    fn a_jump_host_and_a_key_file_are_used_as_they_stand() {
        // The pane's folder is the one the command was meant for.
        let typed = server("ssh -i \"web.pem\" -J bastion ec2-user@web.example.com");
        assert!(typed.left_out().is_empty());
        assert_eq!(typed.jumps(), ["bastion"]);
        assert_eq!(typed.summary().identity, "web.pem");
        let command = typed.prepare().unwrap().user_owned_command();
        assert!(command.ends_with(
            " -l ec2-user -J bastion -oIdentitiesOnly=yes -i web.pem web.example.com"
        ));
    }

    #[test]
    fn a_copied_command_becomes_one_line() {
        assert_eq!(one_line("web"), "web");
        assert_eq!(one_line("ssh web\n"), "ssh web");
        assert_eq!(
            one_line("ssh \\\n  -p 2222 \\\r\n  web\r\n"),
            "ssh    -p 2222    web"
        );
        // Two commands stay two lines, which the field refuses.
        assert_eq!(one_line("ssh web\nssh db\n"), "ssh web\nssh db");
    }
}
