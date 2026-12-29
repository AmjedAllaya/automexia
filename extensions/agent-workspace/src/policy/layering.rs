//! Rule sets that combine, and what can be said about one without running it.
//!
//! A company can distribute a *managed* rule set that a person cannot edit.
//! It is layered over the person's own rules with one principle: the most
//! restrictive answer wins. Nothing a person writes can loosen what the
//! managed layer denies or asks about.
//!
//! This is a child module of [`super`] so it can read the private rule types
//! without widening them.

use serde::{Deserialize, Serialize};

use super::{DefaultAction, Rule, RuleAction, RuleSet, TimeoutAction, MATCH};

/// Whether the person's own `allow` rules still count under a managed policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UserAllow {
    /// Both layers may allow; deny and ask from either layer still win.
    Keep,
    /// Only the managed layer may allow.
    Ignore,
}

/// A count of what a rule set holds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleSummary {
    pub rules: usize,
    pub allow: usize,
    pub ask: usize,
    pub deny: usize,
    /// `ask`, `defer` or `deny`: what happens when no rule decides.
    pub default: &'static str,
}

/// Something worth a second look in a rule set. Never an error.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleNote {
    /// The rule concerned, or `None` for a note about the whole set.
    pub rule: Option<String>,
    pub message: String,
}

/// Shell tools by the names agents give them. Mirrors `ToolCall::class`.
const SHELL_TOOLS: [&str; 4] = ["Bash", "PowerShell", "shell", "local_shell"];

impl UserAllow {
    pub const fn as_str(self) -> &'static str {
        match self {
            UserAllow::Keep => "keep",
            UserAllow::Ignore => "ignore",
        }
    }
}

const fn strictness(default: DefaultAction) -> u8 {
    match default {
        DefaultAction::Defer => 0,
        DefaultAction::Ask => 1,
        DefaultAction::Deny => 2,
    }
}

fn stricter(a: DefaultAction, b: DefaultAction) -> DefaultAction {
    if strictness(a) >= strictness(b) {
        a
    } else {
        b
    }
}

impl RuleSet {
    /// Combine a managed layer with the person's rules.
    ///
    /// * Deny and ask rules from both layers stay, and keep beating allow.
    /// * Managed rules come first, so an audit entry names the managed rule
    ///   (its id gains a `managed.` prefix) when both layers would match.
    /// * The default is the stricter of the two (`deny`, then `ask`, then
    ///   `defer`), the approval wait is the shorter, and an unanswered
    ///   approval is denied if either layer says so.
    pub fn layered(managed: &RuleSet, user: &RuleSet, user_allow: UserAllow) -> RuleSet {
        let mut rules = Vec::with_capacity(managed.rules.len() + user.rules.len());
        for rule in &managed.rules {
            let mut rule = rule.clone();
            rule.id = format!("managed.{}", rule.id);
            rules.push(rule);
        }
        for rule in &user.rules {
            if user_allow == UserAllow::Ignore && rule.action == RuleAction::Allow {
                continue;
            }
            rules.push(rule.clone());
        }
        RuleSet {
            default: stricter(managed.default, user.default),
            approval_timeout: managed.approval_timeout.min(user.approval_timeout),
            on_timeout: if managed.on_timeout == TimeoutAction::Deny
                || user.on_timeout == TimeoutAction::Deny
            {
                TimeoutAction::Deny
            } else {
                TimeoutAction::Defer
            },
            rules,
        }
    }

    /// The rules to run under when a managed policy is expected but cannot be
    /// trusted: nothing is allowed without asking, whatever the person wrote.
    /// Deny rules and a stricter default are kept.
    pub fn tightened(&self) -> RuleSet {
        RuleSet {
            default: stricter(self.default, DefaultAction::Ask),
            approval_timeout: self.approval_timeout,
            on_timeout: self.on_timeout,
            rules: self
                .rules
                .iter()
                .filter(|rule| rule.action != RuleAction::Allow)
                .cloned()
                .collect(),
        }
    }

    /// Counts of what the set holds.
    pub fn summary(&self) -> RuleSummary {
        let count = |action: RuleAction| {
            self.rules
                .iter()
                .filter(|rule| rule.action == action)
                .count()
        };
        RuleSummary {
            rules: self.rules.len(),
            allow: count(RuleAction::Allow),
            ask: count(RuleAction::Ask),
            deny: count(RuleAction::Deny),
            default: match self.default {
                DefaultAction::Ask => "ask",
                DefaultAction::Defer => "defer",
                DefaultAction::Deny => "deny",
            },
        }
    }

    /// Choices that are legal but usually unintended.
    pub fn notes(&self) -> Vec<RuleNote> {
        let mut notes = Vec::new();
        for rule in &self.rules {
            if rule.action == RuleAction::Allow && allows_every_shell_command(rule) {
                notes.push(RuleNote {
                    rule: Some(rule.id.clone()),
                    message: "allows every command of a shell tool without asking; add a `command` list to narrow it".to_owned(),
                });
            }
        }
        if !self.rules.is_empty() && self.summary().deny == 0 {
            notes.push(RuleNote {
                rule: None,
                message: "has no deny rule, so nothing is blocked outright; consider denying secrets and destructive commands".to_owned(),
            });
        }
        notes
    }
}

fn allows_every_shell_command(rule: &Rule) -> bool {
    rule.commands.is_empty()
        && rule.paths.is_empty()
        && rule.tools.iter().any(|pattern| {
            SHELL_TOOLS
                .iter()
                .any(|name| pattern.matches_with(name, MATCH))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ToolCall;
    use crate::policy::Decision;

    fn bash(command: &str) -> ToolCall {
        ToolCall {
            name: "Bash".into(),
            command: Some(command.into()),
            paths: Vec::new(),
            plan: None,
            echo: None,
        }
    }

    fn write(path: &str) -> ToolCall {
        ToolCall {
            name: "Write".into(),
            command: None,
            paths: vec![path.into()],
            plan: None,
            echo: None,
        }
    }

    fn set(text: &str) -> RuleSet {
        RuleSet::parse(text).expect("rules parse")
    }

    const MANAGED: &str = r#"
version = 1
default = "ask"
approval-timeout-secs = 60
on-timeout = "deny"

[[rule]]
id = "no-force-push"
action = "deny"
tool = "Bash"
command = ["git push --force"]
reason = "Force pushes are blocked by policy."

[[rule]]
id = "ask-deploy"
action = "ask"
tool = "Bash"
command = ["deploy"]

[[rule]]
id = "read-ok"
action = "allow"
tool = "Read"
"#;

    const USER: &str = r#"
version = 1
default = "defer"
approval-timeout-secs = 300

[[rule]]
id = "mine-deploy"
action = "allow"
tool = "Bash"
command = ["deploy", "git push --force"]

[[rule]]
id = "mine-status"
action = "allow"
tool = "Bash"
command = ["git status"]
"#;

    #[test]
    fn managed_deny_beats_a_user_allow() {
        let rules = RuleSet::layered(&set(MANAGED), &set(USER), UserAllow::Keep);
        let verdict = rules.evaluate(&bash("git push --force origin main"));
        assert_eq!(verdict.decision, Decision::Deny);
        assert_eq!(verdict.rule.as_deref(), Some("managed.no-force-push"));
        assert_eq!(
            verdict.reason.as_deref(),
            Some("Force pushes are blocked by policy.")
        );
    }

    #[test]
    fn managed_ask_beats_a_user_allow() {
        let rules = RuleSet::layered(&set(MANAGED), &set(USER), UserAllow::Keep);
        let verdict = rules.evaluate(&bash("deploy staging"));
        assert_eq!(verdict.decision, Decision::Ask);
        assert_eq!(verdict.rule.as_deref(), Some("managed.ask-deploy"));
    }

    #[test]
    fn user_allow_still_works_where_the_managed_layer_is_silent() {
        let rules = RuleSet::layered(&set(MANAGED), &set(USER), UserAllow::Keep);
        let verdict = rules.evaluate(&bash("git status"));
        assert_eq!(verdict.decision, Decision::Allow);
        assert_eq!(verdict.rule.as_deref(), Some("mine-status"));
    }

    #[test]
    fn ignoring_user_allow_rules_leaves_only_managed_allows() {
        let rules = RuleSet::layered(&set(MANAGED), &set(USER), UserAllow::Ignore);
        assert_eq!(rules.evaluate(&bash("git status")).decision, Decision::Ask);
        let read = ToolCall {
            name: "Read".into(),
            command: None,
            paths: vec!["src/lib.rs".into()],
            plan: None,
            echo: None,
        };
        assert_eq!(rules.evaluate(&read).decision, Decision::Allow);
    }

    #[test]
    fn user_deny_still_applies_under_a_managed_policy() {
        let user = set(r#"
version = 1
[[rule]]
action = "deny"
tool = "Write"
path = ["**/.env"]
"#);
        let rules = RuleSet::layered(&set(MANAGED), &user, UserAllow::Keep);
        assert_eq!(rules.evaluate(&write("app/.env")).decision, Decision::Deny);
    }

    #[test]
    fn the_stricter_default_and_the_shorter_wait_win() {
        let rules = RuleSet::layered(&set(MANAGED), &set(USER), UserAllow::Keep);
        assert_eq!(rules.summary().default, "ask");
        assert_eq!(rules.approval_timeout().as_secs(), 60);
        assert_eq!(rules.on_timeout(), TimeoutAction::Deny);

        let deny_by_default = set("version = 1\ndefault = \"deny\"\n");
        let rules = RuleSet::layered(&set(MANAGED), &deny_by_default, UserAllow::Keep);
        assert_eq!(rules.summary().default, "deny");
        let rules = RuleSet::layered(&deny_by_default, &set(MANAGED), UserAllow::Keep);
        assert_eq!(rules.summary().default, "deny");
    }

    #[test]
    fn layering_is_never_more_permissive_than_either_layer_alone() {
        let calls = [
            bash("git status"),
            bash("deploy prod"),
            bash("git push --force"),
            bash("rm -rf /"),
            write("a/.env"),
            write("a/b.txt"),
        ];
        let managed = set(MANAGED);
        let user = set(USER);
        let layered = RuleSet::layered(&managed, &user, UserAllow::Keep);
        let rank = |decision: Decision| match decision {
            Decision::Allow => 0,
            Decision::Defer => 1,
            Decision::Ask => 2,
            Decision::Deny => 3,
        };
        for call in &calls {
            let combined = rank(layered.evaluate(call).decision);
            // Where the managed layer has an opinion that is not the default,
            // the combination is at least as strict.
            let managed_verdict = managed.evaluate(call);
            if managed_verdict.rule.is_some()
                && managed_verdict.decision != Decision::Allow
            {
                assert!(combined >= rank(managed_verdict.decision), "{call:?}");
            }
            let user_verdict = user.evaluate(call);
            if user_verdict.decision == Decision::Deny {
                assert_eq!(combined, rank(Decision::Deny), "{call:?}");
            }
        }
    }

    #[test]
    fn a_tightened_set_asks_about_what_was_allowed() {
        let user = set(USER);
        assert_eq!(user.evaluate(&bash("git status")).decision, Decision::Allow);
        let tight = user.tightened();
        assert_eq!(tight.evaluate(&bash("git status")).decision, Decision::Ask);
        assert_eq!(tight.summary().default, "ask");
        assert_eq!(tight.summary().allow, 0);
    }

    #[test]
    fn tightening_keeps_deny_rules_and_a_deny_default() {
        let user = set(r#"
version = 1
default = "deny"
[[rule]]
action = "deny"
tool = "Bash"
command = ["rm -rf"]
"#);
        let tight = user.tightened();
        assert_eq!(tight.summary().default, "deny");
        assert_eq!(tight.evaluate(&bash("rm -rf /")).decision, Decision::Deny);
    }

    #[test]
    fn summary_counts_each_action() {
        let summary = set(MANAGED).summary();
        assert_eq!(
            summary,
            RuleSummary {
                rules: 3,
                allow: 1,
                ask: 1,
                deny: 1,
                default: "ask"
            }
        );
    }

    #[test]
    fn notes_flag_a_blanket_shell_allow_and_a_missing_deny() {
        let blanket = set(r#"
version = 1
[[rule]]
id = "everything"
action = "allow"
tool = "Bash"
"#);
        let notes = blanket.notes();
        assert!(notes
            .iter()
            .any(|note| note.rule.as_deref() == Some("everything")));
        assert!(notes.iter().any(|note| note.rule.is_none()));
    }

    #[test]
    fn notes_are_quiet_for_a_narrow_rule_set() {
        assert!(set(MANAGED).notes().is_empty());
        assert!(RuleSet::default().notes().is_empty());
    }

    #[test]
    fn a_wildcard_tool_allow_is_a_blanket_allow() {
        let wide = set(r#"
version = 1
[[rule]]
id = "wide"
action = "allow"
tool = "*"
"#);
        assert!(wide
            .notes()
            .iter()
            .any(|note| note.rule.as_deref() == Some("wide")));
    }
}
