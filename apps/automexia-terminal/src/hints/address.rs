//! The address shown while the pointer rests on a link. It reads nothing and
//! never changes the terminal grid.

use crate::renderer::text_fit::{fit_end, fit_start};
use crate::renderer::ui_theme::{color_u8, UiTheme};
use automexia_keybindings::PlatformFamily;
use rio_backend::sugarloaf::text::{DrawOpts, Text};
use rio_backend::sugarloaf::Sugarloaf;
use std::fmt::Write as _;

/// Characters of one address that are prepared for display.
const MAX_SHOWN_CHARS: usize = 2048;
const HEIGHT: f32 = 26.0;
const PADDING: f32 = 10.0;
const GAP: f32 = 16.0;
const FONT_SIZE: f32 = 13.0;
pub(crate) const UNSAFE_NOTE: &str = "Not opened: unsafe address";

/// What the card says: where the link goes, and how to open it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LinkAddress {
    pub(crate) address: String,
    pub(crate) note: Option<String>,
}

impl LinkAddress {
    pub(crate) fn new(target: &str, note: Option<String>) -> Self {
        Self {
            address: readable(target),
            note,
        }
    }
}

/// `target` as it can safely be read: a character that cannot be seen, or that
/// reorders the text around it, is written as its UTF-8 percent escapes.
pub(crate) fn readable(target: &str) -> String {
    let mut shown = String::with_capacity(target.len().min(MAX_SHOWN_CHARS));
    for (count, character) in target.chars().enumerate() {
        if count == MAX_SHOWN_CHARS {
            shown.push('…');
            break;
        }
        let hidden = automexia_text::is_forbidden(character)
            || matches!(character, '\u{ad}' | '\u{e0000}'..='\u{e007f}')
            || (character != ' ' && character.is_whitespace());
        if hidden {
            let mut bytes = [0; 4];
            for byte in character.encode_utf8(&mut bytes).bytes() {
                // Writing into a string cannot fail.
                let _ = write!(shown, "%{byte:02X}");
            }
        } else {
            shown.push(character);
        }
    }
    shown
}

/// The label of the click that opens a link under a rule with these modifiers.
pub(crate) fn click_label(modifiers: &[String], platform: PlatformFamily) -> String {
    let mac = platform == PlatformFamily::Macos;
    let mut label = String::new();
    for modifier in modifiers {
        label.push_str(match modifier.as_str() {
            "Control" | "Ctrl" => "Ctrl",
            "Super" | "Cmd" | "Command" if mac => "Cmd",
            "Alt" if mac => "Option",
            other => other,
        });
        label.push('+');
    }
    label.push_str(if label.is_empty() {
        "Click to open"
    } else {
        "click to open"
    });
    label
}

/// Where the host of a web-like address starts and ends.
fn host_bounds(address: &str) -> Option<(usize, usize)> {
    let start = address.find("://")? + 3;
    if address[..start].eq_ignore_ascii_case("file://") {
        return None;
    }
    // Browsers read a backslash as the end of the host too.
    let end = address[start..]
        .find(['/', '\\', '?', '#'])
        .map_or(address.len(), |offset| start + offset);
    Some((start, end))
}

/// Shorten `address` to `maximum` without hiding where it goes. A web address
/// keeps its scheme and host; a host that does not fit keeps its end, the part
/// that names its owner. A path keeps its end, the file it names.
pub(crate) fn fit(
    address: &str,
    maximum: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> String {
    if measure(address) <= maximum {
        return address.to_owned();
    }
    if let Some((start, end)) = host_bounds(address) {
        let rest = if end < address.len() { "/…" } else { "" };
        let head = format!("{}{rest}", &address[..end]);
        if measure(&head) <= maximum {
            return fit_end(address, maximum, "…", |text, _| measure(text))
                .display
                .into_owned();
        }
        let room = maximum - measure(&address[..start]) - measure(rest);
        let host = fit_start(&address[start..end], room, "…", |text, _| measure(text));
        if !host.display.is_empty() {
            return format!("{}{}{rest}", &address[..start], host.display);
        }
    }
    fit_start(address, maximum, "…", |text, _| measure(text))
        .display
        .into_owned()
}

pub(crate) struct Card {
    pub(crate) rect: [f32; 4],
    pub(crate) labels: Vec<(f32, f32, String, DrawOpts)>,
}

/// One line at the bottom left of the pane, or at the top left when the pointer
/// is near the bottom. `pane` and `pointer_y` are in logical pixels.
pub(crate) fn layout(
    text: &mut Text,
    link: &LinkAddress,
    pane: [f32; 4],
    pointer_y: f32,
    theme: UiTheme,
) -> Option<Card> {
    let [left, top, width, height] = pane;
    let finite = pane.iter().all(|value| value.is_finite()) && pointer_y.is_finite();
    if !finite || width <= 2.0 * PADDING || height < HEIGHT {
        return None;
    }
    let address_style = DrawOpts {
        font_size: FONT_SIZE,
        color: color_u8(theme.text),
        ..Default::default()
    };
    let note_style = DrawOpts {
        color: color_u8(theme.muted_text),
        ..address_style
    };
    let available = width - 2.0 * PADDING;
    // The note gives way first: it never takes more than half the line.
    let note = link.note.as_deref().filter(|note| {
        text.measure(note, &note_style) + GAP <= available / 2.0
            || text.measure(note, &note_style)
                + GAP
                + text.measure(&link.address, &address_style)
                <= available
    });
    let note_width = note.map_or(0.0, |note| text.measure(note, &note_style) + GAP);
    let address = fit(&link.address, available - note_width, |candidate| {
        text.measure(candidate, &address_style)
    });
    if address.is_empty() {
        return None;
    }
    let address_width = text.measure(&address, &address_style);
    let card_width = (address_width + note_width + 2.0 * PADDING).min(width);
    let bottom = top + height - HEIGHT;
    let y = if pointer_y >= bottom - HEIGHT {
        top
    } else {
        bottom
    };
    let baseline_top = y + (HEIGHT - FONT_SIZE) / 2.0 - 1.0;
    let mut labels = vec![(left + PADDING, baseline_top, address, address_style)];
    if let Some(note) = note {
        labels.push((
            left + PADDING + address_width + GAP,
            baseline_top,
            note.to_owned(),
            note_style,
        ));
    }
    Some(Card {
        rect: [left, y, card_width, HEIGHT],
        labels,
    })
}

pub(crate) fn draw(
    sugarloaf: &mut Sugarloaf,
    link: &LinkAddress,
    pane: [f32; 4],
    pointer_y: f32,
    theme: UiTheme,
) {
    let Some(card) = layout(sugarloaf.text_mut(), link, pane, pointer_y, theme) else {
        return;
    };
    let [x, y, width, height] = card.rect;
    sugarloaf.begin_modal_layer();
    sugarloaf.rect(None, x, y, width, height, theme.background, 0.0, 49);
    sugarloaf.rect(None, x, y, width, 1.0, theme.outline, 0.0, 49);
    for (x, y, label, style) in &card.labels {
        sugarloaf.text_mut().draw(*x, *y, label, style);
    }
    sugarloaf.end_modal_layer();
}

#[cfg(test)]
#[path = "address_tests.rs"]
mod tests;
