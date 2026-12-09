use rio_backend::{
    crosswords::{
        archive::{ContentStamp, DisplayArchive},
        Crosswords,
    },
    event::{sync::FairMutex, EventListener},
};
use std::sync::Arc;

type Capture = Arc<dyn Fn(usize) -> Option<DisplayArchive> + Send + Sync>;

/// Runtime-only capture capability. Serde skips it; archived input can never
/// manufacture a terminal reference or executable callback.
///
/// Two sources are equal when they would archive identical display content:
/// the same terminal at the same [`ContentStamp`]. Sampling the stamp is a
/// plain counter read while the caller already holds the terminal lock, so an
/// idle terminal compares equal from one checkpoint to the next and needs no
/// capture, encoding, hashing or storage work at all.
#[derive(Clone)]
pub struct HistorySource {
    capture: Capture,
    stamp: Option<ContentStamp>,
}
impl HistorySource {
    #[cfg(test)]
    pub(super) fn unavailable() -> Self {
        Self {
            capture: Arc::new(|_| None),
            stamp: None,
        }
    }
    /// `stamp` must be read from `terminal` while its lock is held, so the
    /// capture that follows can only be newer than the stamp, never older.
    pub fn new<T: EventListener + Send + 'static>(
        terminal: Arc<FairMutex<Crosswords<T>>>,
        stamp: ContentStamp,
    ) -> Self {
        let capture: Capture = Arc::new(move |budget| {
            let until = std::time::Instant::now() + std::time::Duration::from_millis(100);
            loop {
                if let Some(terminal) = terminal.try_lock_unfair() {
                    let captured = terminal.capture_display(budget);
                    drop(terminal);
                    return Some(captured.into_archive());
                }
                if std::time::Instant::now() >= until {
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        });
        Self {
            capture,
            stamp: Some(stamp),
        }
    }
    pub(super) fn capture(&self, budget: usize) -> Option<DisplayArchive> {
        (self.capture)(budget)
    }
}
impl std::fmt::Debug for HistorySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HistorySource")
    }
}
impl PartialEq for HistorySource {
    fn eq(&self, other: &Self) -> bool {
        match (self.stamp, other.stamp) {
            (Some(left), Some(right)) => left == right,
            // Without a stamp only the very same capability is known equal.
            (None, None) => Arc::ptr_eq(&self.capture, &other.capture),
            _ => false,
        }
    }
}
impl Eq for HistorySource {}

pub(super) mod serialized {
    use super::*;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(
        history: &Option<Arc<DisplayArchive>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        history.as_deref().serialize(serializer)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Arc<DisplayArchive>>, D::Error> {
        Option::<DisplayArchive>::deserialize(deserializer)
            .map(|history| history.map(Arc::new))
    }
}
