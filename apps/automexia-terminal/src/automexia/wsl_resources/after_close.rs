//! How long keep-warm holds WSL once no Automexia is open, as a choice that
//! Settings offers and keep-warm saves. This module performs no I/O.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterClose {
    UntilSignOut,
    Minutes(u32),
}

const UNTIL_SIGN_OUT: &str = "sign-out";

impl AfterClose {
    /// `[wsl] keep-warm-after-close-minutes`, where unset is until sign-out.
    pub fn from_minutes(minutes: Option<u32>) -> Self {
        minutes.map_or(Self::UntilSignOut, Self::Minutes)
    }

    pub fn minutes(self) -> Option<u32> {
        match self {
            Self::UntilSignOut => None,
            Self::Minutes(minutes) => Some(minutes),
        }
    }

    pub fn encode(self) -> String {
        self.minutes()
            .map_or_else(|| UNTIL_SIGN_OUT.to_owned(), |minutes| minutes.to_string())
    }

    pub fn parse(text: &str) -> Option<Self> {
        if text == UNTIL_SIGN_OUT {
            return Some(Self::UntilSignOut);
        }
        if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        text.parse().ok().map(Self::Minutes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_survive_saving_and_nothing_else_is_read() {
        for minutes in [None, Some(0), Some(15), Some(u32::MAX)] {
            let choice = AfterClose::from_minutes(minutes);
            assert_eq!(choice.minutes(), minutes);
            assert_eq!(AfterClose::parse(&choice.encode()), Some(choice));
        }
        for text in ["", "-1", "+5", "1.5", "4294967296", "never"] {
            assert_eq!(AfterClose::parse(text), None, "{text}");
        }
    }
}
