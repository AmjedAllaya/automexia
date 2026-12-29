//! WCAG 2 contrast of a picked color against the surface it is drawn on.

/// Contrast ratio of `color` painted over an opaque `background`, from 1 to 21.
///
/// A translucent color is composited first, in the gamma space the renderer
/// blends in.
pub fn contrast_over(color: [u8; 4], background: [u8; 3]) -> f32 {
    let background = [
        f32::from(background[0]) / 255.0,
        f32::from(background[1]) / 255.0,
        f32::from(background[2]) / 255.0,
        1.0,
    ];
    let alpha = f32::from(color[3]) / 255.0;
    let mut painted = background;
    for (under, over) in painted.iter_mut().zip(color).take(3) {
        *under = f32::from(over) / 255.0 * alpha + *under * (1.0 - alpha);
    }
    crate::contrast_ratio(painted, background)
}

/// How readable text of a color is, by the WCAG 2 thresholds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContrastLevel {
    /// Below 3:1.
    Low,
    /// At least 3:1: enough for large text only.
    Large,
    /// At least 4.5:1.
    Aa,
    /// At least 7:1.
    Aaa,
}

impl ContrastLevel {
    pub fn for_ratio(ratio: f32) -> Self {
        match ratio {
            ratio if ratio >= 7.0 => Self::Aaa,
            ratio if ratio >= 4.5 => Self::Aa,
            ratio if ratio >= 3.0 => Self::Large,
            _ => Self::Low,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "low contrast",
            Self::Large => "large text only",
            Self::Aa => "readable (AA)",
            Self::Aaa => "very readable (AAA)",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_and_white_reach_the_extremes() {
        assert!((contrast_over([0, 0, 0, 255], [255, 255, 255]) - 21.0).abs() < 0.001);
        assert_eq!(contrast_over([9, 9, 9, 255], [9, 9, 9]), 1.0);
    }

    #[test]
    fn a_translucent_color_is_composited_before_it_is_measured() {
        assert_eq!(contrast_over([255, 255, 255, 0], [0, 0, 0]), 1.0);
        let half = contrast_over([255, 255, 255, 128], [0, 0, 0]);
        let same = contrast_over([128, 128, 128, 255], [0, 0, 0]);
        assert!((half - same).abs() < 0.001, "{half} {same}");
    }

    #[test]
    fn levels_start_exactly_at_their_thresholds() {
        for (ratio, level) in [
            (1.0, ContrastLevel::Low),
            (2.99, ContrastLevel::Low),
            (3.0, ContrastLevel::Large),
            (4.49, ContrastLevel::Large),
            (4.5, ContrastLevel::Aa),
            (6.99, ContrastLevel::Aa),
            (7.0, ContrastLevel::Aaa),
            (21.0, ContrastLevel::Aaa),
        ] {
            assert_eq!(ContrastLevel::for_ratio(ratio), level, "{ratio}");
            assert!(!level.label().is_empty());
        }
    }
}
