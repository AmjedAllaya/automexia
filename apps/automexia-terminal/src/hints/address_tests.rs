use super::*;
use crate::renderer::ui_theme::{self, UiTheme};

/// One unit a character, so the widths below can be counted by hand.
fn characters(text: &str) -> f32 {
    text.chars().count() as f32
}

#[test]
fn hidden_and_reordering_characters_are_written_out() {
    assert_eq!(
        readable("https://example.invalid/a b"),
        "https://example.invalid/a b"
    );
    assert_eq!(
        readable("https://example.invalid/\u{202e}gpj.exe"),
        "https://example.invalid/%E2%80%AEgpj.exe"
    );
    assert_eq!(
        readable("a\u{200b}b\u{a0}c\u{ad}d\x1b"),
        "a%E2%80%8Bb%C2%A0c%C2%ADd%1B"
    );
    assert_eq!(
        readable("https://exämple.invalid"),
        "https://exämple.invalid"
    );
    let long = "a".repeat(MAX_SHOWN_CHARS + 1);
    assert_eq!(readable(&long).chars().count(), MAX_SHOWN_CHARS + 1);
    assert!(readable(&long).ends_with('…'));
}

#[test]
fn a_shortened_web_address_keeps_where_it_goes() {
    let address = "https://example.invalid/a/very/long/path";
    assert_eq!(fit(address, 100.0, characters), address);
    assert_eq!(
        fit(address, 30.0, characters),
        "https://example.invalid/a/ver…"
    );
    // A host that only looks like a trusted one keeps its real end.
    let disguised = "https://trusted.example.com.attacker.invalid/login";
    assert_eq!(
        fit(disguised, 30.0, characters),
        "https://…om.attacker.invalid/…"
    );
    // Browsers end a host at a backslash, and so does the shortened text.
    let backslash = "https://attacker.invalid\\@trusted.example/a/long/path";
    assert!(fit(backslash, 40.0, characters).starts_with("https://attacker.invalid\\"));
}

#[test]
fn a_shortened_path_keeps_the_file_it_names() {
    for path in [
        "file:///home/someone/projects/demo/src/main.rs",
        "/home/someone/projects/demo/src/main.rs",
    ] {
        let shown = fit(path, 16.0, characters);
        assert!(
            shown.starts_with('…') && shown.ends_with("src/main.rs"),
            "{shown}"
        );
    }
}

#[test]
fn the_opening_click_is_named_for_the_platform() {
    let alt = vec!["Alt".to_owned()];
    let command = vec!["Super".to_owned()];
    let both = vec!["Control".to_owned(), "Shift".to_owned()];
    assert_eq!(
        click_label(&alt, PlatformFamily::Windows),
        "Alt+click to open"
    );
    assert_eq!(
        click_label(&command, PlatformFamily::Macos),
        "Cmd+click to open"
    );
    assert_eq!(
        click_label(&both, PlatformFamily::LinuxBsd),
        "Ctrl+Shift+click to open"
    );
    assert_eq!(click_label(&[], PlatformFamily::LinuxBsd), "Click to open");
}

fn text() -> Text {
    use rio_backend::sugarloaf::font::{
        constants, FontData, FontLibrary, FontLibraryData,
    };
    let mut data = FontLibraryData::default();
    data.insert(FontData::from_static_slice(constants::FONT_CASCADIA_CODE_NF).unwrap());
    let fonts = FontLibrary {
        inner: std::sync::Arc::new(parking_lot::RwLock::new(data)),
    };
    let mut text = Text::new(&fonts);
    text.init_cpu();
    text
}

#[test]
fn the_card_stays_in_the_pane_and_away_from_the_pointer() {
    let theme = UiTheme::resolve(ui_theme::CARD, ui_theme::TEXT, ui_theme::MUTED_TEXT);
    let mut text = text();
    let link = LinkAddress::new(
        "https://example.invalid/docs",
        Some("Alt+click to open".to_owned()),
    );
    let pane = [8.0, 40.0, 600.0, 300.0];
    let low = layout(&mut text, &link, pane, 100.0, theme).unwrap();
    assert_eq!(low.rect[1], 40.0 + 300.0 - HEIGHT);
    let high = layout(&mut text, &link, pane, 330.0, theme).unwrap();
    assert_eq!(high.rect[1], 40.0);
    for card in [low, high] {
        let [x, _, width, _] = card.rect;
        assert!(x == 8.0 && width <= 600.0);
        assert_eq!(card.labels[0].2, "https://example.invalid/docs");
    }
    // A narrow pane drops the note before it shortens the address.
    let narrow = layout(&mut text, &link, [0.0, 0.0, 120.0, 100.0], 10.0, theme);
    assert!(narrow.is_none_or(|card| card.rect[2] <= 120.0 && card.labels.len() <= 2));
    for pane in [
        [0.0, 0.0, 1.0, 1.0],
        [0.0, 0.0, 600.0, 4.0],
        [f32::NAN, 0.0, 600.0, 300.0],
    ] {
        assert!(layout(&mut text, &link, pane, 0.0, theme).is_none());
    }
}
