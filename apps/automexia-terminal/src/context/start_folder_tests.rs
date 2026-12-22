//! The folder a new session starts in, checked with real processes: a folder
//! that cannot be used must not stop the session from starting.

use super::*;
use crate::event::VoidListener;
use std::sync::Mutex;

#[derive(Clone, Default)]
struct ReportRecorder {
    reports: Arc<Mutex<Vec<String>>>,
}

impl EventListener for ReportRecorder {
    fn send_event(&self, event: RioEvent, _: WindowId) {
        if let RioEvent::ReportToAssistant(error) = event {
            self.reports.lock().unwrap().push(error.report.to_string());
        }
    }
}

/// A shell that every supported system has, so a process really starts.
fn session_config(working_dir: &str) -> ContextManagerConfig {
    ContextManagerConfig {
        shell: Shell {
            program: Some(if cfg!(windows) { "cmd.exe" } else { "/bin/sh" }.into()),
            args: Vec::new(),
        },
        working_dir: Some(working_dir.into()),
        ..ContextManagerConfig::default()
    }
}

fn start_session<L>(listener: L, working_dir: &str) -> Context<L>
where
    L: EventListener + Clone + Send + 'static,
{
    ContextManager::create_context(
        (&Cursor::default(), false),
        listener,
        WindowId::from(131),
        0,
        ContextDimension::default(),
        &session_config(working_dir),
    )
    .unwrap_or_else(|error| panic!("the session must start: {error}"))
}

#[test]
fn session_starts_when_the_configured_folder_is_missing() {
    let parent = tempfile::tempdir().unwrap();
    let missing = parent.path().join("missing");

    let session = start_session(ReportRecorder::default(), missing.to_str().unwrap());

    assert_eq!(session.launch_descriptor.starting_directory(), None);
}

#[test]
fn a_leading_tilde_starts_the_session_in_the_home_folder() {
    let home = dirs::home_dir().unwrap();

    let session = start_session(ReportRecorder::default(), "~");

    assert_eq!(
        session.launch_descriptor.starting_directory(),
        home.to_str()
    );
}

#[test]
fn a_missing_folder_is_explained_once() {
    let parent = tempfile::tempdir().unwrap();
    let missing = parent.path().join("missing");
    let missing = missing.to_str().unwrap();
    let listener = ReportRecorder::default();

    let _first = start_session(listener.clone(), missing);
    let _second = start_session(listener.clone(), missing);

    let reports = listener.reports.lock().unwrap();
    assert_eq!(reports.len(), 1, "one explanation, not one per tab");
    // A long folder name is shown on more than one line.
    assert!(reports[0].replace('\n', "").contains(missing));
}

// A shell that sits in a folder which has since been removed reports that
// folder to new tabs, so they must fall back to the configured one.
#[cfg(unix)]
#[test]
fn a_new_tab_falls_back_when_the_inherited_folder_is_gone() {
    let parent = tempfile::tempdir().unwrap();
    let configured = parent.path().join("configured");
    let removed = parent.path().join("removed");
    std::fs::create_dir(&configured).unwrap();
    std::fs::create_dir(&removed).unwrap();

    let mut manager =
        ContextManager::start_with_capacity(2, VoidListener {}, WindowId::from(132))
            .unwrap();
    *manager.current_mut() = start_session(VoidListener {}, removed.to_str().unwrap());
    manager.config = session_config(configured.to_str().unwrap());
    manager.config.cwd = true;
    std::fs::remove_dir(&removed).unwrap();

    manager.add_context(true, 1);

    assert_eq!(manager.len(), 2, "the new tab must open");
    assert_eq!(
        manager.current().launch_descriptor.starting_directory(),
        configured.to_str()
    );
}
