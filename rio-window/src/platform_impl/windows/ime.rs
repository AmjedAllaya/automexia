use std::ffi::{c_void, OsString};
use std::os::windows::prelude::OsStringExt;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
use windows_sys::Win32::UI::Input::Ime::{
    ImmAssociateContextEx, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow, ATTR_TARGET_CONVERTED,
    ATTR_TARGET_NOTCONVERTED, CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM,
    GCS_COMPATTR, GCS_COMPSTR, GCS_CURSORPOS, GCS_RESULTSTR, HIMC, IACE_CHILDREN,
    IACE_DEFAULT, ISC_SHOWUICOMPOSITIONWINDOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_IMMENABLED};

use crate::dpi::{Position, Size};
use crate::platform::windows::HWND;

/// `WM_IME_SETCONTEXT` lists in `lparam`, not `wparam`, the windows the system
/// should draw for an input method. Takes the composition window off that list
/// and leaves the candidate windows on it.
pub(crate) fn without_composition_window(options: LPARAM) -> LPARAM {
    options & !(ISC_SHOWUICOMPOSITIONWINDOW as LPARAM)
}

/// The byte offset in `text` of a position that Windows gives in UTF-16 units.
fn byte_offset(text: &str, units: usize) -> usize {
    let mut seen = 0;
    for (offset, character) in text.char_indices() {
        if seen >= units {
            return offset;
        }
        seen += character.len_utf16();
    }
    text.len()
}

/// The bytes of the clause that the input method is converting. Windows gives
/// one attribute for each UTF-16 unit.
fn targeted_clause(text: &str, attributes: &[u8]) -> Option<(usize, usize)> {
    let mut first = None;
    let mut unit = 0;
    for (offset, character) in text.char_indices() {
        let targeted = attributes.get(unit).is_some_and(|&attribute| {
            let attribute = u32::from(attribute);
            attribute == ATTR_TARGET_CONVERTED || attribute == ATTR_TARGET_NOTCONVERTED
        });
        match (first, targeted) {
            (None, true) => first = Some(offset),
            (Some(first), false) => return Some((first, offset)),
            _ => {}
        }
        unit += character.len_utf16();
    }
    first.map(|first| (first, text.len()))
}

pub struct ImeContext {
    hwnd: HWND,
    himc: HIMC,
}

impl ImeContext {
    pub unsafe fn current(hwnd: HWND) -> Self {
        let himc = unsafe { ImmGetContext(hwnd) };
        ImeContext { hwnd, himc }
    }

    pub unsafe fn get_composing_text_and_cursor(
        &self,
    ) -> Option<(String, Option<usize>, Option<usize>)> {
        let text = unsafe { self.get_composition_string(GCS_COMPSTR) }?;
        let attrs =
            unsafe { self.get_composition_data(GCS_COMPATTR) }.unwrap_or_default();

        let (first, last) = match targeted_clause(&text, &attrs) {
            Some((first, last)) => (Some(first), Some(last)),
            None => {
                // IME haven't split words and select any clause yet, so trying to
                // retrieve normal cursor.
                let cursor = unsafe { self.get_composition_cursor(&text) };
                (cursor, cursor)
            }
        };

        Some((text, first, last))
    }

    pub unsafe fn get_composed_text(&self) -> Option<String> {
        unsafe { self.get_composition_string(GCS_RESULTSTR) }
    }

    unsafe fn get_composition_cursor(&self, text: &str) -> Option<usize> {
        let cursor =
            unsafe { ImmGetCompositionStringW(self.himc, GCS_CURSORPOS, null_mut(), 0) };
        (cursor >= 0).then(|| byte_offset(text, cursor as usize))
    }

    unsafe fn get_composition_string(&self, gcs_mode: u32) -> Option<String> {
        let data = unsafe { self.get_composition_data(gcs_mode) }?;
        let (prefix, shorts, suffix) = unsafe { data.align_to::<u16>() };
        if prefix.is_empty() && suffix.is_empty() {
            OsString::from_wide(shorts).into_string().ok()
        } else {
            None
        }
    }

    unsafe fn get_composition_data(&self, gcs_mode: u32) -> Option<Vec<u8>> {
        let size =
            match unsafe { ImmGetCompositionStringW(self.himc, gcs_mode, null_mut(), 0) }
            {
                0 => return Some(Vec::new()),
                size if size < 0 => return None,
                size => size,
            };

        let mut buf = Vec::<u8>::with_capacity(size as _);
        let size = unsafe {
            ImmGetCompositionStringW(
                self.himc,
                gcs_mode,
                buf.as_mut_ptr() as *mut c_void,
                size as _,
            )
        };

        if size < 0 {
            None
        } else {
            unsafe { buf.set_len(size as _) };
            Some(buf)
        }
    }

    pub unsafe fn set_ime_cursor_area(
        &self,
        spot: Position,
        size: Size,
        scale_factor: f64,
    ) {
        if !unsafe { ImeContext::system_has_ime() } {
            return;
        }

        let (x, y) = spot.to_physical::<i32>(scale_factor).into();
        let (width, height): (i32, i32) = size.to_physical::<i32>(scale_factor).into();
        let rc_area = RECT {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        let candidate_form = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_EXCLUDE,
            ptCurrentPos: POINT { x, y },
            rcArea: rc_area,
        };
        let composition_form = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT { x, y: y + height },
            rcArea: rc_area,
        };

        unsafe {
            ImmSetCompositionWindow(self.himc, &composition_form);
            ImmSetCandidateWindow(self.himc, &candidate_form);
        }
    }

    pub unsafe fn set_ime_allowed(hwnd: HWND, allowed: bool) {
        if !unsafe { ImeContext::system_has_ime() } {
            return;
        }

        if allowed {
            unsafe { ImmAssociateContextEx(hwnd, null_mut(), IACE_DEFAULT) };
        } else {
            unsafe { ImmAssociateContextEx(hwnd, null_mut(), IACE_CHILDREN) };
        }
    }

    unsafe fn system_has_ime() -> bool {
        unsafe { GetSystemMetrics(SM_IMMENABLED) != 0 }
    }
}

impl Drop for ImeContext {
    fn drop(&mut self) {
        unsafe { ImmReleaseContext(self.hwnd, self.himc) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_composition_window_is_taken_off_the_list() {
        // ISC_SHOWUIALL, which Windows sends when the window gains focus.
        let all = 0xC000_000F_u32 as LPARAM;
        let kept = without_composition_window(all);
        assert_eq!(kept & ISC_SHOWUICOMPOSITIONWINDOW as LPARAM, 0);
        assert_eq!(kept | ISC_SHOWUICOMPOSITIONWINDOW as LPARAM, all);
        assert_eq!(without_composition_window(0), 0);
    }

    #[test]
    fn positions_follow_utf16_units() {
        // U+20BB7 takes two UTF-16 units and four bytes.
        let text = "\u{20BB7}\u{91CE}a";
        assert_eq!(byte_offset(text, 0), 0);
        assert_eq!(byte_offset(text, 2), 4);
        assert_eq!(byte_offset(text, 3), 7);
        assert_eq!(byte_offset(text, 9), text.len());

        let target = ATTR_TARGET_CONVERTED as u8;
        assert_eq!(targeted_clause(text, &[0, 0, target, 0]), Some((4, 7)));
        assert_eq!(targeted_clause(text, &[target, target, 0, 0]), Some((0, 4)));
        assert_eq!(targeted_clause(text, &[0, 0, 0, target]), Some((7, 8)));
        assert_eq!(targeted_clause(text, &[0; 4]), None);
        assert_eq!(targeted_clause(text, &[]), None);
    }
}
