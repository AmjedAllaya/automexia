//! The note a pane shows while the WSL distribution it is starting has printed
//! nothing yet.

use super::ui_theme::{color_u8, UiTheme};
use crate::context::ContextManager;
use rio_backend::event::EventListener;
use rio_backend::sugarloaf::text::DrawOpts;
use rio_backend::sugarloaf::Sugarloaf;
use std::time::{Duration, Instant};

/// A distribution that is already running answers well within this.
const QUIET: Duration = Duration::from_millis(1_500);
/// Longer than this, the distribution was most likely stopped and is booting.
const BOOTING: Duration = Duration::from_secs(8);
/// The count stops here, so a silent session does not repaint for ever.
const STOP_COUNTING: Duration = Duration::from_secs(120);
/// Distribution names are the user's, so only this much of one is drawn.
const NAME_CHARS: usize = 40;

const MARGIN: f32 = 8.0;
const PADDING: f32 = 10.0;
const HEIGHT: f32 = 24.0;
const FONT_SIZE: f32 = 12.0;

#[derive(Debug, Default, PartialEq, Eq)]
struct Note {
    title: Option<String>,
    hint: Option<&'static str>,
    /// How long until the note reads differently.
    next: Option<Duration>,
}

fn note(distro: Option<&str>, waited: Duration) -> Note {
    if waited < QUIET {
        return Note {
            next: Some(QUIET - waited),
            ..Note::default()
        };
    }
    let name = distro
        .map(|name| {
            let shown: String = name.chars().take(NAME_CHARS).collect();
            format!(" ({shown})")
        })
        .unwrap_or_default();
    if waited >= STOP_COUNTING {
        return Note {
            title: Some(format!("WSL{name} has not printed anything yet")),
            ..Note::default()
        };
    }
    let into_second = Duration::from_nanos(u64::from(waited.subsec_nanos()));
    Note {
        title: Some(format!("Starting WSL{name}… {} s", waited.as_secs())),
        hint: (waited >= BOOTING)
            .then_some("A stopped distribution takes a while to boot"),
        next: Some(Duration::from_secs(1) - into_second),
    }
}

pub(super) fn render<T>(
    sugarloaf: &mut Sugarloaf,
    context_manager: &mut ContextManager<T>,
    theme: &UiTheme,
) where
    T: EventListener + Clone + Send + 'static,
{
    let scale = sugarloaf.scale_factor().max(f32::EPSILON);
    let now = Instant::now();
    let grid = context_manager.current_grid();
    let mut next: Option<Duration> = None;
    for item in grid.contexts().values() {
        let context = item.context();
        let Some(began) = context.renderable_content.wsl_start else {
            continue;
        };
        let note = note(
            context.launch_descriptor.wsl_distro(),
            now.saturating_duration_since(began),
        );
        next = [next, note.next].into_iter().flatten().min();
        let Some(title) = note.title else {
            continue;
        };
        let pane = crate::layout::pane_terminal_rect_with_footer(
            item.layout_rect,
            scale,
            item.tab_count(),
            grid.footer_appearance,
        );
        let area = [
            (grid.scaled_margin.left + pane[0]) / scale,
            (grid.scaled_margin.top + pane[1]) / scale,
            pane[2] / scale,
            pane[3] / scale,
        ];
        draw(sugarloaf, theme, area, &title, note.hint);
    }
    if let Some(next) = next {
        // Rounded up, so the wake lands after the second has turned.
        context_manager.schedule_render_on_route(next.as_millis() as u64 + 1);
    }
}

/// The bottom right corner of the pane, which a waiting session leaves empty.
fn draw(
    sugarloaf: &mut Sugarloaf,
    theme: &UiTheme,
    [left, top, width, height]: [f32; 4],
    title: &str,
    hint: Option<&str>,
) {
    let opts = DrawOpts {
        font_size: FONT_SIZE,
        color: color_u8(theme.text),
        ..DrawOpts::default()
    };
    let room = width - 2.0 * (MARGIN + PADDING);
    let full = hint.map(|hint| format!("{title}  ·  {hint}"));
    let mut text = full.as_deref().unwrap_or(title);
    let mut text_width = sugarloaf.text_mut().measure(text, &opts);
    if text_width > room && full.is_some() {
        text = title;
        text_width = sugarloaf.text_mut().measure(text, &opts);
    }
    if text_width > room || height < HEIGHT + 2.0 * MARGIN {
        return;
    }
    let pill = text_width + 2.0 * PADDING;
    let x = left + width - MARGIN - pill;
    let y = top + height - MARGIN - HEIGHT;
    sugarloaf.rounded_rect(None, x, y, pill, HEIGHT, theme.raised, 0.0, 6.0, 27);
    sugarloaf.text_mut().draw(
        x + PADDING,
        y + (HEIGHT - FONT_SIZE) * 0.5 - 0.5,
        text,
        &opts,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: u64) -> Note {
        note(Some("Fixture"), Duration::from_millis(millis))
    }

    #[test]
    fn a_quick_start_shows_nothing() {
        let note = at(200);
        assert_eq!(note.title, None);
        assert_eq!(note.next, Some(Duration::from_millis(1_300)));
    }

    #[test]
    fn a_slow_start_counts_seconds_and_wakes_when_the_next_one_begins() {
        let note = at(3_250);
        assert_eq!(note.title.as_deref(), Some("Starting WSL (Fixture)… 3 s"));
        assert_eq!(note.hint, None);
        assert_eq!(note.next, Some(Duration::from_millis(750)));
        assert!(at(9_000).hint.is_some());
    }

    #[test]
    fn a_silent_session_stops_repainting() {
        let note = at(120_000);
        assert_eq!(
            note.title.as_deref(),
            Some("WSL (Fixture) has not printed anything yet")
        );
        assert_eq!(note.next, None);
    }

    #[test]
    fn the_default_distribution_is_not_named_and_long_names_are_cut() {
        let wait = Duration::from_secs(2);
        assert_eq!(note(None, wait).title.as_deref(), Some("Starting WSL… 2 s"));
        let long = "x".repeat(200);
        let title = note(Some(&long), wait).title.unwrap();
        assert!(title.chars().count() < NAME_CHARS + 30);
    }
}
