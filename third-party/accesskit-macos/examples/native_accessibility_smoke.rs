// Copyright 2026 Automexia contributors. Licensed under MIT OR Apache-2.0.
// Real AppKit objects and AX selectors on the process main thread. This is an
// API fixture, not a VoiceOver, OS IME, or physical-display certification.

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Native macOS accessibility smoke requires macOS");
    std::process::exit(2);
}

#[cfg(target_os = "macos")]
fn main() {
    native::run();
}

#[cfg(target_os = "macos")]
mod native {
    use accesskit::{
        Action, ActionHandler, ActionRequest, ActivationHandler, Color, Node, NodeId,
        Rect, Role, TextAlign, TextDecoration, TextDecorationStyle, TreeId, TreeInfo,
        TreeUpdate,
    };
    use accesskit_macos::SubclassingAdapter;
    use objc2::{
        MainThreadOnly, msg_send,
        rc::{Retained, autoreleasepool},
        runtime::Sel,
        sel,
    };
    use objc2_app_kit::{
        NSAccessibilityBackgroundColorTextAttribute, NSAccessibilityFontFamilyKey,
        NSAccessibilityFontSizeKey, NSAccessibilityFontTextAttribute,
        NSAccessibilityForegroundColorTextAttribute,
        NSAccessibilityLanguageTextAttribute, NSAccessibilityTextAlignmentAttribute,
        NSAccessibilityTextFieldRole, NSAccessibilityUnderlineColorTextAttribute,
        NSAccessibilityUnderlineTextAttribute, NSApplication, NSBackingStoreType, NSView,
        NSWindow, NSWindowStyleMask,
    };
    use objc2_foundation::{
        MainThreadMarker, NSArray, NSAttributedString, NSDictionary, NSNumber, NSObject,
        NSPoint, NSRange, NSRect, NSSize, NSString,
    };
    use std::{cell::RefCell, ptr, rc::Rc};

    const TEXT: &str = "中文 e\u{301} مرحبا שלום 👩\u{200d}💻";

    fn tree(writable: bool) -> TreeUpdate {
        let mut input = Node::new(Role::TextInput);
        input.set_label("Unicode input");
        input.set_value(TEXT);
        input.set_bounds(Rect::new(10.0, 10.0, 400.0, 50.0));
        input.set_children(vec![NodeId(2)]);
        input.add_action(Action::Focus);
        if writable {
            input.add_action(Action::SetValue);
        } else {
            input.set_read_only();
        }
        let mut text = Node::new(Role::TextRun);
        text.set_value(TEXT);
        text.set_character_lengths(vec![
            3, 3, 1, 3, 1, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 1, 11,
        ]);
        // Every style the adapter maps to an attributed-string attribute.
        text.set_font_family("Menlo");
        text.set_font_size(13.0);
        text.set_font_weight(700.0);
        text.set_italic();
        text.set_foreground_color(Color {
            red: 200,
            green: 10,
            blue: 20,
            alpha: 255,
        });
        text.set_background_color(Color {
            red: 250,
            green: 250,
            blue: 240,
            alpha: 255,
        });
        text.set_underline(TextDecoration {
            style: TextDecorationStyle::Solid,
            color: Color {
                red: 0,
                green: 0,
                blue: 255,
                alpha: 255,
            },
        });
        text.set_language("en-US");
        text.set_text_align(TextAlign::Left);
        TreeUpdate {
            nodes: vec![(NodeId(1), input), (NodeId(2), text)],
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        }
    }

    struct Activate;
    impl ActivationHandler for Activate {
        fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
            Some(tree(false))
        }
    }

    struct Actions(Rc<RefCell<Vec<ActionRequest>>>);
    impl ActionHandler for Actions {
        fn do_action(&mut self, action: ActionRequest) {
            self.0.borrow_mut().push(action);
        }
    }

    // SAFETY (callers): `node` is a live PlatformNode, which declares
    // `isAccessibilitySelectorAllowed:` taking a selector and returning a BOOL.
    unsafe fn selector_allowed(node: &NSObject, selector: Sel) -> bool {
        unsafe { msg_send![node, isAccessibilitySelectorAllowed: selector] }
    }

    // SAFETY (callers): `node` is a live PlatformNode over the styled fixture.
    unsafe fn assert_styled_text(node: &NSObject, full: NSRange) {
        let styled: Option<Retained<NSAttributedString>> =
            unsafe { msg_send![node, accessibilityAttributedStringForRange: full] };
        let styled = styled.expect("styled text range returned no attributed string");
        assert_eq!(styled.string().to_string(), TEXT);
        let attributes =
            unsafe { styled.attributesAtIndex_effectiveRange(0, ptr::null_mut()) };
        // Foreground and background color, font, underline and its color,
        // language and alignment; the fixture sets no strikethrough.
        assert_eq!(
            attributes.len(),
            7,
            "unexpected attributed-string attributes"
        );
        for key in [
            unsafe { NSAccessibilityForegroundColorTextAttribute },
            unsafe { NSAccessibilityBackgroundColorTextAttribute },
            unsafe { NSAccessibilityUnderlineTextAttribute },
            unsafe { NSAccessibilityUnderlineColorTextAttribute },
            unsafe { NSAccessibilityTextAlignmentAttribute },
        ] {
            assert!(
                attributes.objectForKey(key).is_some(),
                "missing attribute {key}"
            );
        }
        let language = attributes
            .objectForKey(unsafe { NSAccessibilityLanguageTextAttribute })
            .expect("missing language attribute");
        let language = language
            .downcast_ref::<NSString>()
            .expect("language is a string");
        assert_eq!(language.to_string(), "en-US");
        let font = attributes
            .objectForKey(unsafe { NSAccessibilityFontTextAttribute })
            .expect("missing font attribute");
        let font = font
            .downcast_ref::<NSDictionary>()
            .expect("font is a dictionary");
        let family = font
            .objectForKey(unsafe { NSAccessibilityFontFamilyKey })
            .expect("missing font family");
        let family = family
            .downcast_ref::<NSString>()
            .expect("font family is a string");
        assert_eq!(family.to_string(), "Menlo");
        let size = font
            .objectForKey(unsafe { NSAccessibilityFontSizeKey })
            .expect("missing font size");
        let size = size
            .downcast_ref::<NSNumber>()
            .expect("font size is a number");
        assert_eq!(size.floatValue(), 13.0);
    }

    pub(super) fn run() {
        let mtm = MainThreadMarker::new().expect("smoke must run on the main thread");
        autoreleasepool(|_| {
            let _application = NSApplication::sharedApplication(mtm);
            let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(640.0, 480.0));
            // SAFETY: AppKit objects are created, queried and destroyed on the
            // real main thread. The window stays private and is never ordered front.
            let (window, view) = unsafe {
                let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mtm),
                    rect,
                    NSWindowStyleMask::Titled,
                    NSBackingStoreType::Buffered,
                    false,
                );
                window.setReleasedWhenClosed(false);
                (window, NSView::initWithFrame(NSView::alloc(mtm), rect))
            };
            window.setContentView(Some(&view));
            let actions = Rc::new(RefCell::new(Vec::new()));
            // SAFETY: this retained NSView remains alive until after its single
            // subclassing adapter is explicitly dropped below.
            let mut adapter = unsafe {
                SubclassingAdapter::new(
                    Retained::as_ptr(&view).cast_mut().cast(),
                    Activate,
                    Actions(Rc::clone(&actions)),
                )
            };
            // SAFETY: the adapter installs this AX selector on the live view.
            let children: Retained<NSArray<NSObject>> =
                unsafe { msg_send![&view, accessibilityChildren] };
            assert_eq!(children.len(), 1);
            // The immutable array was just checked to contain one node.
            let node = children.objectAtIndex(0);
            // SAFETY: the adapter produced this retained PlatformNode, which
            // declares these selectors with exactly these argument/return types.
            unsafe {
                let full = NSRange::new(0, TEXT.encode_utf16().count());
                let value: Retained<NSString> =
                    msg_send![&node, accessibilityStringForRange: full];
                assert_eq!(value.to_string(), TEXT);
                let invalid: Option<Retained<NSString>> = msg_send![&node,
                    accessibilityStringForRange: NSRange::new(1, usize::MAX)];
                assert!(invalid.is_none());
                let frame: NSRect = msg_send![&node, accessibilityFrame];
                assert!(frame.size.width.is_finite() && frame.size.width > 0.0);
                assert!(frame.size.height.is_finite() && frame.size.height > 0.0);
                let role: Retained<NSString> = msg_send![&node, accessibilityRole];
                assert_eq!(&*role, NSAccessibilityTextFieldRole);
                assert!(selector_allowed(&node, sel!(accessibilityValue)));
                assert!(
                    !selector_allowed(&node, sel!(setAccessibilityValue:)),
                    "read-only node advertised a writable value"
                );
                assert_styled_text(&node, full);
                let input = NSString::from_str("fixture");
                let _: () = msg_send![&node, setAccessibilityValue: &*input];
                assert!(
                    actions.borrow().is_empty(),
                    "read-only node accepted a value action"
                );
            }
            if let Some(events) = adapter.update_if_active(|| tree(true)) {
                events.raise();
            }
            // SAFETY: same owned PlatformNode and declared AX selectors.
            unsafe {
                assert!(
                    selector_allowed(&node, sel!(setAccessibilityValue:)),
                    "writable node did not advertise a writable value"
                );
                let oversized = NSString::from_str(&"x".repeat(8193));
                let _: () = msg_send![&node, setAccessibilityValue: &*oversized];
                assert!(
                    actions.borrow().is_empty(),
                    "oversized input reached the handler"
                );
                let value = NSString::from_str("reviewed fixture");
                let _: () = msg_send![&node, setAccessibilityValue: &*value];
                assert_eq!(actions.borrow().len(), 1);
                assert_eq!(actions.borrow()[0].action, Action::SetValue);
            }
            window.setContentView(None);
            // SAFETY: the node/view remain retained but the view is detached.
            // This directly exercises the previous native window().unwrap panic.
            unsafe {
                let frame: NSRect = msg_send![&node, accessibilityFrame];
                assert_eq!(frame, NSRect::ZERO);
                let hit: *mut NSObject = msg_send![&view,
                    accessibilityHitTest: NSPoint::new(1.0, 1.0)];
                assert!(hit.is_null());
            }
            drop(adapter);
            // Retained clients of a destroyed provider must become inert.
            // SAFETY: PlatformNode retains only a weak reference to its context.
            unsafe {
                let value: Option<Retained<NSString>> = msg_send![&node,
                    accessibilityStringForRange: NSRange::new(0, 1)];
                assert!(value.is_none());
            }
        });
        println!(
            "PASS: native macOS AX Unicode ranges, bounds, action limits, detached view and teardown"
        );
    }
}
