use super::*;

fn view() -> TableView {
    let mut view = TableView::default();
    let table = Table::detect(
        (0..40)
            .map(|row| format!("row{row:02}     value-{row:02}       detail-{row:02}"))
            .collect(),
        cell_width,
    )
    .unwrap();
    view.open(7, Ok(table));
    view.fit(240.0, 220.0, 14.0, 9.0);
    view
}

#[test]
fn table_view_navigation_is_local_bounded_and_reversible() {
    let mut view = view();
    let original = view.copy_text().unwrap();
    let mods = ModifiersState::empty();
    for _ in 0..200 {
        assert_eq!(
            view.key(&Key::Named(NamedKey::ArrowRight), mods, true),
            Effect::Consumed
        );
        view.key(&Key::Named(NamedKey::ArrowDown), mods, true);
    }
    assert!(view.viewport.column() > 0);
    assert!(view.viewport.row() > 0);
    view.key(&Key::Named(NamedKey::Home), ModifiersState::CONTROL, true);
    assert_eq!((view.viewport.column(), view.viewport.row()), (0, 0));
    assert_eq!(view.copy_text().unwrap(), original);
    assert!(!original.contains('│'));
    assert_eq!(
        view.key(&Key::Character("v".into()), ModifiersState::CONTROL, true),
        Effect::Consumed
    );
    assert_eq!(
        view.key(&Key::Named(NamedKey::Escape), mods, false),
        Effect::Consumed
    );
    assert_eq!(
        view.key(&Key::Named(NamedKey::Escape), mods, true),
        Effect::Close
    );
    view.close();
    assert!(view.content.is_none());
    assert!(view.copy_text().is_none());
    assert_eq!(
        view.key(&Key::Character("x".into()), mods, true),
        Effect::Pass
    );
}

#[test]
fn menu_back_table_aliases_leave_source_and_viewport_unchanged() {
    let mut view = view();
    let original = view.copy_text();
    for (key, modifiers) in [
        (NamedKey::ArrowLeft, ModifiersState::ALT),
        (NamedKey::Backspace, ModifiersState::empty()),
    ] {
        assert_eq!(view.key(&Key::Named(key), modifiers, true), Effect::Close);
        assert_eq!((view.viewport.column(), view.viewport.row()), (0, 0));
        assert_eq!(view.copy_text(), original);
    }
}

#[test]
fn table_view_keyboard_focus_exposes_table_back_and_copy() {
    let mut view = view();
    let mods = ModifiersState::empty();
    // The rows own Space and Enter first, so neither leaves or copies by accident.
    assert_eq!(view.focus, Focus::Table);
    assert_eq!(
        view.key(&Key::Named(NamedKey::Enter), mods, true),
        Effect::Consumed
    );
    view.key(&Key::Named(NamedKey::Tab), mods, true);
    assert_eq!(view.focus, Focus::Back);
    assert_eq!(
        view.key(&Key::Named(NamedKey::Enter), mods, true),
        Effect::Close
    );
    view.key(&Key::Named(NamedKey::Tab), mods, true);
    assert_eq!(view.focus, Focus::Copy);
    assert_eq!(
        view.key(&Key::Named(NamedKey::Enter), mods, true),
        Effect::Copy
    );
    assert_eq!(
        view.key(&Key::Named(NamedKey::Space), mods, true),
        Effect::Copy
    );
    view.key(&Key::Named(NamedKey::Tab), ModifiersState::SHIFT, true);
    assert_eq!(view.focus, Focus::Back);
    view.key(&Key::Named(NamedKey::Tab), ModifiersState::SHIFT, true);
    assert_eq!(view.focus, Focus::Table);
    assert_eq!(
        view.key(&Key::Character("c".into()), ModifiersState::SUPER, true),
        Effect::Copy
    );
}

#[test]
fn table_view_fractional_scroll_invalid_deltas_and_route_cleanup() {
    let mut view = view();
    for _ in 0..4 {
        view.scroll(0.25, 0.25);
    }
    assert_eq!((view.viewport.column(), view.viewport.row()), (1, 1));
    view.scroll(f32::NAN, f32::INFINITY);
    assert_eq!((view.viewport.column(), view.viewport.row()), (1, 1));
    view.retain_route(7);
    assert!(view.is_open());
    view.retain_route(8);
    assert!(!view.is_open());
    assert_eq!(view.wheel, [0.0; 2]);
}

#[test]
fn table_view_tiny_to_8k_layouts_never_overlap_or_escape() {
    let mut view = view();
    let source = view.copy_text().unwrap();
    for scale in [1.0, 1.25, 2.0, 3.0] {
        for (w, h) in [
            (0.0, 0.0),
            (1.0, 1.0),
            (100.0, 80.0),
            (240.0, 120.0),
            (800.0, 600.0),
            (7680.0, 4320.0),
        ] {
            view.fit(w / scale, h / scale, 14.0, 9.0);
            let l = view.layout;
            for r in [l.body, l.track, l.status, l.back, l.copy] {
                assert!(r.w >= 0.0 && r.h >= 0.0);
                assert!(r.x + r.w <= w / scale + 0.01);
                assert!(r.y + r.h <= h / scale + 0.01);
            }
            if l.copy.w > 0.0 {
                assert!(l.back.x + l.back.w <= l.copy.x);
            }
            view.key(&Key::Named(NamedKey::End), ModifiersState::CONTROL, true);
            assert_eq!(view.copy_text().unwrap(), source);
        }
    }
}

#[test]
fn live_terminal_backdrop_table_view_preserves_exterior_and_opaque_content() {
    let mut view = view();
    let theme = UiTheme::from_colors(&rio_backend::config::colors::Colors::default());
    for (width, height) in [(320.0, 420.0), (960.0, 620.0), (1920.0, 1080.0)] {
        view.fit(width, height, 14.0, 9.0);
        let mut canvas = Canvas::new();
        view.draw(&mut canvas, theme);
        let card = view.layout.card;
        assert!(card.x > 0.0 && card.y > 0.0);
        assert!(card.w < width && card.h < height);
        assert_eq!(canvas.rects[0], (card, theme.background));
        assert_eq!(theme.background[3], 1.0);
        for (rect, _) in canvas.rects {
            assert!(rect.x >= card.x && rect.y >= card.y);
            assert!(rect.x + rect.w <= card.x + card.w + 0.01);
            assert!(rect.y + rect.h <= card.y + card.h + 0.01);
        }
    }
}

#[test]
fn table_view_ime_and_file_drop_cannot_reach_the_shell() {
    let mut view = view();
    assert_eq!(
        view.event(
            &WindowEvent::Ime(rio_window::event::Ime::Commit("untrusted input".into())),
            ModifiersState::empty(),
            1.0
        ),
        Effect::Consumed
    );
    assert_eq!(
        view.event(
            &WindowEvent::HoveredFileCancelled,
            ModifiersState::empty(),
            1.0
        ),
        Effect::Consumed
    );
    view.dragging = true;
    view.pressed = Some(Press::Copy);
    view.event(&WindowEvent::Focused(false), ModifiersState::empty(), 1.0);
    assert!(!view.dragging);
    assert_eq!(view.pressed, None);
}

#[test]
fn table_view_scroll_track_reaches_both_edges() {
    let mut view = view();
    let track = view.layout.track;
    view.pointer = (track.x + track.w, track.y);
    view.pan_track();
    assert!(view.viewport.column() > 0);
    view.pointer = (track.x, track.y);
    view.pan_track();
    assert_eq!(view.viewport.column(), 0);
}

fn headed_view() -> TableView {
    let mut view = TableView::default();
    let table = Table::detect(
        [
            "NAME      STATUS     NOTE",
            "api       Ready      said \"hi\", then left",
            "batch     NotReady   <none>",
        ]
        .map(String::from)
        .to_vec(),
        cell_width,
    )
    .unwrap();
    view.open(7, Ok(table));
    view.fit(900.0, 400.0, 14.0, 9.0);
    view
}

fn press(view: &mut TableView, key: &str, mods: ModifiersState) -> Effect {
    view.key(&Key::Character(key.into()), mods, true)
}

#[test]
fn table_view_copy_format_cycles_only_through_what_the_table_supports() {
    // Rows with no header evidence can only be copied as the terminal's text.
    let mut bare = view();
    assert!(!bare.can_format());
    let original = bare.copy_text().unwrap();
    assert_eq!(
        press(&mut bare, "f", ModifiersState::empty()),
        Effect::Consumed
    );
    assert_eq!(bare.format, ExportFormat::Plain);
    assert_eq!(bare.copy_text().unwrap(), original);
    let summary = bare.accessibility_summary();
    assert!(
        summary.starts_with("Table viewer. Row 1 of 40."),
        "{summary}"
    );
    assert!(
        !summary.contains("S sorts"),
        "no columns, no sort: {summary}"
    );

    let mut view = headed_view();
    assert!(view.can_format());
    let plain = view.copy_text().unwrap();
    assert_eq!(plain, view.table().unwrap().source().join("\n"));
    let mut seen = vec![view.format];
    for _ in 0..5 {
        press(&mut view, "f", ModifiersState::empty());
        seen.push(view.format);
    }
    assert_eq!(
        seen,
        [
            ExportFormat::Plain,
            ExportFormat::Tsv,
            ExportFormat::Csv,
            ExportFormat::Markdown,
            ExportFormat::Json,
            ExportFormat::Plain,
        ]
    );
    // Shift reverses, and a control chord is never a format change.
    press(&mut view, "F", ModifiersState::SHIFT);
    assert_eq!(view.format, ExportFormat::Json);
    press(&mut view, "f", ModifiersState::CONTROL);
    press(&mut view, "f", ModifiersState::ALT);
    assert_eq!(view.format, ExportFormat::Json);
    press(&mut view, "F", ModifiersState::SHIFT);
    assert_eq!(view.format, ExportFormat::Markdown);
}

#[test]
fn table_view_copies_in_the_chosen_format_and_returns_to_plain_text_on_reopen() {
    let mut view = headed_view();
    press(&mut view, "f", ModifiersState::empty());
    assert_eq!(
        view.copy_text().unwrap(),
        "NAME\tSTATUS\tNOTE\napi\tReady\tsaid \"hi\", then left\nbatch\tNotReady\t<none>"
    );
    press(&mut view, "f", ModifiersState::empty());
    assert_eq!(
        view.copy_text().unwrap(),
        "NAME,STATUS,NOTE\napi,Ready,\"said \"\"hi\"\", then left\"\nbatch,NotReady,<none>"
    );
    press(&mut view, "f", ModifiersState::empty());
    assert!(view
        .copy_text()
        .unwrap()
        .contains("| batch | NotReady | \\<none> |"));
    assert!(view
        .accessibility_summary()
        .contains("Copy format Markdown"));
    // Ctrl+C and Enter on Copy still copy, in whatever format is chosen.
    assert_eq!(
        view.key(&Key::Character("c".into()), ModifiersState::CONTROL, true),
        Effect::Copy
    );
    // A fresh capture always starts as the terminal's own text.
    let table = Table::detect(
        ["NAME   READY", "api    1/1", "db     0/1"]
            .map(String::from)
            .to_vec(),
        cell_width,
    )
    .unwrap();
    view.open(7, Ok(table));
    assert_eq!(view.format, ExportFormat::Plain);
    assert_eq!(
        view.copy_text().unwrap(),
        "NAME   READY\napi    1/1\ndb     0/1"
    );
}

#[test]
fn table_view_format_button_cycles_by_pointer_and_never_copies() {
    let mut view = headed_view();
    let format = view.layout.format;
    assert!(format.w > 0.0, "a wide card shows the format button");
    // It sits between Back and Copy and inside the card.
    assert!(view.layout.back.x + view.layout.back.w <= format.x);
    assert!(format.x + format.w <= view.layout.copy.x);
    let device = unsafe { rio_window::event::DeviceId::dummy() };
    let mouse = |state| WindowEvent::MouseInput {
        device_id: device,
        state,
        button: MouseButton::Left,
    };
    view.pointer = (format.x + 2.0, format.y + 2.0);
    assert_eq!(
        view.event(&mouse(ElementState::Pressed), ModifiersState::empty(), 1.0),
        Effect::Consumed
    );
    assert_eq!(view.pressed, Some(Press::Format));
    assert_eq!(
        view.event(&mouse(ElementState::Released), ModifiersState::empty(), 1.0),
        Effect::Consumed,
        "changing the format never copies"
    );
    assert_eq!(view.format, ExportFormat::Tsv);
    // Releasing elsewhere cancels the press.
    view.pointer = (format.x + 2.0, format.y + 2.0);
    view.event(&mouse(ElementState::Pressed), ModifiersState::empty(), 1.0);
    view.pointer = (view.layout.body.x, view.layout.body.y + 1.0);
    view.event(&mouse(ElementState::Released), ModifiersState::empty(), 1.0);
    assert_eq!(view.format, ExportFormat::Tsv);
    assert_eq!(view.pressed, None);
}

#[test]
fn table_view_format_button_stays_inside_the_card_and_hides_when_cramped() {
    let mut view = headed_view();
    for scale in [1.0, 1.25, 2.0, 3.0] {
        for (w, h) in [
            (0.0, 0.0),
            (100.0, 80.0),
            (240.0, 120.0),
            (479.0, 300.0),
            (800.0, 600.0),
            (7680.0, 4320.0),
        ] {
            view.fit(w / scale, h / scale, 14.0, 9.0);
            let l = view.layout;
            for r in [l.format, l.back, l.copy] {
                assert!(r.x + r.w <= w / scale + 0.01);
                assert!(r.y + r.h <= h / scale + 0.01);
            }
            if l.format.w > 0.0 {
                assert!(l.back.x + l.back.w <= l.format.x);
                assert!(l.format.x + l.format.w <= l.copy.x);
            }
            if l.card.w < FORMAT_MIN_CARD_WIDTH {
                assert_eq!(l.format.w, 0.0);
            }
        }
    }
}

#[test]
fn table_view_format_is_not_offered_after_a_capture_error() {
    for error in [TableError::NotTable, TableError::Capacity] {
        let mut view = TableView::default();
        view.open(7, Err(error));
        view.fit(900.0, 400.0, 14.0, 9.0);
        assert!(!view.can_format());
        press(&mut view, "f", ModifiersState::empty());
        assert_eq!(view.format, ExportFormat::Plain);
        assert!(view.copy_text().is_none());
    }
}

struct Canvas {
    text: rio_backend::sugarloaf::text::Text,
    rects: Vec<(Rect, [f32; 4])>,
}

#[test]
fn table_view_copy_request_does_not_invent_platform_confirmation() {
    let view = view();
    let theme = UiTheme::resolve(ui_theme::CARD, ui_theme::TEXT, ui_theme::MUTED_TEXT);
    let mut before = Canvas::new();
    view.draw(&mut before, theme);
    let pixels = before.pixels(240, 220);
    // Clipboard::set has no success result. Preparing a copy must not paint a
    // success badge when the platform might reject the actual clipboard write.
    assert!(view.copy_text().is_some());
    let mut after = Canvas::new();
    view.draw(&mut after, theme);
    assert_eq!(pixels, after.pixels(240, 220));
}

#[test]
fn table_view_narrow_error_guidance_wraps_and_has_no_dead_copy_action() {
    let theme = UiTheme::resolve(ui_theme::CARD, ui_theme::TEXT, ui_theme::MUTED_TEXT);
    let c = color_u8(theme.background);
    let background = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
    for error in [
        TableError::NotTable,
        TableError::InvalidText,
        TableError::Capacity,
    ] {
        let mut view = TableView::default();
        view.open(7, Err(error));
        view.fit(280.0, 200.0, 14.0, 9.0);
        view.key(&Key::Named(NamedKey::Tab), ModifiersState::empty(), true);
        assert_eq!(view.focus, Focus::Back);
        assert_eq!(
            view.key(&Key::Character("c".into()), ModifiersState::CONTROL, true),
            Effect::Consumed
        );
        let mut canvas = Canvas::new();
        view.draw(&mut canvas, theme);
        let pixels = canvas.pixels(280, 200);
        assert!(
            pixels[78 * 280..100 * 280].iter().any(|p| *p != background),
            "long error guidance must paint the second line"
        );
    }
}
impl Canvas {
    fn new() -> Self {
        use rio_backend::sugarloaf::font::{
            constants, FontData, FontLibrary, FontLibraryData,
        };
        let mut data = FontLibraryData::default();
        data.insert(
            FontData::from_static_slice(constants::FONT_CASCADIA_CODE_NF).unwrap(),
        );
        let fonts = FontLibrary {
            inner: std::sync::Arc::new(parking_lot::RwLock::new(data)),
        };
        let mut text = rio_backend::sugarloaf::text::Text::new(&fonts);
        text.init_cpu();
        Self {
            text,
            rects: Vec::new(),
        }
    }
    fn pixels(&mut self, width: u32, height: u32) -> Vec<u32> {
        let mut pixels = vec![0; width as usize * height as usize];
        // Independent pixel-centre rasterizer; no production hit-test/layout
        // helper computes coverage. The real font shaper paints the labels.
        for (rect, color) in &self.rects {
            let c = color_u8(*color);
            let pixel = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
            for y in 0..height {
                for x in 0..width {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    if px >= rect.x
                        && px < rect.x + rect.w
                        && py >= rect.y
                        && py < rect.y + rect.h
                    {
                        pixels[(y * width + x) as usize] = pixel;
                    }
                }
            }
        }
        self.text.render_cpu_base(&mut pixels, width, height);
        self.text.render_cpu_modal(&mut pixels, width, height);
        pixels
    }
}
impl TableCanvas for Canvas {
    fn text_mut(&mut self) -> &mut rio_backend::sugarloaf::text::Text {
        &mut self.text
    }
    fn begin_modal_layer(&mut self) {
        // This isolated surface has no underlying UI. CPU evidence tests the
        // exact draw stream, not the native compositor's modal phase ordering.
    }
    fn end_modal_layer(&mut self) {}
    fn paint_rect(&mut self, rect: Rect, color: [f32; 4]) {
        self.rects.push((rect, color));
    }
}

#[test]
fn table_view_parser_to_pixels_restores_exact_columns_after_extreme_navigation() {
    use rio_backend::{
        ansi::CursorShape,
        crosswords::{Crosswords, CrosswordsSize},
        event::{VoidListener, WindowId},
        performer::handler::Processor,
    };
    let mut terminal = Crosswords::new(
        CrosswordsSize::new(100, 24),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        2000,
    );
    Processor::default().advance(&mut terminal, b"NAME                 READY    STATUS       RESTARTS    AGE\r\nexample-api          1/1      Running      0           2d\r\nexample-job          0/1      Completed    0           1d\r\nexample-cache        0/1      Pending      1           1d\r\n\r\nlambda ");
    let mut view = TableView::default();
    view.open(7, crate::automexia::table_output::capture(&terminal));
    let source = view.copy_text().unwrap();
    let theme = UiTheme::resolve(ui_theme::CARD, ui_theme::TEXT, ui_theme::MUTED_TEXT);
    view.fit(760.0, 260.0, 14.0, 9.0);
    let mut before = Canvas::new();
    view.draw(&mut before, theme);
    // Independent fixture geometry: 16px outer margin and inner padding,
    // 56px toolbar, 22px rows. The terminal remains visible outside the card.
    let row_lines: Vec<_> = before
        .rects
        .iter()
        .filter(|(r, _)| r.h == 1.0 && r.w == 696.0)
        .map(|(r, _)| r.y)
        .collect();
    assert_eq!(row_lines, [93.0, 115.0, 137.0, 159.0]);
    let pixels = before.pixels(760, 260);
    for (w, h) in [(1.0, 1.0), (130.0, 180.0), (7680.0, 4320.0), (320.0, 180.0)] {
        view.fit(w, h, 14.0, 9.0);
        view.key(&Key::Named(NamedKey::End), ModifiersState::CONTROL, true);
    }
    view.key(&Key::Named(NamedKey::Home), ModifiersState::CONTROL, true);
    view.fit(760.0, 260.0, 14.0, 9.0);
    let mut after = Canvas::new();
    view.draw(&mut after, theme);
    assert_eq!(pixels, after.pixels(760, 260));
    assert_eq!(view.copy_text().unwrap(), source);
    let line = after
        .rects
        .iter_mut()
        .find(|(r, _)| r.y == 93.0 && r.h == 1.0)
        .unwrap();
    line.0.y += 1.0;
    assert_ne!(
        pixels,
        after.pixels(760, 260),
        "one-pixel separator mutation must be visible"
    );
    if let Some(path) = std::env::var_os("AUTOMEXIA_CORE_TABLE_PREVIEW") {
        image_rs::RgbImage::from_fn(760, 260, |x, y| {
            let pixel = pixels[(y * 760 + x) as usize];
            image_rs::Rgb([(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])
        })
        .save(path)
        .expect("write controlled core-table preview");
    }
}

fn pods_view() -> TableView {
    let table = Table::detect(
        [
            "NAME      READY  STATUS            RESTARTS  AGE",
            "api-10    1/1    Running           0         3d4h",
            "api-2     1/1    Running           12        27h",
            "api-1     0/1    CrashLoopBackOff  105       5m",
            "cache-0   2/2    Running           3         12s",
            "batch-7   0/1    Completed         0         -",
        ]
        .map(String::from)
        .to_vec(),
        cell_width,
    )
    .unwrap();
    let mut view = TableView::default();
    view.open(7, Ok(table));
    view.fit(900.0, 400.0, 14.0, 9.0);
    view
}

fn tap(view: &mut TableView, key: NamedKey) -> Effect {
    view.key(&Key::Named(key), ModifiersState::empty(), true)
}

fn shown(view: &TableView) -> Vec<usize> {
    view.explorer.as_ref().unwrap().shown().to_vec()
}

fn type_text(view: &mut TableView, text: &str) {
    for c in text.chars() {
        press(view, &c.to_string(), ModifiersState::empty());
    }
}

fn mouse(state: ElementState) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: unsafe { rio_window::event::DeviceId::dummy() },
        state,
        button: MouseButton::Left,
    }
}

#[test]
fn table_view_explorer_moves_a_cursor_that_stays_on_screen() {
    let mut view = view();
    assert_eq!(view.focus, Focus::Table);
    for _ in 0..30 {
        tap(&mut view, NamedKey::ArrowDown);
    }
    let explorer = view.explorer.as_ref().unwrap();
    assert_eq!(explorer.cursor(), 30);
    let (top, rows) = (view.viewport.row(), view.body_rows());
    assert!((top..top + rows).contains(&30), "{top} {rows}");
    // Shift pans without moving the cursor.
    view.key(&Key::Named(NamedKey::ArrowUp), ModifiersState::SHIFT, true);
    assert_eq!(view.explorer.as_ref().unwrap().cursor(), 30);
    assert_eq!(view.viewport.row(), top - 1);
    // Paging moves by what the body shows; Home and End jump.
    tap(&mut view, NamedKey::PageUp);
    assert_eq!(
        view.explorer.as_ref().unwrap().cursor(),
        30 - view.body_rows()
    );
    tap(&mut view, NamedKey::End);
    assert_eq!(view.explorer.as_ref().unwrap().cursor(), 39);
    tap(&mut view, NamedKey::Home);
    assert_eq!(view.explorer.as_ref().unwrap().cursor(), 0);
    assert_eq!(view.viewport.row(), 0);
}

#[test]
fn table_view_sorts_filters_marks_and_resets_from_the_keyboard() {
    let mut view = pods_view();
    assert!(view.explorer.as_ref().unwrap().has_columns());
    assert_eq!(view.copy_label(), "Copy all");
    // Sort by RESTARTS: ascending, descending, then the printed order.
    for _ in 0..3 {
        tap(&mut view, NamedKey::ArrowRight);
    }
    press(&mut view, "s", ModifiersState::empty());
    assert_eq!(shown(&view), [1, 5, 4, 2, 3]);
    assert_eq!(view.copy_label(), "Copy shown");
    press(&mut view, "S", ModifiersState::SHIFT);
    assert_eq!(shown(&view), [3, 2, 4, 1, 5]);
    press(&mut view, "s", ModifiersState::empty());
    assert_eq!(shown(&view), [1, 2, 3, 4, 5]);
    assert_eq!(view.copy_label(), "Copy all");
    // Typing a filter applies as it changes. Backspace and Escape belong to it:
    // neither leaves the viewer.
    assert_eq!(
        press(&mut view, "/", ModifiersState::empty()),
        Effect::Consumed
    );
    assert!(view.editing.is_some());
    type_text(&mut view, "run");
    assert_eq!(shown(&view), [1, 2, 4]);
    assert_eq!(tap(&mut view, NamedKey::Backspace), Effect::Consumed);
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "ru");
    assert_eq!(tap(&mut view, NamedKey::Escape), Effect::Consumed);
    assert!(view.editing.is_none());
    assert_eq!(shown(&view), [1, 2, 3, 4, 5]);
    press(&mut view, "/", ModifiersState::empty());
    type_text(&mut view, "running");
    tap(&mut view, NamedKey::Space);
    type_text(&mut view, "api");
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "running api");
    tap(&mut view, NamedKey::Enter);
    assert!(view.editing.is_none());
    assert_eq!(shown(&view), [1, 2]);
    // Mark everything shown; the table copies as those rows in the chosen format.
    press(&mut view, "a", ModifiersState::empty());
    assert_eq!(view.explorer.as_ref().unwrap().marked_count(), 2);
    assert_eq!(view.copy_label(), "Copy marked");
    press(&mut view, "f", ModifiersState::empty());
    press(&mut view, "f", ModifiersState::empty());
    assert_eq!(view.format, ExportFormat::Csv);
    assert_eq!(
        view.key(&Key::Character("c".into()), ModifiersState::CONTROL, true),
        Effect::Copy
    );
    assert_eq!(
        view.copy_text().unwrap(),
        "NAME,READY,STATUS,RESTARTS,AGE\napi-10,1/1,Running,0,3d4h\napi-2,1/1,Running,12,27h"
    );
    assert_eq!(view.copy_summary(), "Copied 2 marked rows as CSV");
    // R returns to the printed view with nothing marked.
    press(&mut view, "r", ModifiersState::empty());
    let explorer = view.explorer.as_ref().unwrap();
    assert!(explorer.is_original_view());
    assert_eq!(explorer.marked_count(), 0);
    assert_eq!(shown(&view), [1, 2, 3, 4, 5]);
    // Escape still closes the viewer when no filter is being typed.
    assert_eq!(tap(&mut view, NamedKey::Escape), Effect::Close);
}

#[test]
fn table_view_copies_exact_pieces_of_the_printed_rows() {
    let mut view = pods_view();
    assert_eq!(press(&mut view, "y", ModifiersState::empty()), Effect::Copy);
    assert_eq!(view.copy_text().as_deref(), Some("api-10"));
    assert_eq!(view.copy_summary(), "Copied the cell");
    assert_eq!(press(&mut view, "c", ModifiersState::empty()), Effect::Copy);
    assert_eq!(
        view.copy_text().as_deref(),
        Some("api-10\napi-2\napi-1\ncache-0\nbatch-7")
    );
    assert_eq!(view.copy_summary(), "Copied the NAME column");
    assert_eq!(press(&mut view, "Y", ModifiersState::SHIFT), Effect::Copy);
    assert_eq!(
        view.copy_text().as_deref(),
        Some("api-10    1/1    Running           0         3d4h")
    );
    assert_eq!(view.copy_summary(), "Copied 1 row");
    // The Copy button is the whole table, whatever piece a key asked for last.
    assert_eq!(press(&mut view, "y", ModifiersState::empty()), Effect::Copy);
    let copy = view.layout.copy;
    view.pointer = (copy.x + 2.0, copy.y + 2.0);
    view.event(&mouse(ElementState::Pressed), ModifiersState::empty(), 1.0);
    assert_eq!(
        view.event(&mouse(ElementState::Released), ModifiersState::empty(), 1.0),
        Effect::Copy
    );
    assert_eq!(
        view.copy_text().unwrap(),
        view.table().unwrap().source().join("\n")
    );
    // The next key forgets the piece: Ctrl+C is the whole table again.
    tap(&mut view, NamedKey::ArrowDown);
    assert_eq!(
        view.key(&Key::Character("c".into()), ModifiersState::CONTROL, true),
        Effect::Copy
    );
    assert_eq!(
        view.copy_text().unwrap(),
        view.table().unwrap().source().join("\n")
    );
}

#[test]
fn table_view_without_a_header_offers_rows_but_no_columns() {
    let mut view = view();
    for key in ["y", "c", "i", "s"] {
        assert_eq!(
            press(&mut view, key, ModifiersState::empty()),
            Effect::Consumed,
            "{key}"
        );
        assert!(view.notice.as_deref().unwrap().contains("no header"));
    }
    // Rows are exact text and need no columns.
    assert_eq!(press(&mut view, "Y", ModifiersState::SHIFT), Effect::Copy);
    assert_eq!(
        view.copy_text().as_deref(),
        Some("row00     value-00       detail-00")
    );
    assert!(view.explorer.as_ref().unwrap().sort().is_none());
}

#[test]
fn table_view_insert_is_one_line_of_cells_and_never_a_newline() {
    let mut view = pods_view();
    assert_eq!(
        press(&mut view, "i", ModifiersState::empty()),
        Effect::Insert
    );
    assert_eq!(view.insert_text().as_deref(), Some("api-10"));
    // Space marks the row and moves down; marked cells go in one line.
    tap(&mut view, NamedKey::Space);
    tap(&mut view, NamedKey::Space);
    assert_eq!(view.explorer.as_ref().unwrap().marked_count(), 2);
    assert_eq!(press(&mut view, "I", ModifiersState::SHIFT), Effect::Insert);
    let text = view.insert_text().unwrap();
    assert_eq!(text, "api-10 api-2");
    assert!(!text.contains(['\n', '\r']));
    // Enter inserts nothing. It only asks for the Quick Actions list, whose
    // review the user still has to accept.
    assert_eq!(tap(&mut view, NamedKey::Enter), Effect::RowActions);
}

#[test]
fn table_view_filter_typing_owns_keys_and_accepts_composed_text() {
    let mut view = pods_view();
    press(&mut view, "/", ModifiersState::empty());
    type_text(&mut view, "ab");
    // The back shortcuts and control chords do not leave while typing.
    for (key, mods) in [
        (Key::Named(NamedKey::Backspace), ModifiersState::empty()),
        (Key::Named(NamedKey::ArrowLeft), ModifiersState::ALT),
        (Key::Character("c".into()), ModifiersState::CONTROL),
    ] {
        assert_eq!(view.key(&key, mods, true), Effect::Consumed);
        assert!(view.is_open() && view.editing.is_some());
    }
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "a");
    // Composed text commits; control characters are dropped.
    assert_eq!(
        view.event(
            &WindowEvent::Ime(rio_window::event::Ime::Commit("b\u{fc}\n\u{7}".into())),
            ModifiersState::empty(),
            1.0
        ),
        Effect::Consumed
    );
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "ab\u{fc}");
    // A paste that would pass the limit is refused, not cut.
    view.event(
        &WindowEvent::Ime(rio_window::event::Ime::Commit("x".repeat(400))),
        ModifiersState::empty(),
        1.0,
    );
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "ab\u{fc}");
    view.key(&Key::Character("u".into()), ModifiersState::CONTROL, true);
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "");
    // Outside typing, composed text still never reaches the shell.
    tap(&mut view, NamedKey::Enter);
    assert_eq!(
        view.event(
            &WindowEvent::Ime(rio_window::event::Ime::Commit("ignored".into())),
            ModifiersState::empty(),
            1.0
        ),
        Effect::Consumed
    );
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "");
}

#[test]
fn table_view_header_click_sorts_and_row_click_moves_the_cursor() {
    let mut view = pods_view();
    let l = view.layout;
    let starts = view.table().unwrap().column_starts().to_vec();
    let at = |column: usize, line: usize| {
        (
            l.body.x + (starts[column] as f32 + 1.0) * l.cell,
            l.body.y + line as f32 * l.line + 4.0,
        )
    };
    view.pointer = at(3, 0);
    view.event(&mouse(ElementState::Pressed), ModifiersState::empty(), 1.0);
    view.event(&mouse(ElementState::Released), ModifiersState::empty(), 1.0);
    assert_eq!(shown(&view), [1, 5, 4, 2, 3]);
    assert_eq!(view.explorer.as_ref().unwrap().cursor_column(), 3);
    // A row line: the third shown row, in the NAME column.
    view.pointer = at(0, 3);
    view.event(&mouse(ElementState::Pressed), ModifiersState::empty(), 1.0);
    view.event(&mouse(ElementState::Released), ModifiersState::empty(), 1.0);
    let explorer = view.explorer.as_ref().unwrap();
    assert_eq!((explorer.cursor(), explorer.cursor_column()), (2, 0));
    assert_eq!(view.focus, Focus::Table);
    // A click outside any line changes nothing.
    view.pointer = (l.body.x + 1.0, l.body.y + 9.0 * l.line);
    view.event(&mouse(ElementState::Pressed), ModifiersState::empty(), 1.0);
    assert_eq!(view.explorer.as_ref().unwrap().cursor(), 2);
}

#[test]
fn table_view_explorer_layout_keeps_the_status_line_inside_the_card() {
    let mut view = pods_view();
    for scale in [1.0, 1.25, 2.0, 3.0] {
        for (w, h) in [
            (0.0, 0.0),
            (1.0, 1.0),
            (100.0, 80.0),
            (240.0, 120.0),
            (320.0, 180.0),
            (800.0, 600.0),
            (7680.0, 4320.0),
        ] {
            view.fit(w / scale, h / scale, 14.0, 9.0);
            let l = view.layout;
            for r in [
                l.body, l.track, l.status, l.back, l.copy, l.format, l.actions,
            ] {
                assert!(r.w >= 0.0 && r.h >= 0.0);
                assert!(r.x + r.w <= w / scale + 0.01, "{r:?}");
                assert!(r.y + r.h <= h / scale + 0.01, "{r:?}");
            }
            if l.status.h > 0.0 {
                assert!(l.status.y >= l.track.y + l.track.h);
                // The key hint, drawn only on a card this tall, starts 27px
                // above the card's bottom edge.
                if l.card.h >= 140.0 {
                    assert!(l.status.y + l.status.h <= l.card.y + l.card.h - 27.0 + 0.01);
                }
            }
            // Navigation at every size keeps the cursor row addressable.
            tap(&mut view, NamedKey::End);
            tap(&mut view, NamedKey::Home);
            assert_eq!(view.explorer.as_ref().unwrap().cursor(), 0);
        }
    }
}

#[test]
fn table_view_explorer_draws_its_state_and_is_deterministic() {
    let theme = UiTheme::resolve(ui_theme::CARD, ui_theme::TEXT, ui_theme::MUTED_TEXT);
    let render = |view: &TableView| {
        let mut canvas = Canvas::new();
        view.draw(&mut canvas, theme);
        canvas.pixels(900, 400)
    };
    let mut view = pods_view();
    let plain = render(&view);
    assert_eq!(plain, render(&view));
    // Each piece of state is visible: sort arrow and order, filter, marks, cursor.
    for _ in 0..3 {
        tap(&mut view, NamedKey::ArrowRight);
    }
    let moved = render(&view);
    assert_ne!(plain, moved, "the cell cursor must be visible");
    press(&mut view, "s", ModifiersState::empty());
    let sorted = render(&view);
    assert_ne!(moved, sorted);
    tap(&mut view, NamedKey::Space);
    let marked = render(&view);
    assert_ne!(sorted, marked, "a marked row must be visible");
    press(&mut view, "/", ModifiersState::empty());
    type_text(&mut view, "run");
    let filtering = render(&view);
    assert_ne!(marked, filtering);
    if let Some(path) = std::env::var_os("AUTOMEXIA_EXPLORER_TABLE_PREVIEW") {
        // One image per state, beside the requested path.
        for (name, pixels) in [
            ("plain", &plain),
            ("sorted", &sorted),
            ("marked", &marked),
            ("filtering", &filtering),
        ] {
            let mut file = std::path::PathBuf::from(&path);
            file.set_file_name(format!("explorer-{name}.png"));
            image_rs::RgbImage::from_fn(900, 400, |x, y| {
                let pixel = pixels[(y * 900 + x) as usize];
                image_rs::Rgb([(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])
            })
            .save(file)
            .expect("write explorer preview");
        }
    }
}

#[test]
fn table_view_enter_offers_the_quick_actions_for_the_row_under_the_cursor() {
    let mut view = pods_view();
    let first = view.row_context().expect("a header and a row");
    assert_eq!(first.header, ["NAME", "READY", "STATUS", "RESTARTS", "AGE"]);
    assert_eq!(first.cells[0], "api-10");
    assert_eq!(tap(&mut view, NamedKey::Enter), Effect::RowActions);
    assert!(
        view.is_open(),
        "the screen closes the viewer after copying the row"
    );

    // The row is the one under the cursor, whatever the view did to the order.
    tap(&mut view, NamedKey::ArrowDown);
    tap(&mut view, NamedKey::ArrowDown);
    assert_eq!(view.row_context().unwrap().cells[0], "api-1");
    press(&mut view, "/", ModifiersState::empty());
    type_text(&mut view, "cache");
    tap(&mut view, NamedKey::Enter);
    assert_eq!(view.row_context().unwrap().cells[0], "cache-0");
    assert_eq!(tap(&mut view, NamedKey::Enter), Effect::RowActions);

    // Back and Copy keep Enter for themselves.
    tap(&mut view, NamedKey::Tab);
    assert_eq!(tap(&mut view, NamedKey::Enter), Effect::Close);
}

#[test]
fn table_view_explains_why_enter_has_no_actions_to_offer() {
    // A filter that shows no row leaves nothing to act on.
    let mut view = pods_view();
    press(&mut view, "/", ModifiersState::empty());
    type_text(&mut view, "no row says this");
    tap(&mut view, NamedKey::Enter);
    assert!(view.row_context().is_none());
    assert_eq!(tap(&mut view, NamedKey::Enter), Effect::Consumed);
    assert_eq!(view.notice.as_deref(), Some("No row is shown."));

    // Without a header the column names would be guesses, so nothing applies.
    let mut headerless = self::view();
    assert!(headerless.row_context().is_none());
    assert_eq!(tap(&mut headerless, NamedKey::Enter), Effect::Consumed);
    assert_eq!(
        headerless.notice.as_deref(),
        Some("This table has no header, so no Quick Action can apply to its rows.")
    );
    assert_eq!(headerless.layout.actions.w, 0.0);
}

#[test]
fn table_view_row_actions_button_opens_the_list_by_pointer() {
    let mut view = pods_view();
    let actions = view.layout.actions;
    assert!(actions.w > 0.0, "a wide card shows the button");
    assert!(view.layout.back.x + view.layout.back.w <= actions.x);
    assert!(actions.x + actions.w <= view.layout.format.x);
    view.pointer = (actions.x + 2.0, actions.y + 2.0);
    assert_eq!(
        view.event(&mouse(ElementState::Pressed), ModifiersState::empty(), 1.0),
        Effect::Consumed
    );
    assert_eq!(view.pressed, Some(Press::Actions));
    assert_eq!(
        view.event(&mouse(ElementState::Released), ModifiersState::empty(), 1.0),
        Effect::RowActions
    );

    // Releasing elsewhere cancels the press, and the cursor does not move.
    let before = view.row_context();
    view.pointer = (actions.x + 2.0, actions.y + 2.0);
    view.event(&mouse(ElementState::Pressed), ModifiersState::empty(), 1.0);
    view.pointer = (view.layout.body.x, view.layout.body.y + 1.0);
    assert_eq!(
        view.event(&mouse(ElementState::Released), ModifiersState::empty(), 1.0),
        Effect::Consumed
    );
    assert_eq!(view.pressed, None);
    assert_eq!(view.row_context(), before);
}

#[test]
fn table_view_row_actions_button_needs_room_and_a_header() {
    let mut view = pods_view();
    for scale in [1.0, 1.25, 2.0, 3.0] {
        for (w, h) in [
            (0.0, 0.0),
            (240.0, 120.0),
            (519.0, 300.0),
            (700.0, 400.0),
            (800.0, 600.0),
            (7680.0, 4320.0),
        ] {
            view.fit(w / scale, h / scale, 14.0, 9.0);
            let l = view.layout;
            if l.card.w < ACTIONS_MIN_CARD_WIDTH {
                assert_eq!(l.actions.w, 0.0, "{w}x{h}@{scale}");
                continue;
            }
            assert!(l.actions.w > 0.0);
            assert!(l.back.x + l.back.w <= l.actions.x);
            assert!(l.actions.x + l.actions.w <= l.format.x);
            // Room is left for the title beside Back.
            assert!(l.actions.x - (l.back.x + l.back.w) >= 120.0, "{l:?}");
        }
    }
    // A table that cannot be formatted gives Copy's neighbour to the button.
    let mut view = headed_view();
    view.formats = vec![ExportFormat::Plain];
    view.fit(900.0, 400.0, 14.0, 9.0);
    let l = view.layout;
    assert!(l.actions.w > 0.0);
    assert!(l.actions.x + l.actions.w <= l.copy.x);
}

#[test]
fn table_view_tells_screen_reader_and_keyboard_users_about_row_actions() {
    let view = pods_view();
    assert!(view.hint().contains("Enter: actions"));
    assert!(view
        .accessibility_summary()
        .contains("Enter lists the Quick Actions for the row."));
    let headerless = self::view();
    assert!(!headerless.hint().contains("Enter: actions"));
    assert!(!headerless.accessibility_summary().contains("Quick Actions"));
}

fn long_view(rows: usize) -> (TableView, Vec<String>) {
    let source: Vec<String> =
        std::iter::once(format!("{:<8}{:<8}{}", "USER", "PID", "COMMAND"))
            .chain((1..rows).map(|row| format!("{:<8}{:<8}job-{row}", "svc", row)))
            .collect();
    let table = Table::detect_within(
        source.clone(),
        cell_width,
        automexia_ui_model::tables::TableLimits::VIEWER,
    )
    .unwrap();
    let mut view = TableView::default();
    view.open(7, Ok(table));
    view.fit(900.0, 400.0, 14.0, 9.0);
    (view, source)
}

#[test]
fn table_view_scrolls_to_the_last_row_of_a_table_longer_than_inline_presentation() {
    use automexia_ui_model::tables::{MAX_TABLE_ROWS, MAX_VIEWER_TABLE_ROWS};
    for rows in [MAX_TABLE_ROWS + 50, 1000, MAX_VIEWER_TABLE_ROWS] {
        let (mut view, source) = long_view(rows);
        assert!(view.can_format());
        tap(&mut view, NamedKey::End);
        let explorer = view.explorer.as_ref().unwrap();
        assert_eq!(explorer.cursor(), rows - 2, "{rows} rows");
        assert_eq!(explorer.cursor_row(), Some(rows - 1));
        // The view follows the cursor all the way down, not to row 256.
        let (top, body) = (view.viewport.row(), view.body_rows());
        assert!(
            (top..top + body).contains(&(rows - 2)),
            "{rows}: {top} {body}"
        );
        // The cell under the cursor is the last printed row's, as printed.
        assert_eq!(view.copy_text().unwrap(), source.join("\n"));
        tap(&mut view, NamedKey::Home);
        assert_eq!(
            (
                view.explorer.as_ref().unwrap().cursor(),
                view.viewport.row()
            ),
            (0, 0)
        );
        // Sorting a long table keeps every row and the last-row reach.
        press(&mut view, "s", ModifiersState::empty());
        press(&mut view, "s", ModifiersState::empty());
        assert_eq!(shown(&view).len(), rows - 1);
        tap(&mut view, NamedKey::End);
        assert_eq!(view.explorer.as_ref().unwrap().cursor(), rows - 2);
    }
}

#[test]
fn table_view_names_the_limits_it_enforces_when_a_capture_is_too_long() {
    use automexia_ui_model::tables::{MAX_VIEWER_TABLE_BYTES, MAX_VIEWER_TABLE_ROWS};
    assert_eq!(MAX_VIEWER_TABLE_ROWS, 4096);
    assert_eq!(MAX_VIEWER_TABLE_BYTES, 1024 * 1024);
    assert!(CAPACITY_MESSAGE.contains("4,096 rows"));
    assert!(CAPACITY_MESSAGE.contains("1 MiB"));
    let mut view = TableView::default();
    view.open(7, Err(TableError::Capacity));
    view.fit(900.0, 400.0, 14.0, 9.0);
    assert!(view.explorer.is_none());
    assert!(view.copy_text().is_none());
}
