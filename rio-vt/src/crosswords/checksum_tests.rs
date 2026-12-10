//! DECRQCRA and XTCHECKSUM: the terminal answers only when its host opts in, and
//! then reports xterm's checksum of a rectangle of the screen.

use super::*;
use crate::ansi::checksum::ChecksumFlags;
use crate::performer::handler::Processor;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Default)]
struct Recorder {
    writes: Rc<RefCell<Vec<(usize, String)>>>,
}

impl Recorder {
    fn texts(&self) -> Vec<String> {
        self.writes
            .borrow()
            .iter()
            .map(|(_, text)| text.clone())
            .collect()
    }
}

impl EventListener for Recorder {
    fn send_event(&self, event: RioEvent, _id: WindowId) {
        if let RioEvent::PtyWrite(route, text) = event {
            self.writes.borrow_mut().push((route, text));
        }
    }
}

/// Positive, no attributes, no trimming, full code points: the convention the
/// esctest conformance suite expects (`checksumExtension` 23).
const ESCTEST: ChecksumFlags = ChecksumFlags::from_bits_truncate(23);

fn terminal(route: usize) -> (Crosswords<Recorder>, Processor, Recorder) {
    let recorder = Recorder::default();
    let term = Crosswords::new(
        CrosswordsSize::new(20, 6),
        CursorShape::Block,
        recorder.clone(),
        WindowId::from(0),
        route,
        16,
    );
    (term, Processor::default(), recorder)
}

fn enabled(flags: ChecksumFlags) -> (Crosswords<Recorder>, Processor, Recorder) {
    let (mut term, parser, recorder) = terminal(0);
    term.enable_checksum_reports(flags);
    (term, parser, recorder)
}

/// Ask for the checksum of a rectangle and return the reply.
fn ask(
    term: &mut Crosswords<Recorder>,
    parser: &mut Processor,
    recorder: &Recorder,
    rect: &str,
) -> String {
    let before = recorder.texts().len();
    parser.advance(term, format!("\x1b[{rect}*y").as_bytes());
    let texts = recorder.texts();
    assert_eq!(texts.len(), before + 1, "{rect}: {texts:?}");
    texts[before].clone()
}

#[test]
fn nothing_is_answered_until_the_host_opts_in() {
    let (mut term, mut parser, recorder) = terminal(0);
    parser.advance(&mut term, b"hello\x1b[1;1;1;1;1;5*y");
    assert!(recorder.texts().is_empty());

    // XTCHECKSUM cannot switch it on, and is ignored while it is off.
    parser.advance(&mut term, b"\x1b[23#y\x1b[1;1;1;1;1;5*y");
    assert!(recorder.texts().is_empty());
    assert_eq!(term.checksum_flags, ChecksumFlags::empty());
}

#[test]
fn a_single_cell_is_its_code_point_under_the_esctest_flags() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, "aλ".as_bytes());
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "7;0;1;1;1;1"),
        "\x1bP7!~0061\x1b\\"
    );
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "8;0;1;2;1;2"),
        "\x1bP8!~03BB\x1b\\"
    );
}

#[test]
fn a_rectangle_sums_its_cells_in_either_convention() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, b"hello");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;1;1;1;5"),
        "\x1bP1!~0214\x1b\\"
    );

    // The DEC default negates it.
    parser.advance(&mut term, b"\x1b[0#y");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "2;0;1;1;1;5"),
        "\x1bP2!~FDEC\x1b\\"
    );
}

#[test]
fn the_id_is_echoed_and_the_page_is_ignored() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, b"a");
    let reply = ask(&mut term, &mut parser, &recorder, "4242;9;1;1;1;1");
    assert_eq!(reply, "\x1bP4242!~0061\x1b\\");
    // With no id it is zero.
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "0;0;1;1;1;1"),
        "\x1bP0!~0061\x1b\\"
    );
}

#[test]
fn omitted_coordinates_cover_the_whole_screen() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, b"ab\x1b[6;20Hz");
    // Every cell counts as at least a space under no-trim, so the sum is the
    // 120 cells at 32 plus what replaced three of them.
    let blank = 32u32 * 120;
    let expected = blank - 3 * 32 + u32::from(b'a') + u32::from(b'b') + u32::from(b'z');
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1"),
        format!("\x1bP1!~{expected:04X}\x1b\\")
    );
}

#[test]
fn coordinates_are_clamped_to_the_screen() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, b"\x1b[6;20Hz");
    // The last cell, addressed with coordinates far off the screen.
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;6;20;999;999"),
        "\x1bP1!~007A\x1b\\"
    );
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;1;1;65535;65535"),
        ask(&mut term, &mut parser, &recorder, "1")
    );
}

#[test]
fn an_empty_rectangle_sums_to_zero() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, b"hello");
    // Top below bottom, and left beyond right.
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "3;0;4;1;2;5"),
        "\x1bP3!~0000\x1b\\"
    );
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "3;0;1;5;1;2"),
        "\x1bP3!~0000\x1b\\"
    );
}

#[test]
fn origin_mode_makes_the_rectangle_margin_relative() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, b"\x1b[3;1Hmarker");
    // Without origin mode row 1 is the top of the screen: a blank.
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;1;1;1;1"),
        "\x1bP1!~0020\x1b\\"
    );
    // With a margin starting on row 3 and origin mode, row 1 is that row.
    parser.advance(&mut term, b"\x1b[3;6r\x1b[?6h");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;1;1;1;1"),
        "\x1bP1!~006D\x1b\\"
    );
}

#[test]
fn never_written_cells_count_as_spaces_under_no_trim_and_are_skipped_by_dec() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;2;2;2;2"),
        "\x1bP1!~0020\x1b\\"
    );

    // DEC positive: the first cell of a rectangle counts if it is blank...
    parser.advance(&mut term, b"\x1b[1#y");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;2;2;2;2"),
        "\x1bP1!~0000\x1b\\"
    );
    // ...and an undrawn cell is only counted when asked for.
    parser.advance(&mut term, b"\x1b[9#y");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;2;2;2;2"),
        "\x1bP1!~0020\x1b\\"
    );
}

#[test]
fn a_cell_that_only_holds_a_background_is_blank_not_noise() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    // Erasing with a colour set leaves background-only cells, which keep colour
    // bits where the character would be.
    parser.advance(&mut term, b"\x1b[48;2;200;100;50m\x1b[2J\x1b[0m");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;3;3;3;3"),
        "\x1bP1!~0020\x1b\\"
    );
    parser.advance(&mut term, b"\x1b[44m\x1b[2J\x1b[0m");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;3;3;3;3"),
        "\x1bP1!~0020\x1b\\"
    );
}

#[test]
fn text_with_a_background_colour_keeps_its_character() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, b"\x1b[41mx\x1b[0m");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;1;1;1;1"),
        "\x1bP1!~0078\x1b\\"
    );
}

#[test]
fn video_attributes_are_added_unless_suppressed() {
    // Positive, attributes on, trimming on: XTCHECKSUM 1.
    let (mut term, mut parser, recorder) = enabled(ChecksumFlags::POSITIVE);
    parser.advance(&mut term, b"\x1b[1ma\x1b[0;7mb\x1b[0;4mc\x1b[0;8md\x1b[0m");
    let expect = |cell: u16, code: u16, bits: u16| {
        format!("\x1bP{cell}!~{:04X}\x1b\\", code + bits)
    };
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;1;1;1;1"),
        expect(1, 97, 0x80)
    );
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "2;0;1;2;1;2"),
        expect(2, 98, 0x20)
    );
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "3;0;1;3;1;3"),
        expect(3, 99, 0x10)
    );
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "4;0;1;4;1;4"),
        expect(4, 100, 0x08)
    );

    // Bit 1 suppresses them.
    parser.advance(&mut term, b"\x1b[3#y");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;1;1;1;1"),
        expect(1, 97, 0)
    );
}

#[test]
fn a_wide_character_and_its_spacer_depend_on_the_mode() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, "日".as_bytes());
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;1;1;1;1"),
        "\x1bP1!~65E5\x1b\\"
    );
    // Full mode skips the right half.
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "2;0;1;2;1;2"),
        "\x1bP2!~0000\x1b\\"
    );

    // The 8-bit DEC mode counts a code point outside 8 bits as ESC, and the
    // spacer as ESC too.
    parser.advance(&mut term, b"\x1b[1#y");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "3;0;1;1;1;1"),
        "\x1bP3!~001B\x1b\\"
    );
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "4;0;1;2;1;2"),
        "\x1bP4!~001B\x1b\\"
    );
}

#[test]
fn xtchecksum_selects_flags_and_a_full_reset_restores_the_default() {
    let (mut term, mut parser, _recorder) = enabled(ESCTEST);
    assert_eq!(term.checksum_flags, ESCTEST);
    parser.advance(&mut term, b"\x1b[1#y");
    assert_eq!(term.checksum_flags, ChecksumFlags::POSITIVE);
    // Bits beyond the five known ones are ignored.
    parser.advance(&mut term, b"\x1b[33#y");
    assert_eq!(term.checksum_flags, ChecksumFlags::POSITIVE);
    parser.advance(&mut term, b"\x1b[#y");
    assert_eq!(term.checksum_flags, ChecksumFlags::empty());

    parser.advance(&mut term, b"\x1b[1#y\x1bc");
    assert_eq!(term.checksum_flags, ESCTEST);
}

#[test]
fn the_reply_goes_to_the_route_that_asked() {
    let (mut term, mut parser, recorder) = terminal(5);
    term.enable_checksum_reports(ESCTEST);
    parser.advance(&mut term, b"a\x1b[1;0;1;1;1;1*y");
    assert_eq!(
        *recorder.writes.borrow(),
        vec![(5, "\x1bP1!~0061\x1b\\".to_string())]
    );
}

#[test]
fn hostile_requests_get_at_most_one_well_formed_reply_and_change_nothing() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, b"\x1b[2;3Hab");
    let before = (term.grid.cursor.pos, term.mode.bits());

    for request in [
        "1;1;1;1;65535;65535",
        "65535;65535;65535;65535;65535;65535",
        "1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18;19;20",
        ";;;;;",
        "99999999999999999999",
        // A sign is not a parameter byte: the parser drops the sequence.
        "-1;-1;-1;-1;-1;-1",
    ] {
        let seen = recorder.texts().len();
        parser.advance(&mut term, format!("\x1b[{request}*y").as_bytes());
        let texts = recorder.texts();
        assert!(texts.len() <= seen + 1, "{request}: {texts:?}");
        for reply in &texts[seen..] {
            assert!(
                reply.starts_with("\x1bP") && reply.ends_with("\x1b\\"),
                "{reply:?}"
            );
            let body = &reply[2..reply.len() - 2];
            let (id, sum) = body.split_once("!~").expect("a DECRQCRA reply");
            assert!(id.parse::<u16>().is_ok(), "{request}: {reply:?}");
            assert_eq!(sum.len(), 4, "{request}: {reply:?}");
            assert!(u16::from_str_radix(sum, 16).is_ok(), "{request}: {reply:?}");
        }
    }
    assert_eq!((term.grid.cursor.pos, term.mode.bits()), before);
}

#[test]
fn only_the_star_form_is_a_checksum_request() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    // No intermediate (DECTST), and other intermediates.
    parser.advance(
        &mut term,
        b"\x1b[1;1;1;1;1;1y\x1b[1;1;1;1;1;1$y\x1b[1;1;1;1;1;1\"y",
    );
    assert!(recorder.texts().is_empty());
}

#[test]
fn a_request_split_across_reads_is_answered_once() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, b"a\x1b[1;0;1;");
    parser.advance(&mut term, b"1;1;1*");
    assert!(recorder.texts().is_empty());
    parser.advance(&mut term, b"y");
    assert_eq!(recorder.texts(), vec!["\x1bP1!~0061\x1b\\"]);
}

#[test]
fn the_alternate_screen_is_checksummed_while_it_is_showing() {
    let (mut term, mut parser, recorder) = enabled(ESCTEST);
    parser.advance(&mut term, b"p\x1b[?1049h\x1b[Ha");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;1;1;1;1"),
        "\x1bP1!~0061\x1b\\"
    );
    parser.advance(&mut term, b"\x1b[?1049l");
    assert_eq!(
        ask(&mut term, &mut parser, &recorder, "1;0;1;1;1;1"),
        "\x1bP1!~0070\x1b\\"
    );
}
