use rio_window::keyboard::{KeyCode, PhysicalKey};

use super::*;

const ENTER: PhysicalKey = PhysicalKey::Code(KeyCode::Enter);

fn card(id: u64) -> WaitingCard {
    WaitingCard {
        provider: 0,
        card: DecisionCard::new(id, "An agent wants to run a command", "make test")
            .in_pane(7),
    }
}

fn waiting(cards: &[WaitingCard], now: Instant) -> DecisionCards {
    let mut state = DecisionCards::default();
    state.set_waiting(cards.to_vec(), now);
    state
}

fn click(state: &mut DecisionCards, choice: Choice, now: Instant) -> Chosen {
    state.press(Some(choice));
    state.release(Some(choice), now)
}

fn answer(card: u64, answer: DecisionAnswer) -> Chosen {
    Chosen::Answer {
        provider: 0,
        card,
        answer,
    }
}

fn frame(width: f32, height: f32) -> Frame {
    Frame {
        width,
        height,
        scale: 1.0,
        top: 40.0,
        advance: 8.0,
    }
}

fn centre(rect: Rect) -> (f32, f32) {
    (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

fn button(layout: &Layout, choice: Choice) -> Option<Rect> {
    layout
        .buttons
        .iter()
        .find(|(shown, _)| *shown == choice)
        .map(|(_, rect)| *rect)
}

#[test]
fn a_new_card_ignores_a_click_that_was_already_on_its_way() {
    let start = Instant::now();
    let mut state = waiting(&[card(1)], start);

    for choice in [Choice::Allow, Choice::Deny] {
        let early = start + ARMING - Duration::from_millis(1);
        assert_eq!(click(&mut state, choice, early), Chosen::Nothing);
    }
    assert_eq!(state.len(), 1);
    assert_eq!(
        click(&mut state, Choice::Allow, start + ARMING),
        answer(1, DecisionAnswer::Allow)
    );
}

#[test]
fn coming_back_to_the_window_arms_the_card_again() {
    let start = Instant::now();
    let mut state = waiting(&[card(1)], start);
    let back = start + Duration::from_secs(5);
    state.rearm(back);

    assert_eq!(click(&mut state, Choice::Deny, back), Chosen::Nothing);
    assert_eq!(
        click(&mut state, Choice::Deny, back + ARMING),
        answer(1, DecisionAnswer::Deny)
    );
}

#[test]
fn a_button_answers_only_on_release_over_the_card_it_was_pressed_on() {
    let start = Instant::now();
    let later = start + ARMING;
    let mut state = waiting(&[card(1)], start);

    state.press(Some(Choice::Allow));
    assert_eq!(state.release(Some(Choice::Deny), later), Chosen::Nothing);
    state.press(Some(Choice::Allow));
    assert_eq!(state.release(None, later), Chosen::Nothing);
    assert_eq!(state.release(Some(Choice::Allow), later), Chosen::Nothing);

    // Another card takes its place while the button is held.
    state.press(Some(Choice::Allow));
    state.set_waiting(vec![card(2)], later);
    assert_eq!(
        state.release(Some(Choice::Allow), later + ARMING),
        Chosen::Nothing
    );
    assert_eq!(state.keys(), [(0, 2)]);
}

#[test]
fn an_answered_card_stays_away_while_its_provider_still_reports_it() {
    let start = Instant::now();
    let later = start + ARMING;
    let mut state = waiting(&[card(1), card(2)], start);

    assert_eq!(
        click(&mut state, Choice::Allow, later),
        answer(1, DecisionAnswer::Allow)
    );
    assert_eq!(state.keys(), [(0, 2)]);
    assert!(!state.set_waiting(vec![card(1), card(2)], later));
    assert_eq!(state.keys(), [(0, 2)]);
    // The next card starts afresh: the click that follows at once is ignored.
    assert_eq!(click(&mut state, Choice::Allow, later), Chosen::Nothing);
}

#[test]
fn the_same_number_from_two_providers_names_two_cards() {
    let start = Instant::now();
    let other = WaitingCard {
        provider: 1,
        ..card(1)
    };
    let mut state = waiting(&[card(1), other], start);

    assert_eq!(
        click(&mut state, Choice::Deny, start + ARMING),
        answer(1, DecisionAnswer::Deny)
    );
    assert_eq!(state.keys(), [(1, 1)]);
}

#[test]
fn the_keyboard_starts_on_later_and_goes_round_the_buttons() {
    let start = Instant::now();
    let mut state = waiting(&[card(1)], start);
    assert_eq!(state.focused(), None);
    // Without the keyboard, Tab belongs to the terminal.
    state.move_focus(false);
    assert_eq!(state.focused(), None);

    assert!(state.take_focus(start));
    let mut seen = vec![state.focused()];
    for _ in 0..4 {
        state.move_focus(false);
        seen.push(state.focused());
    }
    assert_eq!(
        seen,
        [
            Some(Choice::Later),
            Some(Choice::ShowPane),
            Some(Choice::Deny),
            Some(Choice::Allow),
            Some(Choice::Later),
        ]
    );
    state.move_focus(true);
    assert_eq!(state.focused(), Some(Choice::Allow));
    assert!(state.blur());
    assert_eq!(state.focused(), None);
}

#[test]
fn a_card_from_outside_this_window_offers_no_pane() {
    let start = Instant::now();
    let elsewhere = WaitingCard {
        provider: 0,
        card: DecisionCard::new(1, "title", "body"),
    };
    let mut state = waiting(&[elsewhere], start);
    state.take_focus(start);
    state.move_focus(false);

    assert_eq!(state.focused(), Some(Choice::Deny));
}

#[test]
fn enter_answers_on_the_release_of_its_own_press() {
    let start = Instant::now();
    let later = start + ARMING;
    let mut state = waiting(&[card(1)], start);
    state.take_focus(start);
    state.move_focus(false);
    state.move_focus(false);

    // A release with no press of its own, as after the palette closed.
    assert_eq!(state.release_key(ENTER, later), Chosen::Nothing);
    state.hold_enter(ENTER);
    let other = PhysicalKey::Code(KeyCode::NumpadEnter);
    assert_eq!(state.release_key(other, later), Chosen::Nothing);
    assert_eq!(
        state.release_key(ENTER, later),
        answer(1, DecisionAnswer::Deny)
    );
}

#[test]
fn a_held_enter_never_answers_the_card_that_came_next() {
    let start = Instant::now();
    let later = start + ARMING;
    let mut state = waiting(&[card(1)], start);
    state.take_focus(start);
    for _ in 0..3 {
        state.move_focus(false);
    }
    assert_eq!(state.focused(), Some(Choice::Allow));
    state.hold_enter(ENTER);
    state.set_waiting(vec![card(2)], later);

    assert_eq!(state.focused(), Some(Choice::Later));
    assert_eq!(state.release_key(ENTER, later + ARMING), Chosen::Nothing);
    assert_eq!(state.keys(), [(0, 2)]);
}

#[test]
fn later_sets_the_cards_aside_until_asked_for_again() {
    let start = Instant::now();
    let mut state = waiting(&[card(1), card(2)], start);

    assert_eq!(click(&mut state, Choice::Later, start), Chosen::Redraw);
    assert!(state.current().is_none());
    assert_eq!(state.len(), 2);
    let chip = Layout::new(&state, frame(1280.0, 760.0)).unwrap();
    assert!(button(&chip, Choice::Allow).is_none());
    assert!(button(&chip, Choice::Reopen).is_some());

    // A card that arrives afterwards is shown in full.
    state.set_waiting(vec![card(1), card(2), card(3)], start);
    assert_eq!(state.current().map(|c| c.card.id()), Some(3));

    click(&mut state, Choice::Later, start);
    assert_eq!(click(&mut state, Choice::Reopen, start), Chosen::Redraw);
    assert_eq!(state.current().map(|c| c.card.id()), Some(1));
}

#[test]
fn showing_the_pane_answers_nothing() {
    let start = Instant::now();
    let mut state = waiting(&[card(1)], start);
    state.take_focus(start);

    assert_eq!(
        click(&mut state, Choice::ShowPane, start),
        Chosen::ShowPane(7)
    );
    assert_eq!(state.focused(), None);
    assert_eq!(state.len(), 1);
}

#[test]
fn wrapping_keeps_every_character_of_the_body() {
    let body =
        "cd /work && rm -rf build && make release\n  second line\n\n漢字漢字漢字漢字";
    for columns in [8, 11, 40] {
        let lines = wrap(body, columns);
        assert!(lines.iter().all(|line| {
            line.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>() <= columns
        }));
        assert_eq!(lines.concat(), body.replace('\n', ""));
    }
    assert_eq!(wrap("one\n\ntwo", 40), ["one", "", "two"]);
}

#[test]
fn the_buttons_are_hit_where_they_are_drawn() {
    let start = Instant::now();
    let state = waiting(&[card(1)], start);
    let layout = Layout::new(&state, frame(1280.0, 760.0)).unwrap();

    for choice in [Choice::Later, Choice::ShowPane, Choice::Deny, Choice::Allow] {
        let rect = button(&layout, choice).unwrap();
        assert_eq!(layout.hit(centre(rect)), Some(Some(choice)));
        assert!(rect.x >= layout.card.x);
        assert!(rect.x + rect.width <= layout.card.x + layout.card.width);
    }
    assert_eq!(layout.hit(centre(layout.body.unwrap())), Some(None));
    assert_eq!(layout.hit((10.0, 700.0)), None);
}

#[test]
fn a_long_body_scrolls_to_its_last_line() {
    let start = Instant::now();
    let body: Vec<String> = (1..=40).map(|line| format!("step {line}")).collect();
    let long = WaitingCard {
        provider: 0,
        card: DecisionCard::new(1, "title", &body.join("\n")),
    };
    let mut state = waiting(&[long], start);
    let layout = Layout::new(&state, frame(1280.0, 760.0)).unwrap();
    assert_eq!(layout.page(), MAX_LINES);
    assert_eq!(layout.total, 40);
    assert!(layout.notice(false).starts_with("Lines 1–8 of 40"));

    state.scroll(1000, layout.page(), layout.total);
    let end = Layout::new(&state, frame(1280.0, 760.0)).unwrap();
    assert_eq!(end.lines.last().map(String::as_str), Some("step 40"));
    state.scroll(-1000, end.page(), end.total);
    let top = Layout::new(&state, frame(1280.0, 760.0)).unwrap();
    assert_eq!(top.lines.first().map(String::as_str), Some("step 1"));
}

#[test]
fn a_window_too_small_to_read_the_command_offers_no_answer() {
    let start = Instant::now();
    let state = waiting(&[card(1)], start);

    let low = Layout::new(&state, frame(640.0, 160.0)).unwrap();
    assert!(button(&low, Choice::Allow).is_none());
    assert!(button(&low, Choice::Reopen).is_some());
    assert!(Layout::new(&state, frame(150.0, 700.0)).is_none());
    assert!(Layout::new(&DecisionCards::default(), frame(1280.0, 760.0)).is_none());
}
