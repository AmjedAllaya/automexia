//! What happens when a session is asked to start in a folder it cannot use: it
//! starts in the default folder, and the user is told once.

use rio_backend::error::{RioError, RioErrorLevel, RioErrorType};
use rio_backend::event::{EventListener, RioEvent, WindowId};
use std::sync::{Mutex, PoisonError};

/// Folders already explained, so that one bad setting does not open a dialog
/// for every new tab.
static EXPLAINED: Mutex<Vec<String>> = Mutex::new(Vec::new());
const MAX_EXPLAINED: usize = 32;

pub(super) fn explain<T: EventListener>(
    directory: &str,
    event_proxy: &T,
    window_id: WindowId,
) {
    // The folder is the user's own and stays out of the log.
    tracing::warn!("the start folder cannot be used; starting in the default folder");
    {
        let mut explained = EXPLAINED.lock().unwrap_or_else(PoisonError::into_inner);
        if explained.len() >= MAX_EXPLAINED
            || explained.iter().any(|known| known == directory)
        {
            return;
        }
        explained.push(directory.to_owned());
    }
    event_proxy.send_event(
        RioEvent::ReportToAssistant(RioError {
            report: RioErrorType::WorkingDirectoryUnavailable(directory.to_owned()),
            level: RioErrorLevel::Warning,
        }),
        window_id,
    );
}
