//! Renderer-independent color model for the color picker: input parsing,
//! color space conversions, shades, contrast and spoken names.
//!
//! Colors are sRGB bytes with straight (not premultiplied) alpha.

mod contrast;
mod names;
mod parse;
mod shades;
mod space;

pub use contrast::{contrast_over, ContrastLevel};
pub use names::color_name;
pub use parse::{parse_color_expression, MAX_COLOR_EXPRESSION_BYTES};
pub use shades::{shades, SHADE_COUNT};
pub use space::{Hsl, Hsv};
