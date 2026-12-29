//! A kitty image sent without `i=` or `I=` can never be referred to again, so
//! it is freed once no placement shows it. Named images stay stored.

use super::*;
use crate::event::VoidListener;
use crate::performer::handler::Processor;

fn terminal() -> (Crosswords<VoidListener>, Processor) {
    let mut term = Crosswords::new(
        CrosswordsSize::new(20, 5),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    term.graphics.cell_width = 10.0;
    term.graphics.cell_height = 20.0;
    (term, Processor::default())
}

/// One opaque RGBA pixel, so every stored image weighs four bytes.
fn send(term: &mut Crosswords<VoidListener>, parser: &mut Processor, keys: &str) {
    let command = format!("\x1b_G{keys},q=2,f=32,s=1,v=1;/////w==\x1b\\");
    parser.advance(term, command.as_bytes());
}

fn stored(term: &Crosswords<VoidListener>) -> (usize, usize) {
    (term.graphics.kitty_images.len(), term.graphics.total_bytes)
}

fn scroll_everything_away(term: &mut Crosswords<VoidListener>, parser: &mut Processor) {
    for _ in 0..40 {
        parser.advance(term, b"x\r\n");
    }
}

#[test]
fn anonymous_images_are_freed_when_they_scroll_out_of_history() {
    let (mut term, mut parser) = terminal();
    for _ in 0..50 {
        send(&mut term, &mut parser, "a=T");
        parser.advance(&mut term, b"\r\nx\r\n");
    }
    assert!(stored(&term).0 < 10, "only images still in history remain");

    scroll_everything_away(&mut term, &mut parser);

    assert_eq!(stored(&term), (0, 0));
}

#[test]
fn named_images_survive_their_placements() {
    let (mut term, mut parser) = terminal();
    send(&mut term, &mut parser, "a=T,i=7");
    send(&mut term, &mut parser, "a=T,I=9");

    scroll_everything_away(&mut term, &mut parser);

    assert!(term.graphics.kitty_placements.is_empty());
    assert_eq!(stored(&term), (2, 8));
}

#[test]
fn an_anonymous_image_still_in_history_is_kept() {
    let (mut term, mut parser) = terminal();
    send(&mut term, &mut parser, "a=T");
    parser.advance(&mut term, b"\r\n\r\n\r\n\r\n\r\n\r\n");
    assert!(term.grid.history_size() > 0);

    assert_eq!(stored(&term), (1, 4));
}

#[test]
fn erasing_the_history_frees_the_anonymous_images_in_it() {
    let (mut term, mut parser) = terminal();
    send(&mut term, &mut parser, "a=T");
    parser.advance(&mut term, b"\r\n\r\n\r\n\r\n\r\n\r\n\r\n");
    assert_eq!(stored(&term), (1, 4));

    parser.advance(&mut term, b"\x1b[3J");

    assert_eq!(stored(&term), (0, 0));
}

#[test]
fn deleting_placements_frees_anonymous_images_only() {
    let (mut term, mut parser) = terminal();
    send(&mut term, &mut parser, "a=T");
    send(&mut term, &mut parser, "a=T,i=7");

    parser.advance(&mut term, b"\x1b_Ga=d,d=a,q=2\x1b\\");

    assert!(term.graphics.kitty_placements.is_empty());
    assert_eq!(stored(&term), (1, 4));
    assert!(term.graphics.kitty_images.contains_key(&7));
}

#[test]
fn a_transmit_only_anonymous_image_is_freed_with_the_next_expiry() {
    let (mut term, mut parser) = terminal();
    send(&mut term, &mut parser, "a=t");
    send(&mut term, &mut parser, "a=T,i=7");

    parser.advance(&mut term, b"\x1b_Ga=d,d=i,i=7,q=2\x1b\\");

    assert_eq!(stored(&term), (1, 4), "only the named image stays");
    assert!(term.graphics.kitty_images.contains_key(&7));
}

#[test]
fn a_named_image_is_never_marked_anonymous() {
    let (mut term, mut parser) = terminal();
    send(&mut term, &mut parser, "a=T");
    send(&mut term, &mut parser, "a=T,i=7");

    let anonymous = term
        .graphics
        .kitty_images
        .values()
        .filter(|image| image.anonymous)
        .count();
    assert_eq!(anonymous, 1);
    assert!(!term.graphics.kitty_images[&7].anonymous);
}

#[test]
fn a_chunked_anonymous_image_is_freed_too() {
    let (mut term, mut parser) = terminal();
    parser.advance(&mut term, b"\x1b_Ga=T,q=2,f=32,s=1,v=1,m=1;////\x1b\\");
    parser.advance(&mut term, b"\x1b_Gm=0;/w==\x1b\\");
    assert_eq!(stored(&term), (1, 4));

    scroll_everything_away(&mut term, &mut parser);

    assert_eq!(stored(&term), (0, 0));
}

#[test]
fn an_anonymous_image_on_the_primary_screen_survives_the_alternate_one() {
    let (mut term, mut parser) = terminal();
    send(&mut term, &mut parser, "a=T");
    parser.advance(&mut term, b"\x1b[?1049h\x1b_Ga=d,d=a,q=2\x1b\\\x1b[?1049l");

    assert_eq!(stored(&term), (1, 4));
    assert_eq!(term.graphics.kitty_placements.len(), 1);
}
