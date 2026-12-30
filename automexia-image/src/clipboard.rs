//! A picture from the system clipboard, normalised to one bounded PNG.
//!
//! Clipboard content comes from any program on the machine, so it is checked
//! like any other untrusted image: the size and the dimensions are bounded
//! before the pixels are decoded.

use image_rs::codecs::bmp::BmpDecoder;
use image_rs::codecs::png::{CompressionType, FilterType, PngEncoder};
use image_rs::{DynamicImage, ImageFormat, ImageReader, Limits};
use std::{borrow::Cow, io::Cursor};

/// The largest clipboard picture that is read: an 8K screenshot without
/// compression is about 133 MB.
pub const MAX_CLIPBOARD_IMAGE_BYTES: usize = 160 * 1024 * 1024;
pub const MAX_CLIPBOARD_IMAGE_DIMENSION: u32 = 16_384;
pub const MAX_CLIPBOARD_IMAGE_PIXELS: u64 = 36 * 1024 * 1024;

/// How the clipboard holds the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardImageFormat {
    Png,
    Jpeg,
    Bmp,
    Tiff,
    /// A Windows device-independent bitmap: a BMP without its file header.
    Dib,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardImage {
    pub format: ClipboardImageFormat,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardImageError {
    TooLarge,
    Unreadable,
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_CLIPBOARD_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_CLIPBOARD_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_CLIPBOARD_IMAGE_PIXELS * 8);
    limits
}

fn check_dimensions((width, height): (u32, u32)) -> Result<(), ClipboardImageError> {
    if width == 0 || height == 0 {
        return Err(ClipboardImageError::Unreadable);
    }
    if width > MAX_CLIPBOARD_IMAGE_DIMENSION
        || height > MAX_CLIPBOARD_IMAGE_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_CLIPBOARD_IMAGE_PIXELS
    {
        return Err(ClipboardImageError::TooLarge);
    }
    Ok(())
}

fn decode(
    bytes: &[u8],
    format: ImageFormat,
) -> Result<DynamicImage, ClipboardImageError> {
    let dimensions = ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|_| ClipboardImageError::Unreadable)?;
    check_dimensions(dimensions)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits());
    reader.decode().map_err(|_| ClipboardImageError::Unreadable)
}

/// Windows screen captures often carry an alpha channel that is zero
/// everywhere, which would save as a fully transparent picture.
fn opaque_when_alpha_is_unused(image: DynamicImage) -> DynamicImage {
    match image {
        DynamicImage::ImageRgba8(mut pixels)
            if pixels.pixels().all(|pixel| pixel.0[3] == 0) =>
        {
            for pixel in pixels.pixels_mut() {
                pixel.0[3] = u8::MAX;
            }
            DynamicImage::ImageRgba8(pixels)
        }
        other => other,
    }
}

/// Writers differ on whether a version 4 or 5 header with bit masks, which
/// already holds them, is followed by the three masks again. The decoder expects
/// the repeat, so it is put in when the length shows that only pixels follow.
fn with_repeated_masks(bytes: &[u8]) -> Cow<'_, [u8]> {
    const BIT_FIELDS: u32 = 3;
    let word = |at: usize| {
        let four = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(four))
    };
    let pixels_only = || {
        let header = word(0)?;
        if !matches!(header, 108 | 124) || word(16)? != BIT_FIELDS {
            return None;
        }
        let bits = u64::from(word(14)? & 0xffff);
        let width = u64::from(word(4)?);
        // A negative height means that the first row is the top one.
        let height = u64::from((word(8)? as i32).unsigned_abs());
        let row = width.checked_mul(bits)?.checked_add(31)? / 32 * 4;
        let length = row.checked_mul(height)?.checked_add(u64::from(header))?;
        (length == bytes.len() as u64).then_some(header as usize)
    };
    match pixels_only() {
        Some(header) => {
            let mut repeated = Vec::with_capacity(bytes.len() + 12);
            repeated.extend_from_slice(&bytes[..header]);
            repeated.extend_from_slice(&bytes[40..52]);
            repeated.extend_from_slice(&bytes[header..]);
            Cow::Owned(repeated)
        }
        None => Cow::Borrowed(bytes),
    }
}

fn decode_dib(bytes: &[u8]) -> Result<DynamicImage, ClipboardImageError> {
    let decoder =
        BmpDecoder::new_without_file_header(Cursor::new(with_repeated_masks(bytes)))
            .map_err(|_| ClipboardImageError::Unreadable)?;
    check_dimensions(image_rs::ImageDecoder::dimensions(&decoder))?;
    DynamicImage::from_decoder(decoder)
        .map(opaque_when_alpha_is_unused)
        .map_err(|_| ClipboardImageError::Unreadable)
}

/// Turn a clipboard picture into PNG bytes. A PNG is kept as it is.
pub fn png_from_clipboard(image: ClipboardImage) -> Result<Vec<u8>, ClipboardImageError> {
    if image.bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err(ClipboardImageError::TooLarge);
    }
    let pixels = match image.format {
        ClipboardImageFormat::Png => {
            let dimensions = ImageReader::with_format(
                Cursor::new(image.bytes.as_slice()),
                ImageFormat::Png,
            )
            .into_dimensions()
            .map_err(|_| ClipboardImageError::Unreadable)?;
            check_dimensions(dimensions)?;
            return Ok(image.bytes);
        }
        ClipboardImageFormat::Jpeg => decode(&image.bytes, ImageFormat::Jpeg)?,
        ClipboardImageFormat::Bmp => {
            opaque_when_alpha_is_unused(decode(&image.bytes, ImageFormat::Bmp)?)
        }
        ClipboardImageFormat::Tiff => decode(&image.bytes, ImageFormat::Tiff)?,
        ClipboardImageFormat::Dib => decode_dib(&image.bytes)?,
    };
    drop(image);
    let mut png = Vec::new();
    pixels
        .write_with_encoder(PngEncoder::new_with_quality(
            &mut png,
            CompressionType::Fast,
            FilterType::Adaptive,
        ))
        .map_err(|_| ClipboardImageError::Unreadable)?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(format: ImageFormat, image: DynamicImage) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    fn sample() -> DynamicImage {
        DynamicImage::ImageRgb8(image_rs::RgbImage::from_fn(5, 3, |x, y| {
            image_rs::Rgb([x as u8 * 40, y as u8 * 80, 7])
        }))
    }

    fn pixels(png: &[u8]) -> image_rs::RgbaImage {
        image_rs::load_from_memory_with_format(png, ImageFormat::Png)
            .unwrap()
            .into_rgba8()
    }

    /// A 2×1 `CF_DIB`: a 40-byte header and two 32-bit pixels, blue then red.
    fn dib(alpha: u8) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(40u32.to_le_bytes());
        bytes.extend(2i32.to_le_bytes());
        bytes.extend(1i32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(32u16.to_le_bytes());
        for _ in 0..6 {
            bytes.extend(0u32.to_le_bytes());
        }
        bytes.extend([255, 0, 0, alpha]);
        bytes.extend([0, 0, 255, alpha]);
        bytes
    }

    #[test]
    fn a_png_is_kept_byte_for_byte() {
        let png = encoded(ImageFormat::Png, sample());
        let result = png_from_clipboard(ClipboardImage {
            format: ClipboardImageFormat::Png,
            bytes: png.clone(),
        });
        assert_eq!(result, Ok(png));
    }

    #[test]
    fn other_formats_become_a_png_with_the_same_pixels() {
        for (format, source) in [
            (ClipboardImageFormat::Bmp, ImageFormat::Bmp),
            (ClipboardImageFormat::Tiff, ImageFormat::Tiff),
        ] {
            let png = png_from_clipboard(ClipboardImage {
                format,
                bytes: encoded(source, sample()),
            })
            .unwrap();
            assert_eq!(pixels(&png), sample().into_rgba8(), "{format:?}");
        }
        let png = png_from_clipboard(ClipboardImage {
            format: ClipboardImageFormat::Jpeg,
            bytes: encoded(ImageFormat::Jpeg, sample()),
        })
        .unwrap();
        assert_eq!(pixels(&png).dimensions(), (5, 3));
    }

    #[test]
    fn a_windows_bitmap_without_a_file_header_is_read_and_opaque() {
        for alpha in [0, 255] {
            let png = png_from_clipboard(ClipboardImage {
                format: ClipboardImageFormat::Dib,
                bytes: dib(alpha),
            })
            .unwrap();
            let image = pixels(&png);
            assert_eq!(image.dimensions(), (2, 1));
            assert_eq!(image.get_pixel(0, 0).0, [0, 0, 255, 255]);
            assert_eq!(image.get_pixel(1, 0).0, [255, 0, 0, 255]);
        }
    }

    /// A 2×1 bitmap with bit masks, as screen captures put on the clipboard:
    /// blue then red, under a header of `header` bytes.
    fn masked_dib(header: u32, masks_follow: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(header.to_le_bytes());
        bytes.extend(2i32.to_le_bytes());
        bytes.extend(1i32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(32u16.to_le_bytes());
        bytes.extend(3u32.to_le_bytes());
        bytes.resize(40, 0);
        let masks: Vec<u8> = [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff]
            .iter()
            .flat_map(|mask| mask.to_le_bytes())
            .collect();
        if header > 40 {
            bytes.extend(&masks);
            bytes.resize(header as usize, 0);
        }
        if masks_follow {
            bytes.extend(&masks);
        }
        bytes.extend([255, 0, 0, 0]);
        bytes.extend([0, 0, 255, 0]);
        bytes
    }

    #[test]
    fn bitmaps_with_bit_masks_are_read_under_every_header() {
        // The second field says whether the masks follow the header: always
        // after the 40-byte one, and either way after the larger ones.
        for (header, masks_follow) in [
            (40, true),
            (108, true),
            (108, false),
            (124, true),
            (124, false),
        ] {
            let png = png_from_clipboard(ClipboardImage {
                format: ClipboardImageFormat::Dib,
                bytes: masked_dib(header, masks_follow),
            })
            .unwrap();
            let image = pixels(&png);
            assert_eq!(image.dimensions(), (2, 1), "{header} {masks_follow}");
            assert_eq!(image.get_pixel(0, 0).0, [0, 0, 255, 255], "{header}");
            assert_eq!(image.get_pixel(1, 0).0, [255, 0, 0, 255], "{header}");
        }
    }

    #[test]
    fn broken_and_oversized_pictures_are_refused() {
        for format in [
            ClipboardImageFormat::Png,
            ClipboardImageFormat::Jpeg,
            ClipboardImageFormat::Bmp,
            ClipboardImageFormat::Tiff,
            ClipboardImageFormat::Dib,
        ] {
            for bytes in [Vec::new(), b"not a picture".to_vec()] {
                assert_eq!(
                    png_from_clipboard(ClipboardImage { format, bytes }),
                    Err(ClipboardImageError::Unreadable),
                    "{format:?}"
                );
            }
        }
        // The header alone decides, before any pixel is allocated.
        let mut huge = dib(255);
        huge[4..8].copy_from_slice(&20_000i32.to_le_bytes());
        huge[8..12].copy_from_slice(&20_000i32.to_le_bytes());
        assert!(png_from_clipboard(ClipboardImage {
            format: ClipboardImageFormat::Dib,
            bytes: huge,
        })
        .is_err());
        assert_eq!(
            check_dimensions((MAX_CLIPBOARD_IMAGE_DIMENSION + 1, 1)),
            Err(ClipboardImageError::TooLarge)
        );
        assert_eq!(
            check_dimensions((8_000, 8_000)),
            Err(ClipboardImageError::TooLarge)
        );
        assert_eq!(check_dimensions((7_680, 4_320)), Ok(()));
    }

    #[test]
    #[ignore = "same-host picture conversion microbenchmark; run explicitly with --ignored"]
    fn a_4k_screenshot_is_converted_in_time() {
        let picture = image_rs::RgbaImage::from_fn(3840, 2160, |x, y| {
            let noise = ((x * 7) ^ (y * 13)) as u8 & 0x3f;
            image_rs::Rgba([(x / 16) as u8, (y / 9) as u8, noise, 255])
        });
        let file = encoded(ImageFormat::Bmp, DynamicImage::ImageRgba8(picture));
        // A `CF_DIB` is a bitmap file without its 14-byte file header.
        let bytes = file[14..].to_vec();
        let size = bytes.len();
        let started = std::time::Instant::now();
        let png = png_from_clipboard(ClipboardImage {
            format: ClipboardImageFormat::Dib,
            bytes,
        })
        .unwrap();
        let elapsed = started.elapsed();
        eprintln!(
            "{size} byte bitmap to {} byte PNG in {elapsed:?}",
            png.len()
        );
        assert!(elapsed < std::time::Duration::from_secs(10), "{elapsed:?}");
    }
}
