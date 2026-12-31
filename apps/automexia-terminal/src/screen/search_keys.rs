//! Keys the search bar takes for itself: the focus order, the choice of one
//! pane or all panes, and the match case, whole word and regular expression
//! toggles.

use super::Screen;
use crate::bindings::registry::platform_family;
use crate::renderer::search::{SearchFocusTarget, SearchScopeKind, SearchToggle};
use automexia_keybindings::PlatformFamily;
use rio_window::keyboard::{Key, ModifiersState, NamedKey};
use rio_window::platform::modifier_supplement::KeyEventExtModifierSupplement;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchControlAction {
    Focus(SearchFocusTarget),
    SelectPreviousScope,
    SelectNextScope,
    KeepScope,
    Toggle(SearchToggle),
}

/// Alt+C, Alt+W and Alt+R flip a search choice while the search bar is open.
/// macOS types other characters with Option, so it adds Command there. `key` is
/// the key without modifiers.
fn search_toggle_shortcut(
    key: &Key,
    mods: ModifiersState,
    family: PlatformFamily,
) -> Option<SearchToggle> {
    let required = if family == PlatformFamily::Macos {
        ModifiersState::SUPER | ModifiersState::ALT
    } else {
        ModifiersState::ALT
    };
    if mods != required {
        return None;
    }
    match key.as_ref() {
        Key::Character(c) if c.eq_ignore_ascii_case("c") => Some(SearchToggle::MatchCase),
        Key::Character(c) if c.eq_ignore_ascii_case("w") => Some(SearchToggle::WholeWord),
        Key::Character(c) if c.eq_ignore_ascii_case("r") => Some(SearchToggle::Regex),
        _ => None,
    }
}

fn search_control_key_action(
    focus: SearchFocusTarget,
    key: &Key,
    mods: ModifiersState,
) -> Option<SearchControlAction> {
    if matches!(key, Key::Named(NamedKey::Tab))
        && (mods.is_empty() || mods == ModifiersState::SHIFT)
    {
        return Some(SearchControlAction::Focus(
            focus.step(mods == ModifiersState::SHIFT),
        ));
    }
    if !mods.is_empty() {
        return None;
    }
    if let SearchFocusTarget::Toggle(toggle) = focus {
        return matches!(key, Key::Named(NamedKey::Space | NamedKey::Enter))
            .then_some(SearchControlAction::Toggle(toggle));
    }
    if focus != SearchFocusTarget::Scope {
        return None;
    }

    match key {
        Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowUp) => {
            Some(SearchControlAction::SelectPreviousScope)
        }
        Key::Named(NamedKey::ArrowRight | NamedKey::ArrowDown) => {
            Some(SearchControlAction::SelectNextScope)
        }
        Key::Named(NamedKey::Space | NamedKey::Enter) => {
            Some(SearchControlAction::KeepScope)
        }
        _ => None,
    }
}

impl Screen<'_> {
    pub(super) fn handle_search_control_key(
        &mut self,
        key: &rio_window::event::KeyEvent,
        mods: ModifiersState,
    ) -> bool {
        if !self.search_active() {
            return false;
        }
        let action =
            search_toggle_shortcut(&key.key_without_modifiers(), mods, platform_family())
                .map(SearchControlAction::Toggle)
                .or_else(|| {
                    search_control_key_action(
                        self.renderer.search.focus_target(),
                        &key.logical_key,
                        mods,
                    )
                });
        let Some(action) = action else {
            return false;
        };

        match action {
            SearchControlAction::Focus(target) => self.renderer.search.focus(target),
            SearchControlAction::Toggle(toggle) => self.toggle_search_option(toggle),
            SearchControlAction::SelectPreviousScope
            | SearchControlAction::SelectNextScope => {
                let next = match self.search_scope.kind() {
                    SearchScopeKind::Pane => SearchScopeKind::Workspace,
                    SearchScopeKind::Workspace => SearchScopeKind::Pane,
                };
                self.renderer.search.focus_scope();
                self.switch_active_search_scope(
                    self.search_scope_for_kind(next),
                    SearchFocusTarget::Scope,
                );
            }
            SearchControlAction::KeepScope => {}
        }
        self.mark_dirty();
        true
    }

    /// Change how the query is read and search again from where it started.
    pub(super) fn toggle_search_option(&mut self, toggle: SearchToggle) {
        if !self.search_active() {
            return;
        }
        toggle.flip(&mut self.search_state.options);
        // The focused match belongs to the old choices.
        self.search_state.focused_match = None;
        self.update_search();
        self.sync_search_overlay();
        self.renderer.search.announce_option(toggle);
        self.mark_dirty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_focus_keys_are_consumed_before_pty_input() {
        for key in [
            NamedKey::ArrowLeft,
            NamedKey::ArrowRight,
            NamedKey::ArrowUp,
            NamedKey::ArrowDown,
            NamedKey::Space,
            NamedKey::Enter,
        ] {
            assert!(search_control_key_action(
                SearchFocusTarget::Scope,
                &Key::Named(key),
                ModifiersState::empty(),
            )
            .is_some());
        }
        assert_eq!(
            search_control_key_action(
                SearchFocusTarget::Query,
                &Key::Named(NamedKey::Tab),
                ModifiersState::empty(),
            ),
            Some(SearchControlAction::Focus(SearchFocusTarget::Scope))
        );
        assert_eq!(
            search_control_key_action(
                SearchFocusTarget::Scope,
                &Key::Named(NamedKey::Tab),
                ModifiersState::SHIFT,
            ),
            Some(SearchControlAction::Focus(SearchFocusTarget::Query))
        );
    }

    #[test]
    fn tab_reaches_every_toggle_and_space_flips_the_focused_one() {
        let mut focus = SearchFocusTarget::Query;
        let mut visited = Vec::new();
        for _ in 0..5 {
            let Some(SearchControlAction::Focus(next)) = search_control_key_action(
                focus,
                &Key::Named(NamedKey::Tab),
                ModifiersState::empty(),
            ) else {
                panic!("Tab always moves focus");
            };
            focus = next;
            visited.push(next);
        }
        assert_eq!(
            visited,
            [
                SearchFocusTarget::Scope,
                SearchFocusTarget::Toggle(SearchToggle::MatchCase),
                SearchFocusTarget::Toggle(SearchToggle::WholeWord),
                SearchFocusTarget::Toggle(SearchToggle::Regex),
                SearchFocusTarget::Query,
            ]
        );
        for toggle in SearchToggle::ALL {
            for key in [NamedKey::Space, NamedKey::Enter] {
                assert_eq!(
                    search_control_key_action(
                        SearchFocusTarget::Toggle(toggle),
                        &Key::Named(key),
                        ModifiersState::empty(),
                    ),
                    Some(SearchControlAction::Toggle(toggle))
                );
            }
        }
        // Enter in the query still goes to the next match.
        assert_eq!(
            search_control_key_action(
                SearchFocusTarget::Query,
                &Key::Named(NamedKey::Enter),
                ModifiersState::empty(),
            ),
            None
        );
    }

    #[test]
    fn toggle_shortcuts_need_exactly_the_platform_modifiers() {
        let letter = |c: &str| Key::Character(c.into());
        for (family, mods) in [
            (PlatformFamily::LinuxBsd, ModifiersState::ALT),
            (PlatformFamily::Windows, ModifiersState::ALT),
            (
                PlatformFamily::Macos,
                ModifiersState::SUPER | ModifiersState::ALT,
            ),
        ] {
            for (key, toggle) in [
                ("c", SearchToggle::MatchCase),
                ("W", SearchToggle::WholeWord),
                ("r", SearchToggle::Regex),
            ] {
                assert_eq!(
                    search_toggle_shortcut(&letter(key), mods, family),
                    Some(toggle)
                );
            }
            // Plain typing, AltGr and Ctrl chords stay with the query.
            for other in [
                ModifiersState::empty(),
                ModifiersState::CONTROL,
                mods | ModifiersState::CONTROL,
                mods | ModifiersState::SHIFT,
            ] {
                assert_eq!(search_toggle_shortcut(&letter("c"), other, family), None);
            }
            assert_eq!(search_toggle_shortcut(&letter("x"), mods, family), None);
        }
    }
}
