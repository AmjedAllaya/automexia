//! What choosing a Quick Action does: it goes straight to the prompt, or is shown
//! first because there is something to check.
//!
//! Nothing here runs a command. Text on the prompt waits for the person's own
//! Enter, so an ordinary action of their own needs no page in between. A page is
//! kept where the command, or what it acts on, is not the person's own choice.

/// Control that puts an action's command on the prompt from its own page.
pub const USE_CONTROL_ID: &str = "use-action";
/// Control that copies an action's command from its own page.
pub const COPY_CONTROL_ID: &str = "copy-action";

/// Said when a pin is asked for on an action that comes from a cloud or a folder.
pub const NOT_PINNABLE_NOTICE: &str = "Only actions you saved can be pinned";

/// What the person asked to do with an action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActionUse {
    /// Put its command on the prompt.
    Insert,
    /// Copy its command.
    Copy,
    /// Show its exact command first, whatever it is.
    #[default]
    Review,
}

/// What is known about a command that is ready to be used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UseFacts {
    /// It can delete data, needs admin rights or acts on production.
    pub asks_twice: bool,
    /// It was made from a cloud or cluster context, not saved by the person.
    pub from_provider: bool,
    /// It comes from the folder the terminal is in, not from the person.
    pub from_workspace: bool,
    /// Some of its values were read from a table on the screen.
    pub from_table: bool,
    /// A full-screen program is open, so inserted text is typed into it.
    pub full_screen: bool,
}

/// Why a command is shown before it is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewReason {
    AsksTwice,
    Provider,
    Workspace,
    Table,
    FullScreen,
}

impl ReviewReason {
    /// The one line that says what to check. `None` when the page already says
    /// it: an action that asks twice has its own wording.
    pub const fn line(self) -> Option<&'static str> {
        match self {
            Self::AsksTwice => None,
            Self::Provider => Some("Uses the context shown above. Check it first."),
            Self::Workspace => {
                Some("Comes from this folder, not from you. Check it first.")
            }
            Self::Table => Some("Its values come from the table. Check them first."),
            Self::FullScreen => {
                Some("A full-screen program is open. This types into it.")
            }
        }
    }
}

/// Why `wanted` must be shown before it happens, if it must.
pub fn review_reason(wanted: ActionUse, facts: UseFacts) -> Option<ReviewReason> {
    if facts.asks_twice {
        Some(ReviewReason::AsksTwice)
    } else if facts.from_provider {
        Some(ReviewReason::Provider)
    } else if facts.from_workspace {
        Some(ReviewReason::Workspace)
    } else if facts.from_table {
        Some(ReviewReason::Table)
    } else if facts.full_screen && wanted != ActionUse::Copy {
        Some(ReviewReason::FullScreen)
    } else {
        None
    }
}

/// What the terminal says once a command was copied.
pub fn copied_notice(name: &str) -> String {
    format!("Copied “{}”", crate::quick_action_manager::short_name(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quick_actions::MAX_GUIDANCE_LINE_CHARS;

    #[test]
    fn only_an_ordinary_action_of_the_person_goes_straight_to_the_prompt() {
        let own = UseFacts::default();
        for wanted in [ActionUse::Insert, ActionUse::Copy] {
            assert_eq!(review_reason(wanted, own), None);
            for (facts, reason) in [
                (
                    UseFacts {
                        asks_twice: true,
                        ..own
                    },
                    ReviewReason::AsksTwice,
                ),
                (
                    UseFacts {
                        from_provider: true,
                        ..own
                    },
                    ReviewReason::Provider,
                ),
                (
                    UseFacts {
                        from_workspace: true,
                        ..own
                    },
                    ReviewReason::Workspace,
                ),
                (
                    UseFacts {
                        from_table: true,
                        ..own
                    },
                    ReviewReason::Table,
                ),
            ] {
                assert_eq!(review_reason(wanted, facts), Some(reason), "{facts:?}");
            }
        }
    }

    #[test]
    fn a_full_screen_program_stops_an_insert_but_not_a_copy() {
        let facts = UseFacts {
            full_screen: true,
            ..UseFacts::default()
        };
        assert_eq!(
            review_reason(ActionUse::Insert, facts),
            Some(ReviewReason::FullScreen)
        );
        assert_eq!(review_reason(ActionUse::Copy, facts), None);
    }

    #[test]
    fn the_gravest_reason_is_the_one_given() {
        let everything = UseFacts {
            asks_twice: true,
            from_provider: true,
            from_workspace: true,
            from_table: true,
            full_screen: true,
        };
        assert_eq!(
            review_reason(ActionUse::Insert, everything),
            Some(ReviewReason::AsksTwice)
        );
    }

    #[test]
    fn every_reason_fits_one_row() {
        for reason in [
            ReviewReason::AsksTwice,
            ReviewReason::Provider,
            ReviewReason::Workspace,
            ReviewReason::Table,
            ReviewReason::FullScreen,
        ] {
            let line = reason.line().unwrap_or_default();
            assert!(line.chars().count() <= MAX_GUIDANCE_LINE_CHARS, "{line}");
        }
    }
}
