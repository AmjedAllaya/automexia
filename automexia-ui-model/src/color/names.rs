//! Short spoken descriptions, so a color is not only a string of hex digits.

use super::Hsl;

/// A description such as "dark blue", "light grayish green" or "gray".
///
/// It is approximate by design; the hex value stays the exact identity.
pub fn color_name([red, green, blue, alpha]: [u8; 4]) -> String {
    if alpha == 0 {
        return "transparent".into();
    }
    let hsl = Hsl::from_rgb([red, green, blue]);
    let chroma = f32::from(red.max(green).max(blue) - red.min(green).min(blue)) / 255.0;
    let mut name = if hsl.lightness >= 0.97 {
        "white".to_owned()
    } else if hsl.lightness <= 0.07 {
        "black".to_owned()
    } else if chroma < 0.08 {
        match hsl.lightness {
            lightness if lightness > 0.66 => "light gray".into(),
            lightness if lightness < 0.33 => "dark gray".into(),
            _ => "gray".into(),
        }
    } else {
        chromatic_name(hsl)
    };
    if alpha < u8::MAX {
        let percent = (f32::from(alpha) * 100.0 / 255.0).round().max(1.0);
        name.push_str(&format!(", {percent}% opaque"));
    }
    name
}

fn chromatic_name(hsl: Hsl) -> String {
    let Hsl {
        hue,
        saturation,
        lightness,
    } = hsl;
    let family = match hue {
        hue if !(15.0..345.0).contains(&hue) => "red",
        hue if hue < 45.0 => "orange",
        hue if hue < 70.0 => "yellow",
        hue if hue < 160.0 => "green",
        hue if hue < 195.0 => "teal",
        hue if hue < 250.0 => "blue",
        hue if hue < 290.0 => "purple",
        _ => "pink",
    };
    // Dark orange reads as brown, and pale red as pink.
    let family = match family {
        "orange" if lightness < 0.4 => "brown",
        "red" if lightness > 0.72 => "pink",
        family => family,
    };
    let tone = match lightness {
        lightness if lightness > 0.83 => "very light ",
        lightness if lightness > 0.66 => "light ",
        lightness if lightness < 0.15 => "very dark ",
        lightness if lightness < 0.28 => "dark ",
        _ => "",
    };
    let muted = if saturation < 0.35 { "grayish " } else { "" };
    format!("{tone}{muted}{family}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_colors_have_plain_names() {
        for (color, expected) in [
            ([255, 0, 0, 255], "red"),
            ([255, 136, 0, 255], "orange"),
            ([255, 215, 0, 255], "yellow"),
            ([0, 160, 0, 255], "green"),
            ([0, 170, 170, 255], "teal"),
            ([0, 80, 255, 255], "blue"),
            ([0, 0, 90, 255], "dark blue"),
            ([0, 0, 60, 255], "very dark blue"),
            ([150, 60, 255, 255], "purple"),
            ([255, 20, 147, 255], "pink"),
            ([110, 60, 10, 255], "dark brown"),
            ([255, 182, 193, 255], "very light pink"),
            ([110, 140, 120, 255], "grayish green"),
            ([255, 255, 255, 255], "white"),
            ([0, 0, 0, 255], "black"),
            ([200, 200, 200, 255], "light gray"),
            ([128, 128, 128, 255], "gray"),
            ([40, 40, 44, 255], "dark gray"),
        ] {
            assert_eq!(color_name(color), expected, "{color:?}");
        }
    }

    #[test]
    fn opacity_is_part_of_the_name() {
        assert_eq!(color_name([255, 0, 0, 0]), "transparent");
        assert_eq!(color_name([255, 0, 0, 128]), "red, 50% opaque");
        assert_eq!(color_name([255, 0, 0, 1]), "red, 1% opaque");
    }
}
