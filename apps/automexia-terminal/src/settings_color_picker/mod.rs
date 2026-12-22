//! Shared native color editor; hosts supply validated descriptors and own effects.
//!
//! `state` opens, closes and owns the lists, `layout` places the controls,
//! `draw` paints them and `input` turns keys, pointer and paste into drafts.
use super::*;

mod draw;
mod input;
mod layout;
mod state;

pub(super) use draw::swatch_selected;

const PALETTE_COLUMNS: usize = 8;
const PALETTE_HEIGHT: f32 = 148.0;

fn hex_color([r, g, b, a]: [u8; 4], alpha: bool) -> String {
    if alpha {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}
