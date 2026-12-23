//! Lighter and darker steps of one color.

use super::Hsl;

pub const SHADE_COUNT: usize = 9;

/// Lightness of each step, lightest first.
const LIGHTNESS: [f32; SHADE_COUNT] =
    [0.92, 0.82, 0.72, 0.62, 0.52, 0.42, 0.32, 0.22, 0.12];

/// Steps from light to dark at the hue, saturation and opacity of `color`.
///
/// The step nearest to the color's own lightness is the color itself, so a row
/// of shades always contains the current choice exactly.
pub fn shades(color: [u8; 4]) -> [[u8; 4]; SHADE_COUNT] {
    let hsl = Hsl::from_rgb([color[0], color[1], color[2]]);
    let mut own = 0;
    for (index, lightness) in LIGHTNESS.iter().enumerate() {
        if (lightness - hsl.lightness).abs() < (LIGHTNESS[own] - hsl.lightness).abs() {
            own = index;
        }
    }
    std::array::from_fn(|index| {
        if index == own {
            return color;
        }
        let [red, green, blue] = Hsl {
            lightness: LIGHTNESS[index],
            ..hsl
        }
        .to_rgb();
        [red, green, blue, color[3]]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lightness(color: [u8; 4]) -> f32 {
        Hsl::from_rgb([color[0], color[1], color[2]]).lightness
    }

    #[test]
    fn steps_run_from_light_to_dark_and_keep_the_color_and_opacity() {
        for color in [
            [255, 128, 0, 255],
            [255, 255, 255, 64],
            [0, 0, 0, 255],
            [12, 34, 56, 0],
            [128, 128, 128, 255],
        ] {
            let row = shades(color);
            assert!(row.contains(&color), "{color:?}");
            assert!(row.iter().all(|shade| shade[3] == color[3]), "{color:?}");
            assert!(
                row.windows(2)
                    .all(|pair| lightness(pair[0]) > lightness(pair[1])),
                "{color:?} {row:?}"
            );
        }
    }

    #[test]
    fn a_gray_stays_gray() {
        for shade in shades([90, 90, 90, 255]) {
            assert_eq!(shade[0], shade[1]);
            assert_eq!(shade[1], shade[2]);
        }
    }
}
