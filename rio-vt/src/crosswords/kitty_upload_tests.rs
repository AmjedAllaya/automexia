//! Kitty Unicode placeholders: the pixels must reach the renderer.
//!
//! `a=t` stores an image without sending it to the GPU, because the upload is
//! deferred to the first placement. A direct placement (`a=p`) did that, and so
//! did the combined `a=T,U=1`, but the plain `a=t` + `a=p,U=1` sequence, which
//! image plugins for Neovim and file managers emit, registered the placement and
//! never uploaded anything: the placeholder cells reserved their space and drew
//! nothing.
//!
//! The terminal keeps one record of which pixels each frontend texture holds
//! (`Graphics::kitty_texture_contents`), shared by both screens, so a re-place
//! does not resend the image, a retransmit of a placed image does, and an image
//! the other screen overwrote or freed is sent again when its screen returns.
//!
//! Rio fixed the same defects upstream (96698f8).

use super::*;
use crate::event::{EventListener, RioEvent};
use crate::performer::handler::Processor;
use std::sync::{Arc, Mutex};

/// What reached the renderer, in order.
#[derive(Debug, Clone, PartialEq)]
enum Sent {
    /// Pixels queued for `image_id`, as `width x height`.
    Upload(u32, usize, usize),
    /// Texture key freed.
    Remove(u64),
}

#[derive(Clone, Default)]
struct Renderer(Arc<Mutex<Vec<Sent>>>);

impl Renderer {
    fn take(&self) -> Vec<Sent> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

impl EventListener for Renderer {
    fn send_event(&self, event: RioEvent, _: crate::event::WindowId) {
        if let RioEvent::UpdateGraphics { queues, .. } = event {
            let mut log = self.0.lock().unwrap();
            for key in queues.remove_queue {
                log.push(Sent::Remove(key));
            }
            for (id, data) in queues.pending_images {
                log.push(Sent::Upload(id, data.width, data.height));
            }
        }
    }
}

fn terminal() -> (Crosswords<Renderer>, Processor, Renderer) {
    let renderer = Renderer::default();
    let mut term = Crosswords::new(
        CrosswordsSize::new(20, 6),
        CursorShape::Block,
        renderer.clone(),
        crate::event::WindowId::from(0),
        0,
        128,
    );
    term.graphics.cell_width = 10.0;
    term.graphics.cell_height = 20.0;
    (term, Processor::default(), renderer)
}

/// Base64 of `side * side * 4` zero bytes: an RGBA image of that size.
fn payload(side: usize) -> String {
    let bytes = side * side * 4;
    let digits = (bytes * 4).div_ceil(3);
    let mut out = "A".repeat(digits);
    out.push_str(&"=".repeat(digits.next_multiple_of(4) - digits));
    out
}

/// `a=t`: store an RGBA image without displaying it.
fn transmit(id: u32, side: usize) -> Vec<u8> {
    format!(
        "\x1b_Ga=t,q=2,f=32,s={side},v={side},i={id};{}\x1b\\",
        payload(side)
    )
    .into_bytes()
}

/// `a=p,U=1`: a virtual placement for the placeholder cells.
fn place_virtual(id: u32, placement: u32) -> Vec<u8> {
    format!("\x1b_Ga=p,q=2,U=1,i={id},p={placement},c=4,r=2\x1b\\").into_bytes()
}

#[test]
fn a_transmit_then_a_unicode_placement_sends_the_pixels_once() {
    let (mut term, mut parser, renderer) = terminal();

    parser.advance(&mut term, &transmit(7, 1));
    assert_eq!(renderer.take(), vec![], "a=t waits for a placement");

    parser.advance(&mut term, &place_virtual(7, 11));
    assert_eq!(renderer.take(), vec![Sent::Upload(7, 1, 1)]);
    assert!(term.graphics.is_kitty_uploaded(7));

    // Clients re-place on every relayout; the texture already has the pixels.
    parser.advance(&mut term, &place_virtual(7, 11));
    parser.advance(&mut term, &place_virtual(7, 12));
    assert_eq!(renderer.take(), vec![]);
}

#[test]
fn a_placement_of_a_missing_image_sends_nothing() {
    let (mut term, mut parser, renderer) = terminal();
    parser.advance(&mut term, &place_virtual(9, 1));
    assert_eq!(renderer.take(), vec![]);
    assert!(term.graphics.kitty_virtual_placements.is_empty());
    assert!(!term.graphics.is_kitty_uploaded(9));
}

#[test]
fn placeholder_cells_without_an_underline_colour_find_the_numbered_placement() {
    use crate::ansi::kitty_virtual::{resolve_virtual_placement, IncompletePlacement};
    use crate::config::colors::AnsiColor;

    let (mut term, mut parser, _renderer) = terminal();
    parser.advance(&mut term, &transmit(7, 1));
    parser.advance(&mut term, &place_virtual(7, 11));

    // The cell as Neovim writes it: image id in the foreground, no SGR 58.
    let run = IncompletePlacement::from_cell(AnsiColor::Indexed(7), None, &[]).complete();
    assert_eq!((run.image_id, run.placement_id), (7, 0));
    let found = resolve_virtual_placement(
        &term.graphics.kitty_virtual_placements,
        run.image_id,
        run.placement_id,
    );
    assert_eq!(found.map(|vp| vp.placement_id), Some(11));
}

#[test]
fn transmit_and_display_with_placeholders_sends_the_pixels_once() {
    let (mut term, mut parser, renderer) = terminal();
    let apc = format!(
        "\x1b_Ga=T,q=2,U=1,f=32,s=2,v=2,i=5,p=1,c=4,r=2;{}\x1b\\",
        payload(2)
    );
    parser.advance(&mut term, apc.as_bytes());
    assert_eq!(renderer.take(), vec![Sent::Upload(5, 2, 2)]);
    assert!(term.graphics.kitty_virtual_placements.contains_key(&(5, 1)));

    parser.advance(&mut term, &place_virtual(5, 2));
    assert_eq!(renderer.take(), vec![]);
}

#[test]
fn a_direct_and_a_virtual_placement_share_one_upload() {
    let (mut term, mut parser, renderer) = terminal();
    parser.advance(&mut term, &transmit(3, 1));
    parser.advance(&mut term, b"\x1b_Ga=p,q=2,i=3,p=1\x1b\\");
    assert_eq!(renderer.take(), vec![Sent::Upload(3, 1, 1)]);

    parser.advance(&mut term, &place_virtual(3, 2));
    parser.advance(&mut term, b"\x1b_Ga=p,q=2,i=3,p=3\x1b\\");
    assert_eq!(
        renderer.take(),
        vec![],
        "the texture already holds the pixels"
    );

    // And the other way round: a virtual placement first, then a direct one.
    parser.advance(&mut term, &transmit(4, 1));
    parser.advance(&mut term, &place_virtual(4, 1));
    assert_eq!(renderer.take(), vec![Sent::Upload(4, 1, 1)]);
    parser.advance(&mut term, b"\x1b_Ga=p,q=2,i=4,p=2\x1b\\");
    assert_eq!(renderer.take(), vec![]);
}

#[test]
fn retransmitting_a_placed_image_sends_the_new_pixels_once() {
    let (mut term, mut parser, renderer) = terminal();
    parser.advance(&mut term, &transmit(7, 1));
    parser.advance(&mut term, &place_virtual(7, 11));
    renderer.take();

    // The placeholder cells keep showing the image, so the update must not
    // wait for another placement.
    parser.advance(&mut term, &transmit(7, 2));
    assert_eq!(renderer.take(), vec![Sent::Upload(7, 2, 2)]);
    parser.advance(&mut term, &place_virtual(7, 11));
    assert_eq!(renderer.take(), vec![]);

    // An image nothing places waits for its placement.
    parser.advance(&mut term, &transmit(8, 1));
    parser.advance(&mut term, &transmit(8, 3));
    assert_eq!(renderer.take(), vec![]);
    parser.advance(&mut term, &place_virtual(8, 1));
    assert_eq!(renderer.take(), vec![Sent::Upload(8, 3, 3)]);
}

#[test]
fn deleting_the_placements_keeps_the_texture_valid() {
    let (mut term, mut parser, renderer) = terminal();
    parser.advance(&mut term, &transmit(7, 1));
    parser.advance(&mut term, &place_virtual(7, 11));
    renderer.take();

    // `d=i` without data drops the placements; the pixels stay stored and
    // uploaded, so placing again is free.
    parser.advance(&mut term, b"\x1b_Ga=d,q=2,d=i,i=7\x1b\\");
    assert!(term.graphics.kitty_virtual_placements.is_empty());
    parser.advance(&mut term, &place_virtual(7, 11));
    assert_eq!(renderer.take(), vec![]);
}

#[test]
fn deleting_image_data_frees_the_budget_the_texture_and_the_placements() {
    let (mut term, mut parser, renderer) = terminal();
    parser.advance(&mut term, &transmit(7, 2));
    parser.advance(&mut term, &place_virtual(7, 11));
    renderer.take();
    assert_eq!(term.graphics.total_bytes, 16);

    // `d=I`: the image and its data. Before the fix the byte budget kept
    // counting images that were gone, so a client that cycles through frames
    // eventually had live images evicted.
    parser.advance(&mut term, b"\x1b_Ga=d,q=2,d=I,i=7\x1b\\");
    assert_eq!(term.graphics.total_bytes, 0);
    assert!(term.graphics.kitty_images.is_empty());
    assert!(term.graphics.kitty_virtual_placements.is_empty());
    assert!(term.graphics.kitty_texture_contents.is_empty());
    assert_eq!(
        renderer.take(),
        vec![Sent::Remove(rio_graphics::kitty_image_key(7))]
    );

    // The same id sent again is a new image and is uploaded again.
    parser.advance(&mut term, &transmit(7, 1));
    parser.advance(&mut term, &place_virtual(7, 11));
    assert_eq!(renderer.take(), vec![Sent::Upload(7, 1, 1)]);
}

#[test]
fn delete_all_with_data_frees_every_image_budget_and_texture() {
    let (mut term, mut parser, renderer) = terminal();
    for id in 1..=3 {
        parser.advance(&mut term, &transmit(id, 1));
        parser.advance(&mut term, &place_virtual(id, 1));
    }
    renderer.take();
    assert_eq!(term.graphics.total_bytes, 12);

    parser.advance(&mut term, b"\x1b_Ga=d,q=2,d=A\x1b\\");
    assert_eq!(term.graphics.total_bytes, 0);
    assert!(term.graphics.kitty_texture_contents.is_empty());
    let mut removed = renderer.take();
    removed.sort_by_key(|sent| format!("{sent:?}"));
    assert_eq!(
        removed,
        (1..=3)
            .map(|id| Sent::Remove(rio_graphics::kitty_image_key(id)))
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_full_reset_frees_the_kitty_textures() {
    let (mut term, mut parser, renderer) = terminal();
    parser.advance(&mut term, &transmit(7, 1));
    parser.advance(&mut term, &place_virtual(7, 11));
    renderer.take();

    parser.advance(&mut term, b"\x1bc");
    assert!(term.graphics.kitty_texture_contents.is_empty());
    assert_eq!(
        renderer.take(),
        vec![Sent::Remove(rio_graphics::kitty_image_key(7))]
    );
}

#[test]
fn the_alternate_screen_does_not_leave_the_main_screen_with_its_pixels() {
    let (mut term, mut parser, renderer) = terminal();

    // Main screen: image 1, drawn with placeholders.
    parser.advance(&mut term, &transmit(1, 1));
    parser.advance(&mut term, &place_virtual(1, 1));
    assert_eq!(renderer.take(), vec![Sent::Upload(1, 1, 1)]);

    // Alternate screen: its own image 1. Stores are per screen, the texture is
    // not, so this overwrites the main screen's pixels.
    parser.advance(&mut term, b"\x1b[?1049h");
    assert_eq!(
        renderer.take(),
        vec![],
        "nothing is placed on the new screen"
    );
    parser.advance(&mut term, &transmit(1, 2));
    parser.advance(&mut term, &place_virtual(1, 1));
    assert_eq!(renderer.take(), vec![Sent::Upload(1, 2, 2)]);

    // Back on the main screen its image must be sent again; before, it kept
    // drawing the alternate screen's pixels.
    parser.advance(&mut term, b"\x1b[?1049l");
    assert_eq!(renderer.take(), vec![Sent::Upload(1, 1, 1)]);
    assert!(term.graphics.is_kitty_uploaded(1));

    // A second round trip with nothing changed sends the alternate image once
    // more and the main one once more, no more.
    parser.advance(&mut term, b"\x1b[?1049h");
    assert_eq!(renderer.take(), vec![Sent::Upload(1, 2, 2)]);
    parser.advance(&mut term, b"\x1b[?1049l");
    assert_eq!(renderer.take(), vec![Sent::Upload(1, 1, 1)]);
}

#[test]
fn an_image_that_only_one_screen_uses_is_not_resent_on_a_screen_switch() {
    let (mut term, mut parser, renderer) = terminal();
    parser.advance(&mut term, &transmit(1, 1));
    parser.advance(&mut term, &place_virtual(1, 1));
    renderer.take();

    parser.advance(&mut term, b"\x1b[?1049h");
    parser.advance(&mut term, b"\x1b[?1049l");
    assert_eq!(renderer.take(), vec![]);
}

#[test]
fn the_texture_generation_never_repeats_for_an_id() {
    let mut graphics = Graphics::default();
    let image = |id: u32| GraphicData {
        id: rio_graphics::GraphicId::new(id as u64),
        width: 1,
        height: 1,
        pixels: vec![0; 4],
        color_type: rio_graphics::ColorType::Rgba,
        is_opaque: true,
        display_width: None,
        display_height: None,
        resize: None,
        transmit_time: crate::time::Instant::now(),
    };

    // A clock that returns an old instant (or the same one twice, as a coarse
    // clock does) must not give two stores of one id the same generation, or
    // the renderer would treat the new pixels as already uploaded.
    let future = crate::time::Instant::now() + crate::time::Duration::from_secs(3600);
    graphics.kitty_texture_contents.insert(1, future);
    graphics.store_kitty_image(1, None, image(1));
    let first = graphics.kitty_images[&1].transmission_time;
    assert!(first > future);
    assert!(!graphics.is_kitty_uploaded(1));

    graphics.store_kitty_image(1, None, image(1));
    assert!(graphics.kitty_images[&1].transmission_time > first);
}

#[test]
fn the_virtual_placement_table_is_bounded() {
    use crate::ansi::graphics::MAX_VIRTUAL_PLACEMENTS;

    let (mut term, mut parser, renderer) = terminal();
    parser.advance(&mut term, &transmit(7, 1));
    for placement in 1..=(MAX_VIRTUAL_PLACEMENTS as u32 + 50) {
        parser.advance(&mut term, &place_virtual(7, placement));
    }
    renderer.take();
    assert_eq!(
        term.graphics.kitty_virtual_placements.len(),
        MAX_VIRTUAL_PLACEMENTS
    );

    // A placement already in the table can still be replaced, and a deleted
    // one makes room for a new one.
    parser.advance(&mut term, &place_virtual(7, 1));
    assert_eq!(
        term.graphics.kitty_virtual_placements.len(),
        MAX_VIRTUAL_PLACEMENTS
    );
    parser.advance(&mut term, b"\x1b_Ga=d,q=2,d=i,i=7,p=1\x1b\\");
    assert_eq!(
        term.graphics.kitty_virtual_placements.len(),
        MAX_VIRTUAL_PLACEMENTS - 1
    );
    let fresh = MAX_VIRTUAL_PLACEMENTS as u32 + 1000;
    parser.advance(&mut term, &place_virtual(7, fresh));
    assert!(term
        .graphics
        .kitty_virtual_placements
        .contains_key(&(7, fresh)));
    assert_eq!(
        term.graphics.kitty_virtual_placements.len(),
        MAX_VIRTUAL_PLACEMENTS
    );
}
