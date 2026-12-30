//! Editing an agent's hook configuration, only when the user asks.
//!
//! Hooks are installed by an explicit command that can preview its change,
//! keeps a backup of the original file and can be undone. The functions here
//! work on text; [`apply`] is the one place that writes a file, to a path the
//! caller chose. Nothing outside the named file is touched.
//!
//! Hooks sit in a top-level `hooks` object, keyed by event name. Claude Code,
//! Codex and Qwen Code list matcher groups of handlers there; Copilot CLI lists
//! the handlers themselves (see [`HookLayout`]). Entries added by Automexia are
//! recognized by their command text, so installing again updates them in place
//! and uninstalling removes exactly them.

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::adapter::{adapter_for, HookLayout};
use crate::agent::AgentKind;

/// Marks a command as Automexia's. Both command styles contain it.
const MARKER: &str = " agent hook --agent ";
const BACKUP_SUFFIX: &str = ".automexia-backup";

/// The shell a hook command is written for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandStyle {
    /// `sh`, `bash` and Git Bash. This is also what WSL and macOS use.
    Posix,
    /// Windows PowerShell and PowerShell 7.
    PowerShell,
}

/// The environment variable Automexia sets in each pane to the console entry
/// point for hooks. On Windows that is the `amx` launcher, because the desktop
/// executable uses the GUI subsystem and may not keep the pipes an agent hands
/// to a hook; the launcher forwards them unchanged.
pub const CLI_ENV: &str = "AUTOMEXIA_AGENT_CLI";
/// The environment variable that holds the desktop executable's path.
pub const FALLBACK_CLI_ENV: &str = "AUTOMEXIA_CLI";

/// The command a hook runs. It finds Automexia through `AUTOMEXIA_AGENT_CLI`,
/// then `AUTOMEXIA_CLI`, which Automexia sets in every pane it starts
/// (translated into a Linux path inside WSL), and falls back to `automexia` on
/// the `PATH`.
///
/// The command always ends in a successful exit. Claude Code reads exit code 2
/// as "block this tool call", and on Windows without Git Bash any code other
/// than 0 or 2 also blocks. A missing or older Automexia must never do that, so
/// the hook only ever speaks through its output.
pub fn hook_command(agent: AgentKind, style: CommandStyle) -> String {
    match style {
        CommandStyle::Posix => {
            format!(
            "\"${{{CLI_ENV}:-${{{FALLBACK_CLI_ENV}:-automexia}}}}\"{MARKER}{} || exit 0",
            agent.id()
        )
        }
        CommandStyle::PowerShell => format!(
            "$c = if ($env:{CLI_ENV}) {{ $env:{CLI_ENV} }} elseif ($env:{FALLBACK_CLI_ENV}) {{ $env:{FALLBACK_CLI_ENV} }} else {{ 'automexia' }}; & $c{MARKER}{}; exit 0",
            agent.id()
        ),
    }
}

/// The result of planning a change.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    /// The complete new file, or `None` when nothing needs to change.
    pub new_text: Option<String>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

impl Plan {
    pub fn is_noop(&self) -> bool {
        self.new_text.is_none()
    }
}

/// The existing file cannot be edited safely.
#[derive(Debug, Eq, PartialEq)]
pub struct InstallError(String);

impl fmt::Display for InstallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for InstallError {}

fn refuse(message: impl Into<String>) -> InstallError {
    InstallError(message.into())
}

/// Add Automexia's hooks for `agent` to `existing`, replacing earlier ones.
///
/// `style` is the shell for the main command. Claude Code is told which shell
/// that is through the `shell` field of its hook handler. Codex also gets a
/// PowerShell override for native Windows, in the `commandWindows` field its
/// documentation defines.
pub fn plan_install(
    existing: Option<&str>,
    agent: AgentKind,
    style: CommandStyle,
) -> Result<Plan, InstallError> {
    let mut root = parse(existing)?;
    strip_ours(&mut root)?;
    if let HookLayout::Flat { version } = adapter_for(agent).layout() {
        root.entry("version").or_insert_with(|| json!(version));
    }
    let hooks = hooks_object(&mut root)?;
    let mut added = Vec::new();
    let adapter = adapter_for(agent);
    for registration in adapter.registrations() {
        let mut handler = json!({ "type": "command" });
        let command = || Value::String(hook_command(agent, style));
        match agent {
            // Claude Code runs a command in Git Bash when it is installed and
            // in PowerShell otherwise, so the shell is always named. Qwen
            // Code takes the same field.
            AgentKind::ClaudeCode | AgentKind::QwenCode => {
                handler["command"] = command();
                handler["shell"] = Value::String(
                    match style {
                        CommandStyle::Posix => "bash",
                        CommandStyle::PowerShell => "powershell",
                    }
                    .to_owned(),
                );
            }
            // Codex has a separate command for native Windows.
            AgentKind::Codex => {
                handler["command"] = command();
                handler["commandWindows"] =
                    Value::String(hook_command(agent, CommandStyle::PowerShell));
            }
            // Copilot picks the command for the system it runs on.
            AgentKind::Copilot => {
                handler["bash"] = Value::String(hook_command(agent, CommandStyle::Posix));
                handler["powershell"] =
                    Value::String(hook_command(agent, CommandStyle::PowerShell));
            }
        }
        if let Some(seconds) = registration.timeout_seconds {
            let key = match agent {
                AgentKind::Copilot => "timeoutSec",
                _ => "timeout",
            };
            handler[key] = json!(seconds);
        }
        let entry = match adapter.layout() {
            HookLayout::Grouped => {
                let mut group = Map::new();
                if let Some(matcher) = registration.matcher {
                    group.insert("matcher".into(), Value::String(matcher.to_owned()));
                }
                group.insert("hooks".into(), Value::Array(vec![handler]));
                Value::Object(group)
            }
            HookLayout::Flat { .. } => {
                if let Some(matcher) = registration.matcher {
                    handler["matcher"] = Value::String(matcher.to_owned());
                }
                handler
            }
        };
        let slot = hooks
            .entry(registration.event)
            .or_insert_with(|| Value::Array(Vec::new()));
        slot.as_array_mut()
            .ok_or_else(|| {
                refuse(format!(
                    "`hooks.{}` is not a list; fix it by hand first",
                    registration.event
                ))
            })?
            .push(entry);
        added.push(registration.event.to_owned());
    }
    finish(existing, root, added, Vec::new())
}

/// Remove every hook Automexia added from `existing`.
pub fn plan_uninstall(existing: Option<&str>) -> Result<Plan, InstallError> {
    let mut root = parse(existing)?;
    let removed = strip_ours(&mut root)?;
    finish(existing, root, Vec::new(), removed)
}

/// For each event the agent needs, whether Automexia's hook is present.
pub fn status(
    existing: Option<&str>,
    agent: AgentKind,
) -> Result<Vec<(&'static str, bool)>, InstallError> {
    let mut root = parse(existing)?;
    let present = strip_ours(&mut root)?;
    Ok(adapter_for(agent)
        .registrations()
        .iter()
        .map(|r| (r.event, present.iter().any(|e| e == r.event)))
        .collect())
}

fn parse(existing: Option<&str>) -> Result<Map<String, Value>, InstallError> {
    match existing.map(str::trim).filter(|text| !text.is_empty()) {
        None => Ok(Map::new()),
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(map)) => Ok(map),
            Ok(_) => Err(refuse(
                "the file is JSON but not an object; leaving it alone",
            )),
            Err(error) => Err(refuse(format!(
                "the file is not valid JSON ({error}); leaving it alone"
            ))),
        },
    }
}

fn hooks_object(
    root: &mut Map<String, Value>,
) -> Result<&mut Map<String, Value>, InstallError> {
    root.entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| refuse("`hooks` is not an object; fix it by hand first"))
}

fn is_ours(handler: &Value) -> bool {
    ["command", "commandWindows", "bash", "powershell"]
        .iter()
        .any(|key| {
            handler
                .get(key)
                .and_then(Value::as_str)
                .is_some_and(|command| command.contains(MARKER))
        })
}

/// Remove our handlers and any group or event left empty. Returns the events
/// that held one.
fn strip_ours(root: &mut Map<String, Value>) -> Result<Vec<String>, InstallError> {
    let mut removed = Vec::new();
    let Some(hooks) = root.get_mut("hooks") else {
        return Ok(removed);
    };
    let hooks = hooks
        .as_object_mut()
        .ok_or_else(|| refuse("`hooks` is not an object; fix it by hand first"))?;
    for (event, groups) in hooks.iter_mut() {
        let groups = groups.as_array_mut().ok_or_else(|| {
            refuse(format!(
                "`hooks.{event}` is not a list; fix it by hand first"
            ))
        })?;
        let before = groups.len();
        // In a flat file the entry is the handler itself.
        groups.retain(|entry| !is_ours(entry));
        if groups.len() != before {
            removed.push(event.clone());
        }
        for group in groups.iter_mut() {
            if let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                let before = handlers.len();
                handlers.retain(|handler| !is_ours(handler));
                if handlers.len() != before {
                    removed.push(event.clone());
                }
            }
        }
        groups.retain(|group| {
            group
                .get("hooks")
                .and_then(Value::as_array)
                .is_none_or(|handlers| !handlers.is_empty())
        });
    }
    hooks.retain(|_, groups| groups.as_array().is_none_or(|groups| !groups.is_empty()));
    // A file that states its version keeps an empty list, which stays valid.
    if hooks.is_empty() && !root.contains_key("version") {
        root.remove("hooks");
    }
    Ok(removed)
}

fn finish(
    existing: Option<&str>,
    root: Map<String, Value>,
    added: Vec<String>,
    removed: Vec<String>,
) -> Result<Plan, InstallError> {
    let unchanged = match existing.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => {
            serde_json::from_str::<Value>(text).ok() == Some(Value::Object(root.clone()))
        }
        None => root.is_empty(),
    };
    if unchanged {
        return Ok(Plan {
            new_text: None,
            added: Vec::new(),
            removed: Vec::new(),
        });
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|error| refuse(error.to_string()))?;
    text.push('\n');
    Ok(Plan {
        new_text: Some(text),
        added,
        removed,
    })
}

/// Write a plan to `path`, keeping the original once as `<path>.automexia-backup`.
pub fn apply(path: &Path, plan: &Plan) -> io::Result<Option<PathBuf>> {
    let Some(text) = &plan.new_text else {
        return Ok(None);
    };
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let backup = (path.exists()).then(|| {
        let mut name = path
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_default();
        name.push(BACKUP_SUFFIX);
        path.with_file_name(name)
    });
    if let Some(backup) = &backup {
        if !backup.exists() {
            fs::copy(path, backup)?;
        }
    }
    let mut temporary_name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    temporary_name.push(".automexia-tmp");
    let temporary = path.with_file_name(temporary_name);
    let mut file = fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)?;
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(agent: AgentKind) -> String {
        plan_install(None, agent, CommandStyle::Posix)
            .unwrap()
            .new_text
            .unwrap()
    }

    fn value(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn installing_into_nothing_creates_every_registered_event() {
        for agent in AgentKind::ALL {
            let plan = plan_install(None, agent, CommandStyle::Posix).unwrap();
            let json = value(plan.new_text.as_ref().unwrap());
            let expected: Vec<_> = adapter_for(agent)
                .registrations()
                .iter()
                .map(|r| r.event)
                .collect();
            assert_eq!(plan.added, expected);
            let posix = format!(
                "\"${{AUTOMEXIA_AGENT_CLI:-${{AUTOMEXIA_CLI:-automexia}}}}\" agent hook --agent {} || exit 0",
                agent.id()
            );
            for event in expected {
                let command = match adapter_for(agent).layout() {
                    HookLayout::Grouped => {
                        &json["hooks"][event][0]["hooks"][0]["command"]
                    }
                    HookLayout::Flat { .. } => &json["hooks"][event][0]["bash"],
                };
                assert_eq!(command.as_str(), Some(posix.as_str()), "{event}");
            }
        }
    }

    #[test]
    fn copilot_gets_a_versioned_file_with_a_command_for_each_system() {
        let json = value(&installed(AgentKind::Copilot));
        assert_eq!(json["version"], 1);
        let request = &json["hooks"]["PermissionRequest"][0];
        assert_eq!(request["type"], "command");
        assert_eq!(request["timeoutSec"], 600);
        assert!(request["powershell"]
            .as_str()
            .unwrap()
            .contains("agent hook --agent copilot; exit 0"));
        assert!(request.get("command").is_none() && request.get("hooks").is_none());
        assert_eq!(
            json["hooks"]["Notification"][0]["matcher"],
            "permission_prompt|elicitation_dialog"
        );
    }

    #[test]
    fn a_flat_file_keeps_other_hooks_and_stays_valid_without_ours() {
        let user = r#"{"version":1,"hooks":{"PreToolUse":[{"type":"command","bash":"my-linter"}]}}"#;
        let install =
            plan_install(Some(user), AgentKind::Copilot, CommandStyle::Posix).unwrap();
        let installed_text = install.new_text.unwrap();
        let json = value(&installed_text);
        assert_eq!(json["hooks"]["PreToolUse"].as_array().unwrap().len(), 2);
        assert_eq!(json["hooks"]["PreToolUse"][0]["bash"], "my-linter");
        assert!(plan_install(
            Some(&installed_text),
            AgentKind::Copilot,
            CommandStyle::Posix
        )
        .unwrap()
        .is_noop());
        assert!(status(Some(&installed_text), AgentKind::Copilot)
            .unwrap()
            .iter()
            .all(|(_, present)| *present));

        let removed = plan_uninstall(Some(&installed_text)).unwrap();
        assert_eq!(value(&removed.new_text.unwrap()), value(user));
        // A file that held only Automexia's hooks stays one Copilot accepts.
        let only_ours = installed(AgentKind::Copilot);
        let emptied = plan_uninstall(Some(&only_ours)).unwrap().new_text.unwrap();
        assert_eq!(value(&emptied), json!({ "version": 1, "hooks": {} }));
    }

    #[test]
    fn timeouts_are_written_only_where_an_agent_needs_one() {
        let codex = value(&installed(AgentKind::Codex));
        for event in ["Interrupt", "SessionEnd"] {
            assert_eq!(
                codex["hooks"][event][0]["hooks"][0]["timeout"], 3,
                "{event}"
            );
        }
        let json = value(&installed(AgentKind::ClaudeCode));
        for registration in adapter_for(AgentKind::ClaudeCode).registrations() {
            assert!(
                json["hooks"][registration.event][0]["hooks"][0]
                    .get("timeout")
                    .is_none(),
                "{}",
                registration.event
            );
        }
        for registration in adapter_for(AgentKind::Codex).registrations() {
            let handler = &codex["hooks"][registration.event][0]["hooks"][0];
            assert_eq!(
                handler.get("timeout").is_some(),
                registration.timeout_seconds.is_some(),
                "{}",
                registration.event
            );
        }
    }

    #[test]
    fn claude_notifications_are_limited_to_the_prompts_that_need_the_user() {
        let json = value(&installed(AgentKind::ClaudeCode));
        let matcher = json["hooks"]["Notification"][0]["matcher"]
            .as_str()
            .unwrap();
        let types: Vec<_> = matcher.split('|').collect();
        for needs_the_user in ["permission_prompt", "idle_prompt", "elicitation_dialog"] {
            assert!(types.contains(&needs_the_user), "{needs_the_user}");
        }
        for informational in ["auth_success", "agent_completed", "plugin_notification"] {
            assert!(!types.contains(&informational), "{informational}");
        }
        assert!(json["hooks"]["PreToolUse"][0].get("matcher").is_none());
        assert!(json["hooks"]["PreToolUse"][0]["hooks"][0]
            .get("commandWindows")
            .is_none());
    }

    #[test]
    fn codex_also_gets_a_windows_override() {
        let json = value(&installed(AgentKind::Codex));
        let handler = &json["hooks"]["PermissionRequest"][0]["hooks"][0];
        assert!(handler["commandWindows"]
            .as_str()
            .unwrap()
            .starts_with("$c = if ($env:AUTOMEXIA_AGENT_CLI)"));
        assert!(json["hooks"].get("Notification").is_none());
    }

    #[test]
    fn installing_twice_changes_nothing_and_keeps_other_settings() {
        let user = r#"{
            "model": "keep-me",
            "hooks": { "PreToolUse": [ { "matcher": "Bash", "hooks": [ { "type": "command", "command": "my-linter" } ] } ] }
        }"#;
        let first =
            plan_install(Some(user), AgentKind::ClaudeCode, CommandStyle::Posix).unwrap();
        let text = first.new_text.clone().unwrap();
        let json = value(&text);
        assert_eq!(json["model"], "keep-me");
        let groups = json["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0]["hooks"][0]["command"], "my-linter");
        let second =
            plan_install(Some(&text), AgentKind::ClaudeCode, CommandStyle::Posix)
                .unwrap();
        assert!(
            second.is_noop(),
            "a second install must not change the file"
        );
    }

    #[test]
    fn reinstalling_with_another_shell_updates_in_place() {
        let first = installed(AgentKind::ClaudeCode);
        let plan = plan_install(
            Some(&first),
            AgentKind::ClaudeCode,
            CommandStyle::PowerShell,
        )
        .unwrap();
        let json = value(&plan.new_text.unwrap());
        assert_eq!(json["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert!(json["hooks"]["Stop"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .starts_with("$c = if ("));
        assert_eq!(
            json["hooks"]["Stop"][0]["hooks"][0]["shell"], "powershell",
            "the shell is named so Git Bash being present or absent does not matter"
        );
    }

    #[test]
    fn claude_is_told_which_shell_the_command_is_written_for() {
        let json = value(&installed(AgentKind::ClaudeCode));
        for event in json["hooks"].as_object().unwrap().values() {
            assert_eq!(event[0]["hooks"][0]["shell"], "bash");
        }
        let codex = value(&installed(AgentKind::Codex));
        for event in codex["hooks"].as_object().unwrap().values() {
            assert!(event[0]["hooks"][0].get("shell").is_none());
        }
    }

    #[test]
    fn uninstalling_removes_only_our_entries_and_leaves_the_rest() {
        let user = r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"my-notifier"}]}]},"x":1}"#;
        let with = plan_install(Some(user), AgentKind::ClaudeCode, CommandStyle::Posix)
            .unwrap()
            .new_text
            .unwrap();
        let plan = plan_uninstall(Some(&with)).unwrap();
        assert!(plan.removed.contains(&"PermissionRequest".to_owned()));
        assert_eq!(value(&plan.new_text.unwrap()), value(user));
    }

    #[test]
    fn uninstalling_a_clean_or_missing_file_is_a_noop() {
        assert!(plan_uninstall(None).unwrap().is_noop());
        assert!(plan_uninstall(Some("{}")).unwrap().is_noop());
        assert!(plan_uninstall(Some(
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"mine"}]}]}}"#
        ))
        .unwrap()
        .is_noop());
    }

    #[test]
    fn uninstalling_everything_removes_the_empty_hooks_key() {
        let text = installed(AgentKind::Codex);
        let json = value(&plan_uninstall(Some(&text)).unwrap().new_text.unwrap());
        assert_eq!(json, serde_json::json!({}));
    }

    #[test]
    fn files_that_cannot_be_edited_safely_are_refused() {
        for bad in [
            "not json",
            "[]",
            r#"{"hooks": []}"#,
            r#"{"hooks": {"Stop": {}}}"#,
        ] {
            assert!(
                plan_install(Some(bad), AgentKind::Codex, CommandStyle::Posix).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn status_reports_each_event() {
        let text = installed(AgentKind::ClaudeCode);
        assert!(status(Some(&text), AgentKind::ClaudeCode)
            .unwrap()
            .iter()
            .all(|(_, present)| *present));
        let missing = status(None, AgentKind::Codex).unwrap();
        assert!(missing.iter().all(|(_, present)| !present) && !missing.is_empty());
    }

    #[test]
    fn applying_writes_atomically_and_keeps_the_first_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("settings.json");
        let first =
            plan_install(None, AgentKind::ClaudeCode, CommandStyle::Posix).unwrap();
        assert_eq!(
            apply(&path, &first).unwrap(),
            None,
            "nothing to back up yet"
        );
        let original = fs::read_to_string(&path).unwrap();
        let removal = plan_uninstall(Some(&original)).unwrap();
        let backup = apply(&path, &removal).unwrap().unwrap();
        assert_eq!(fs::read_to_string(&backup).unwrap(), original);
        let again = plan_install(
            fs::read_to_string(&path).ok().as_deref(),
            AgentKind::ClaudeCode,
            CommandStyle::Posix,
        )
        .unwrap();
        apply(&path, &again).unwrap();
        assert_eq!(
            fs::read_to_string(&backup).unwrap(),
            original,
            "the first backup is never overwritten"
        );
        assert!(!dir
            .path()
            .join("nested")
            .join("settings.json.automexia-tmp")
            .exists());
    }

    #[test]
    fn a_noop_plan_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(
            apply(
                &path,
                &Plan {
                    new_text: None,
                    added: vec![],
                    removed: vec![]
                }
            )
            .unwrap(),
            None
        );
        assert!(!path.exists());
    }
}
