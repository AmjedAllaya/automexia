//! Renderer-independent color input parsing.

/// Longest color expression considered; longer input is never a color.
pub const MAX_COLOR_EXPRESSION_BYTES: usize = 64;

/// Parses one complete color expression into sRGB bytes with straight alpha.
///
/// Accepts `#RGB`, `#RRGGBB` and `#RRGGBBAA` with or without `#`, plus the CSS
/// `rgb()`, `rgba()`, `hsl()` and `hsla()` notations. Surrounding white space
/// and one trailing `;` are ignored. Out-of-range components are refused rather
/// than clamped, so a mistake stays visible to the person who made it.
pub fn parse_color_expression(input: &str) -> Option<[u8; 4]> {
    if input.len() > MAX_COLOR_EXPRESSION_BYTES || !input.is_ascii() {
        return None;
    }
    let trimmed = input.trim();
    let value = trimmed.strip_suffix(';').map_or(trimmed, str::trim_end);
    let lower = value.to_ascii_lowercase();
    if let Some((name, rest)) = lower.split_once('(') {
        let arguments = rest.strip_suffix(')')?;
        return match name {
            "rgb" | "rgba" => parse_rgb(arguments),
            "hsl" | "hsla" => parse_hsl(arguments),
            _ => None,
        };
    }
    parse_hex(lower.strip_prefix('#').unwrap_or(&lower))
}

fn parse_hex(digits: &str) -> Option<[u8; 4]> {
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let pair = |start: usize| {
        digits
            .get(start..start + 2)
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
    };
    match digits.len() {
        3 => {
            let single = |index: usize| {
                digits
                    .get(index..index + 1)
                    .and_then(|digit| u8::from_str_radix(digit, 16).ok())
                    .map(|digit| digit * 17)
            };
            Some([single(0)?, single(1)?, single(2)?, u8::MAX])
        }
        6 => Some([pair(0)?, pair(2)?, pair(4)?, u8::MAX]),
        8 => Some([pair(0)?, pair(2)?, pair(4)?, pair(6)?]),
        _ => None,
    }
}

/// Splits `a, b, c[, d]` or `a b c[ / d]` into three components and an alpha.
fn components(arguments: &str) -> Option<([&str; 3], Option<&str>)> {
    let (parts, alpha) = if arguments.contains(',') {
        let mut parts = arguments.split(',').map(str::trim);
        let three = [parts.next()?, parts.next()?, parts.next()?];
        let alpha = parts.next();
        if parts.next().is_some() {
            return None;
        }
        (three, alpha)
    } else {
        let (color, alpha) = match arguments.split_once('/') {
            Some((color, alpha)) => (color, Some(alpha.trim())),
            None => (arguments, None),
        };
        let mut parts = color.split_whitespace();
        let three = [parts.next()?, parts.next()?, parts.next()?];
        if parts.next().is_some() {
            return None;
        }
        (three, alpha)
    };
    Some((parts, alpha))
}

/// A plain unsigned decimal; exponents, signs, infinities and NaN are refused.
fn decimal(value: &str) -> Option<f32> {
    if value.is_empty()
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        return None;
    }
    value.parse().ok().filter(|number: &f32| number.is_finite())
}

/// A percentage as a fraction of one.
fn percentage(value: &str) -> Option<f32> {
    let number = decimal(value.strip_suffix('%')?)?;
    (number <= 100.0).then_some(number / 100.0)
}

fn byte(fraction: f32) -> u8 {
    // Callers bound the fraction to 0..=1.
    (fraction * 255.0).round() as u8
}

fn channel(value: &str) -> Option<u8> {
    if value.ends_with('%') {
        return percentage(value).map(byte);
    }
    let number = decimal(value)?;
    (number <= 255.0).then(|| number.round() as u8)
}

fn opacity(value: Option<&str>) -> Option<u8> {
    let Some(value) = value else {
        return Some(u8::MAX);
    };
    if value.ends_with('%') {
        return percentage(value).map(byte);
    }
    let number = decimal(value)?;
    (number <= 1.0).then(|| byte(number))
}

fn parse_rgb(arguments: &str) -> Option<[u8; 4]> {
    let ([red, green, blue], alpha) = components(arguments)?;
    Some([
        channel(red)?,
        channel(green)?,
        channel(blue)?,
        opacity(alpha)?,
    ])
}

fn parse_hsl(arguments: &str) -> Option<[u8; 4]> {
    let ([hue, saturation, lightness], alpha) = components(arguments)?;
    let hue = hue.strip_suffix("deg").unwrap_or(hue);
    let degrees = match hue.strip_prefix('-') {
        Some(magnitude) => -decimal(magnitude)?,
        None => decimal(hue)?,
    };
    let color = crate::hsl_to_rgb(
        degrees / 360.0,
        percentage(saturation)?,
        percentage(lightness)?,
    );
    Some([
        byte(color[0]),
        byte(color[1]),
        byte(color[2]),
        opacity(alpha)?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_forms_parse_with_or_without_the_hash() {
        for input in ["#ff8800", "FF8800", "#F80", "f80", "  #Ff8800;\r\n"] {
            assert_eq!(
                parse_color_expression(input),
                Some([255, 136, 0, 255]),
                "{input:?}"
            );
        }
        assert_eq!(parse_color_expression("#11223380"), Some([17, 34, 51, 128]));
        assert_eq!(parse_color_expression("11223380"), Some([17, 34, 51, 128]));
    }

    #[test]
    fn css_rgb_notations_parse_exact_bytes() {
        for input in [
            "rgb(255, 136, 0)",
            "RGB(255,136,0)",
            "rgb(255 136 0)",
            "rgba(255, 136, 0, 1)",
            "rgb(100% 53.3333% 0% / 100%)",
            "rgb(255 136 0);",
        ] {
            assert_eq!(
                parse_color_expression(input),
                Some([255, 136, 0, 255]),
                "{input:?}"
            );
        }
        assert_eq!(
            parse_color_expression("rgba(1, 2, 3, 0.5)"),
            Some([1, 2, 3, 128])
        );
        assert_eq!(
            parse_color_expression("rgb(1 2 3 / 25%)"),
            Some([1, 2, 3, 64])
        );
    }

    #[test]
    fn css_hsl_notations_parse_and_wrap_the_hue() {
        for input in [
            "hsl(0, 100%, 50%)",
            "hsl(360 100% 50%)",
            "hsl(-360deg, 100%, 50%)",
            "hsla(0, 100%, 50%, 1)",
        ] {
            assert_eq!(
                parse_color_expression(input),
                Some([255, 0, 0, 255]),
                "{input:?}"
            );
        }
        assert_eq!(
            parse_color_expression("hsl(120 100% 25% / 50%)"),
            Some([0, 128, 0, 128])
        );
        assert_eq!(
            parse_color_expression("hsl(210, 0%, 100%)"),
            Some([255, 255, 255, 255])
        );
    }

    #[test]
    fn incomplete_out_of_range_and_foreign_text_is_refused() {
        for input in [
            "",
            "#",
            "#12",
            "#1234",
            "#12345",
            "#1234567",
            "#123456789",
            "#GGGGGG",
            "##123456",
            "red",
            "rgb(256, 0, 0)",
            "rgb(-1, 0, 0)",
            "rgb(1, 2)",
            "rgb(1, 2, 3, 4)",
            "rgb(1, 2, 3, 0.5, 6)",
            "rgb(1 2 3 4)",
            "rgb(1,,3)",
            "rgb(1e2 0 0)",
            "rgb(nan 0 0)",
            "rgb(101% 0 0)",
            "rgb(1, 2, 3",
            "rgb(1, 2, 3) trailing",
            "hsl(0, 1, 0.5)",
            "hsl(0, 101%, 50%)",
            "hsl(inf, 100%, 50%)",
            "cmyk(0, 0, 0, 0)",
            "#12345\u{ff16}",
        ] {
            assert_eq!(parse_color_expression(input), None, "{input:?}");
        }
        let long = format!("#{}", "1".repeat(MAX_COLOR_EXPRESSION_BYTES));
        assert_eq!(parse_color_expression(&long), None);
    }
}
