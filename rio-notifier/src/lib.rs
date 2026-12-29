use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Request notification authorization from the OS.
/// On macOS this triggers the permission prompt on first call.
/// No-op on other platforms.
pub fn request_authorization() {
    #[cfg(target_os = "macos")]
    platform::request_authorization();
}

/// How the desktop identifies the application sending notifications.
///
/// The notifier owns no product identity of its own: the application passes
/// the same identifiers its installers register, so notifications are
/// attributed to the installed application on every platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppIdentity {
    /// Display name, also used as the title when a notification has none.
    pub name: &'static str,
    /// Windows AppUserModelID. Windows shows a toast only when a Start menu
    /// shortcut carrying the same ID is installed.
    pub windows_app_id: &'static str,
    /// Freedesktop desktop-entry name, also used as the icon-theme name.
    pub desktop_entry: &'static str,
}

/// Longest title, in characters, handed to the platform notifier.
pub const MAX_TITLE_CHARS: usize = 256;
/// Longest body, in characters, handed to the platform notifier.
pub const MAX_BODY_CHARS: usize = 2048;
/// Notifications admitted per [`NOTIFICATION_WINDOW`]; the rest are dropped.
pub const MAX_NOTIFICATIONS_PER_WINDOW: u32 = 3;
/// Length of one notification rate-limit window.
pub const NOTIFICATION_WINDOW: Duration = Duration::from_secs(5);

/// Fixed-window admission state shared by every sender in the process.
#[derive(Debug, Default)]
struct RateLimit {
    window_start: Option<Instant>,
    admitted: u32,
}

impl RateLimit {
    fn admit(&mut self, now: Instant) -> bool {
        let expired = self.window_start.is_none_or(|start| {
            now.saturating_duration_since(start) >= NOTIFICATION_WINDOW
        });
        if expired {
            self.window_start = Some(now);
            self.admitted = 0;
        }
        if self.admitted >= MAX_NOTIFICATIONS_PER_WINDOW {
            return false;
        }
        self.admitted += 1;
        true
    }
}

static RATE_LIMIT: Mutex<RateLimit> = Mutex::new(RateLimit {
    window_start: None,
    admitted: 0,
});

/// Longest prefix of `value` holding at most `max_chars` characters.
fn bounded(value: &str, max_chars: usize) -> &str {
    value
        .char_indices()
        .nth(max_chars)
        .map_or(value, |(end, _)| &value[..end])
}

/// At most `max_chars` characters of `value` without control characters,
/// keeping line breaks and tabs. Platform APIs reject or garble the rest; a
/// NUL even makes the D-Bus message invalid.
fn printable(value: &str, max_chars: usize) -> String {
    bounded(value, max_chars)
        .chars()
        .filter(|character| matches!(character, '\n' | '\t') || !character.is_control())
        .collect()
}

/// Send a desktop notification using the platform's native API.
///
/// - **macOS**: `UNUserNotificationCenter` (requires app bundle with identifier).
/// - **Linux**: D-Bus `org.freedesktop.Notifications`.
/// - **Windows**: Toast notifications via `windows` crate.
///
/// Titles and bodies usually come from untrusted terminal output (OSC 9 /
/// OSC 777), so both are length-bounded and the process admits at most
/// [`MAX_NOTIFICATIONS_PER_WINDOW`] per [`NOTIFICATION_WINDOW`]. Excess
/// requests are dropped rather than queued, which also bounds the number of
/// sender threads.
///
/// Spawns a background thread so the caller is never blocked.
pub fn send_notification(app: AppIdentity, title: &str, body: &str) {
    let admitted = RATE_LIMIT
        .lock()
        .is_ok_and(|mut limit| limit.admit(Instant::now()));
    if !admitted {
        return;
    }

    let title = match printable(title, MAX_TITLE_CHARS) {
        title if title.trim().is_empty() => app.name.to_string(),
        title => title,
    };
    let body = printable(body, MAX_BODY_CHARS);

    std::thread::spawn(move || {
        platform::notify(app, &title, &body);
    });
}

/// Escape `value` for an XML text node, dropping characters XML 1.0 forbids.
///
/// Toast payloads are XML documents. Interpolating raw text would let output
/// inject elements (buttons, protocol activations, remote images) or make
/// `LoadXml` reject the toast outright.
#[cfg_attr(
    not(target_os = "windows"),
    allow(
        dead_code,
        reason = "only the Windows toast payload needs XML escaping"
    )
)]
fn escape_xml_text(value: &str) -> String {
    escape_markup(value, true)
}

/// Body text for a freedesktop notification server.
///
/// Servers advertising `body-markup` interpret a subset of XML in the body:
/// links, images (which may be fetched from remote URLs) and styling. Output
/// must not be able to inject those, so markup characters become entities.
/// Servers without that capability display the body verbatim.
#[cfg_attr(
    any(target_os = "macos", target_os = "windows"),
    allow(dead_code, reason = "only freedesktop notification servers use this")
)]
fn freedesktop_body(body: &str, server_parses_markup: bool) -> String {
    if server_parses_markup {
        // Quotes stay literal: they are inert in text and not every server
        // decodes `&apos;`.
        escape_markup(body, false)
    } else {
        body.to_string()
    }
}

fn escape_markup(value: &str, escape_quotes: bool) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' if escape_quotes => escaped.push_str("&quot;"),
            '\'' if escape_quotes => escaped.push_str("&apos;"),
            '\t' | '\n' | '\r' => escaped.push(character),
            // C0 controls are invalid XML 1.0; C1 controls only garble text.
            other if other.is_control() => {}
            '\u{fffe}' | '\u{ffff}' => {}
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_text_escapes_markup_and_drops_invalid_characters() {
        assert_eq!(
            escape_xml_text(
                "a</text><action content='x' arguments=\"y\"/>&\u{7}\u{fffe}\tb"
            ),
            "a&lt;/text&gt;&lt;action content=&apos;x&apos; \
             arguments=&quot;y&quot;/&gt;&amp;\tb"
        );
        assert_eq!(escape_xml_text("plain café ✓"), "plain café ✓");
    }

    #[test]
    fn freedesktop_body_escapes_markup_only_for_markup_servers() {
        let body = "<a href=\"https://example.invalid\">x</a> & <img src='y'/> it's";
        assert_eq!(
            freedesktop_body(body, true),
            "&lt;a href=\"https://example.invalid\"&gt;x&lt;/a&gt; &amp; \
             &lt;img src='y'/&gt; it's"
        );
        assert_eq!(freedesktop_body(body, false), body);
        assert_eq!(freedesktop_body("line\nnext\u{1b}", true), "line\nnext");
    }

    #[test]
    fn printable_bounds_and_drops_control_characters() {
        assert_eq!(
            printable("a\u{0}b\u{1b}[31mc\u{85}d\te\nf", 64),
            "ab[31mcd\te\nf"
        );
        assert_eq!(printable("\u{7}\u{7}xyz", 3), "x");
        assert_eq!(printable("", 8), "");
    }

    #[test]
    fn bounded_cuts_on_character_boundaries() {
        assert_eq!(bounded("héllo", 2), "hé");
        assert_eq!(bounded("héllo", 5), "héllo");
        assert_eq!(bounded("héllo", 50), "héllo");
        assert_eq!(bounded("", 0), "");
        assert_eq!(bounded("✓✓", 0), "");
    }

    #[test]
    fn rate_limit_admits_a_bounded_burst_per_window() {
        let start = Instant::now();
        let mut limit = RateLimit::default();
        for _ in 0..MAX_NOTIFICATIONS_PER_WINDOW {
            assert!(limit.admit(start));
        }
        assert!(!limit.admit(start));
        assert!(!limit.admit(start + NOTIFICATION_WINDOW - Duration::from_millis(1)));
        assert!(limit.admit(start + NOTIFICATION_WINDOW));
        assert_eq!(limit.admitted, 1);
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use block2::RcBlock;
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
        UNUserNotificationCenter,
    };
    use std::sync::Once;

    pub(crate) fn request_authorization() {
        static INIT: Once = Once::new();
        INIT.call_once(|| unsafe {
            let bundle: *mut Object = msg_send![class!(NSBundle), mainBundle];
            if bundle.is_null() {
                return;
            }
            let bundle_id: *mut Object = msg_send![bundle, bundleIdentifier];
            if bundle_id.is_null() {
                return;
            }

            let center = UNUserNotificationCenter::currentNotificationCenter();
            center.requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                &RcBlock::new(|_ok: Bool, _err: *mut NSError| {}),
            );
        });
    }

    pub fn notify(_app: super::AppIdentity, title: &str, body: &str) {
        unsafe {
            // UNUserNotificationCenter crashes if the app has no bundle
            // identifier (e.g. cargo run). Guard like Kitty does.
            let bundle: *mut Object = msg_send![class!(NSBundle), mainBundle];
            if bundle.is_null() {
                return;
            }
            let bundle_id: *mut Object = msg_send![bundle, bundleIdentifier];
            if bundle_id.is_null() {
                return;
            }

            let center = UNUserNotificationCenter::currentNotificationCenter();

            let content = UNMutableNotificationContent::new();
            content.setTitle(&NSString::from_str(title));
            content.setBody(&NSString::from_str(body));

            let identifier = NSString::from_str("rio-notification");
            let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                &identifier,
                &content,
                None,
            );

            center.addNotificationRequest_withCompletionHandler(&request, None);
        }
    }
}

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
mod platform {
    use std::collections::HashMap;

    pub fn notify(app: super::AppIdentity, title: &str, body: &str) {
        let Ok(connection) = zbus::blocking::Connection::session() else {
            return;
        };
        let Ok(proxy) = zbus::blocking::Proxy::new(
            &connection,
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
        ) else {
            return;
        };
        let capabilities: zbus::Result<Vec<String>> = proxy.call("GetCapabilities", &());
        let parses_markup = match capabilities {
            Ok(capabilities) => capabilities
                .iter()
                .any(|capability| capability == "body-markup"),
            // When the server cannot say, escaping is the safe choice: at
            // worst an entity shows literally, never injected markup.
            Err(_) => true,
        };
        let body = super::freedesktop_body(body, parses_markup);
        let mut hints: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        hints.insert(
            "desktop-entry",
            zbus::zvariant::Value::from(app.desktop_entry),
        );
        let _: Result<u32, _> = proxy.call(
            "Notify",
            &(
                app.name,          // app_name
                0u32,              // replaces_id
                app.desktop_entry, // app_icon (icon-theme name)
                title,             // summary (never markup)
                body.as_str(),     // body
                &[] as &[&str],    // actions
                &hints,            // hints
                -1i32,             // expire_timeout
            ),
        );
    }
}

#[cfg(target_os = "windows")]
mod platform {
    pub fn notify(app: super::AppIdentity, title: &str, body: &str) {
        use windows::core::HSTRING;
        use windows::Data::Xml::Dom::XmlDocument;
        use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

        let Ok(xml) = XmlDocument::new() else {
            return;
        };
        let toast_xml = format!(
            r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
            super::escape_xml_text(title),
            super::escape_xml_text(body),
        );
        if xml.LoadXml(&HSTRING::from(&toast_xml)).is_err() {
            return;
        }
        let Ok(toast) = ToastNotification::CreateToastNotification(&xml) else {
            return;
        };
        // The installer's Start menu shortcut registers this AppUserModelID;
        // Windows drops toasts for IDs that no shortcut registers.
        let Ok(notifier) = ToastNotificationManager::CreateToastNotifierWithId(
            &HSTRING::from(app.windows_app_id),
        ) else {
            return;
        };
        let _ = notifier.Show(&toast);
    }
}
