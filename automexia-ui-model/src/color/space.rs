//! HSV and HSL views of sRGB bytes. Hue is in degrees; the rest are fractions.

/// Hue, saturation and value: the axes of a saturation/value square.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hsv {
    pub hue: f32,
    pub saturation: f32,
    pub value: f32,
}

/// Hue, saturation and lightness, as CSS `hsl()` writes them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hsl {
    pub hue: f32,
    pub saturation: f32,
    pub lightness: f32,
}

fn fractions([red, green, blue]: [u8; 3]) -> [f32; 4] {
    [
        f32::from(red) / 255.0,
        f32::from(green) / 255.0,
        f32::from(blue) / 255.0,
        1.0,
    ]
}

fn bytes([red, green, blue, _]: [f32; 4]) -> [u8; 3] {
    // Saturating casts keep a rounding excess inside the byte range.
    [
        (red * 255.0).round() as u8,
        (green * 255.0).round() as u8,
        (blue * 255.0).round() as u8,
    ]
}

impl Hsv {
    /// Grays report a hue of zero, and black also a saturation of zero.
    pub fn from_rgb(rgb: [u8; 3]) -> Self {
        let [red, green, blue, _] = fractions(rgb);
        let value = red.max(green).max(blue);
        let delta = value - red.min(green).min(blue);
        let (hue, _, _) = crate::rgb_to_hsl(fractions(rgb));
        Self {
            hue: hue * 360.0,
            saturation: if value > 0.0 { delta / value } else { 0.0 },
            value,
        }
    }

    /// The hue wraps; saturation and value are clamped to their range.
    pub fn to_rgb(self) -> [u8; 3] {
        let saturation = self.saturation.clamp(0.0, 1.0);
        let value = self.value.clamp(0.0, 1.0);
        let lightness = value * (1.0 - saturation * 0.5);
        let reach = lightness.min(1.0 - lightness);
        let hsl_saturation = if reach > 0.0 {
            (value - lightness) / reach
        } else {
            0.0
        };
        bytes(crate::hsl_to_rgb(
            self.hue / 360.0,
            hsl_saturation,
            lightness,
        ))
    }
}

impl Hsl {
    pub fn from_rgb(rgb: [u8; 3]) -> Self {
        let (hue, saturation, lightness) = crate::rgb_to_hsl(fractions(rgb));
        Self {
            hue: hue * 360.0,
            saturation: saturation.clamp(0.0, 1.0),
            lightness,
        }
    }

    /// The hue wraps; saturation and lightness are clamped to their range.
    pub fn to_rgb(self) -> [u8; 3] {
        bytes(crate::hsl_to_rgb(
            self.hue / 360.0,
            self.saturation.clamp(0.0, 1.0),
            self.lightness.clamp(0.0, 1.0),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every seventeenth level of each channel, plus both neighbors of the ends.
    fn samples() -> impl Iterator<Item = [u8; 3]> {
        let levels: Vec<u8> = (0..=15).map(|step| step * 17).chain([1, 254]).collect();
        let channels = levels.clone();
        levels.into_iter().flat_map(move |red| {
            let channels = channels.clone();
            channels.clone().into_iter().flat_map(move |green| {
                channels
                    .clone()
                    .into_iter()
                    .map(move |blue| [red, green, blue])
            })
        })
    }

    #[test]
    fn conversions_round_trip_without_drift() {
        for rgb in samples().chain((0..=255).map(|gray| [gray; 3])) {
            assert_eq!(Hsv::from_rgb(rgb).to_rgb(), rgb, "hsv {rgb:?}");
            assert_eq!(Hsl::from_rgb(rgb).to_rgb(), rgb, "hsl {rgb:?}");
        }
    }

    #[test]
    fn known_colors_have_known_coordinates() {
        let orange = Hsv::from_rgb([255, 128, 0]);
        assert!((orange.hue - 30.12).abs() < 0.01, "{orange:?}");
        assert_eq!((orange.saturation, orange.value), (1.0, 1.0));
        assert_eq!(Hsv::from_rgb([0, 0, 0]), Hsv::default());
        let navy = Hsl::from_rgb([0, 0, 128]);
        assert_eq!(navy.hue, 240.0);
        assert_eq!(navy.saturation, 1.0);
        assert!((navy.lightness - 0.251).abs() < 0.001, "{navy:?}");
    }

    #[test]
    fn hue_wraps_and_the_other_axes_clamp() {
        let red = Hsv {
            hue: 720.0,
            saturation: 2.0,
            value: 9.0,
        };
        assert_eq!(red.to_rgb(), [255, 0, 0]);
        let black = Hsl {
            hue: -120.0,
            saturation: -1.0,
            lightness: -1.0,
        };
        assert_eq!(black.to_rgb(), [0, 0, 0]);
    }
}
