//! Shared native color editor; hosts supply validated descriptors and own effects.
//!
//! `state` opens, closes and owns the swatch rows, `value` reads and writes the
//! draft color, `layout` places the controls, `draw` paints them, `input`
//! turns keys, pointer and paste into drafts, `sample` previews the result and
//! `pick` takes a color from the terminal.
use super::*;
use automexia_ui_model::color::{self, Hsv};

mod draw;
mod input;
mod layout;
mod pick;
mod sample;
mod state;
mod value;

pub(super) use draw::swatch_selected;
pub(super) use pick::TerminalPick;
#[cfg(test)]
pub(crate) use sample::sample_kind;
pub(crate) use sample::{ColorPreview, ColorSample};
pub(super) use value::{draft_accepts, draft_limit, format_color};

/// Cells in one swatch row, and the bound of the saved and recent lists.
const SWATCH_COUNT: usize = 16;

/// The terminal's 16 colors, then its background and foreground.
pub(super) type TerminalPalette = ([[u8; 4]; SWATCH_COUNT], [u8; 4], [u8; 4]);

fn hex_color([r, g, b, a]: [u8; 4], alpha: bool) -> String {
    if alpha {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}
