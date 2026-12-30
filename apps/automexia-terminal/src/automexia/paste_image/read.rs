//! The picture on the system clipboard, read with what each system provides.
//!
//! The text clipboard provider handles text only, so pictures are read here.

use automexia_image::clipboard::{ClipboardImage, ClipboardImageError};

pub type Picture = Result<Option<ClipboardImage>, ClipboardImageError>;

/// A clipboard read that may still have to run. It is called on a worker,
/// because reading can wait for the program that owns the clipboard.
pub type Source = Box<dyn FnOnce() -> Picture + Send>;

/// `clipboard_picture` gives the clipboard's picture, or `None` when this
/// system can tell at once that there is none. `PRESENCE_IS_KNOWN` says whether
/// returning a source means that a picture is there.
pub use system::{clipboard_picture, PRESENCE_IS_KNOWN};

#[cfg(windows)]
mod system {
    use super::Source;
    use automexia_image::clipboard::{
        ClipboardImage, ClipboardImageError, ClipboardImageFormat,
        MAX_CLIPBOARD_IMAGE_BYTES,
    };
    use clipboard_win::{formats, raw};

    pub const PRESENCE_IS_KNOWN: bool = true;

    pub fn clipboard_picture() -> Option<Source> {
        // "PNG" is what screenshot tools and browsers offer besides the bitmap.
        let (format, kind) = raw::register_format("PNG")
            .map(|format| (format.get(), ClipboardImageFormat::Png))
            .into_iter()
            .chain([
                (formats::CF_DIB, ClipboardImageFormat::Dib),
                (formats::CF_DIBV5, ClipboardImageFormat::Dib),
            ])
            .find(|(format, _)| raw::is_format_avail(*format))?;
        Some(Box::new(move || {
            let _open = clipboard_win::Clipboard::new_attempts(10)
                .map_err(|_| ClipboardImageError::Unreadable)?;
            if raw::size(format)
                .is_some_and(|size| size.get() > MAX_CLIPBOARD_IMAGE_BYTES)
            {
                return Err(ClipboardImageError::TooLarge);
            }
            let mut bytes = Vec::new();
            raw::get_vec(format, &mut bytes)
                .map_err(|_| ClipboardImageError::Unreadable)?;
            Ok(Some(ClipboardImage {
                format: kind,
                bytes,
            }))
        }))
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::{Picture, Source};
    use automexia_image::clipboard::{
        ClipboardImage, ClipboardImageError, ClipboardImageFormat,
        MAX_CLIPBOARD_IMAGE_BYTES,
    };
    use objc::runtime::{Class, Object};
    use objc::{msg_send, sel, sel_impl};
    use std::ffi::c_char;

    pub const PRESENCE_IS_KNOWN: bool = true;

    fn pasteboard_picture() -> Picture {
        objc::rc::autoreleasepool(|| {
            let (Some(pasteboard), Some(string)) =
                (Class::get("NSPasteboard"), Class::get("NSString"))
            else {
                return Ok(None);
            };
            // SAFETY: AppKit returns borrowed objects owned by this autorelease
            // pool. The data's bytes are copied before the pool drains, and the
            // type names are static NUL-terminated strings.
            unsafe {
                let general: *mut Object = msg_send![pasteboard, generalPasteboard];
                if general.is_null() {
                    return Ok(None);
                }
                for (name, format) in [
                    (&b"public.png\0"[..], ClipboardImageFormat::Png),
                    (&b"public.tiff\0"[..], ClipboardImageFormat::Tiff),
                ] {
                    let kind: *mut Object = msg_send![string,
                        stringWithUTF8String: name.as_ptr().cast::<c_char>()];
                    let data: *mut Object = msg_send![general, dataForType: kind];
                    if data.is_null() {
                        continue;
                    }
                    let length: usize = msg_send![data, length];
                    if length > MAX_CLIPBOARD_IMAGE_BYTES {
                        return Err(ClipboardImageError::TooLarge);
                    }
                    let bytes: *const u8 = msg_send![data, bytes];
                    if bytes.is_null() || length == 0 {
                        continue;
                    }
                    return Ok(Some(ClipboardImage {
                        format,
                        bytes: std::slice::from_raw_parts(bytes, length).to_vec(),
                    }));
                }
            }
            Ok(None)
        })
    }

    /// The pasteboard is read on the calling thread, which is the main one.
    pub fn clipboard_picture() -> Option<Source> {
        match pasteboard_picture() {
            Ok(None) => None,
            picture => Some(Box::new(move || picture)),
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod system {
    use super::{Picture, Source};
    use crate::automexia::cli_process::{capture, Limits};
    use automexia_image::clipboard::{
        ClipboardImage, ClipboardImageError, ClipboardImageFormat,
        MAX_CLIPBOARD_IMAGE_BYTES,
    };
    use std::{io, process::Command, time::Duration};

    /// Asking the clipboard's owner takes a round trip, so it is not asked here.
    pub const PRESENCE_IS_KNOWN: bool = false;

    pub fn clipboard_picture() -> Option<Source> {
        Some(Box::new(read))
    }

    /// Preferred first. WSLg hands Windows screenshots over as a bitmap.
    const TYPES: [(&str, ClipboardImageFormat); 4] = [
        ("image/png", ClipboardImageFormat::Png),
        ("image/jpeg", ClipboardImageFormat::Jpeg),
        ("image/bmp", ClipboardImageFormat::Bmp),
        ("image/tiff", ClipboardImageFormat::Tiff),
    ];

    /// The best picture type in `wl-paste --list-types` output.
    fn offered(types: &str) -> Option<(&'static str, ClipboardImageFormat)> {
        TYPES
            .into_iter()
            .find(|(mime, _)| types.lines().any(|line| line.trim() == *mime))
    }

    fn wl_paste(arguments: &[&str], stdout: usize) -> io::Result<Option<Vec<u8>>> {
        let mut command = Command::new("wl-paste");
        command.args(arguments);
        let output = capture(
            command,
            Limits {
                timeout: Duration::from_secs(5),
                stdout,
                stderr: 4096,
            },
            || false,
        )?;
        Ok(output.status.success().then_some(output.stdout))
    }

    /// `Err` means `wl-paste` could not be run, so another way may be tried.
    fn wayland() -> io::Result<Picture> {
        let Some(types) = wl_paste(&["--list-types"], 16 * 1024)? else {
            return Ok(Ok(None));
        };
        let Some((mime, format)) = offered(&String::from_utf8_lossy(&types)) else {
            return Ok(Ok(None));
        };
        Ok(
            match wl_paste(&["--type", mime], MAX_CLIPBOARD_IMAGE_BYTES) {
                Ok(Some(bytes)) => Ok(Some(ClipboardImage { format, bytes })),
                _ => Err(ClipboardImageError::Unreadable),
            },
        )
    }

    #[cfg(feature = "x11")]
    fn x11() -> Picture {
        let Ok(clipboard) = x11_clipboard::Clipboard::new() else {
            return Ok(None);
        };
        let selection = clipboard.getter.atoms.clipboard;
        let property = clipboard.getter.atoms.property;
        for (mime, format) in TYPES {
            let Ok(target) = clipboard.getter.get_atom(mime) else {
                continue;
            };
            match clipboard.load(selection, target, property, Duration::from_secs(3)) {
                Ok(bytes) if bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES => {
                    return Err(ClipboardImageError::TooLarge)
                }
                Ok(bytes) if !bytes.is_empty() => {
                    return Ok(Some(ClipboardImage { format, bytes }))
                }
                Ok(_) => {}
                // The clipboard's owner stopped answering.
                Err(x11_clipboard::error::Error::Timeout) => return Ok(None),
                Err(_) => {}
            }
        }
        Ok(None)
    }

    #[cfg(not(feature = "x11"))]
    fn x11() -> Picture {
        Ok(None)
    }

    /// Wayland's own clipboard is authoritative in a Wayland session. X11 is
    /// used otherwise, and when `wl-paste` is not installed.
    fn read() -> Picture {
        if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty()) {
            if let Ok(picture) = wayland() {
                return picture;
            }
        }
        x11()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_best_offered_picture_type_is_chosen() {
            assert_eq!(
                offered("text/html\nimage/bmp\nimage/png\n"),
                Some(("image/png", ClipboardImageFormat::Png))
            );
            assert_eq!(
                offered("image/bmp\r\n"),
                Some(("image/bmp", ClipboardImageFormat::Bmp))
            );
            assert_eq!(offered("text/plain\nimage/svg+xml\n"), None);
        }
    }
}
