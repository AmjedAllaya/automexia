//! How well an action matches what a person typed in the search.
//!
//! Every word has to be found, in any order, in the name, the tags, the command,
//! the description or the identifier. Whole words count most, then the start of a
//! word, then its middle. Only in a name may the letters of a word be scattered,
//! as in `gst` for `git status`; elsewhere that finds nearly everything.

use super::{ActionTemplate, ArgumentToken, QuickAction, MAX_STRING_BYTES};

/// Words past this are not looked at. A pasted command is found by its start.
const MAX_SEARCH_WORDS: usize = 12;

const WHOLE_WORD: i32 = 1_050;
const START_OF_WORD: i32 = 1_000;
const INSIDE_A_WORD: i32 = 800;
/// Most that scattered letters are worth: always less than letters in a row.
const SCATTERED: i32 = 500;
/// Added when several words are found together as they were typed.
const PHRASE: i32 = 200;

/// What a match costs for being somewhere other than the name.
const IN_TAGS: i32 = 10;
const IN_COMMAND: i32 = 30;
const IN_DETAILS: i32 = 60;
/// Longest text whose length still counts against it.
const LONG_TEXT: usize = 100;

/// The words of a search.
pub(super) struct SearchQuery {
    words: Vec<String>,
    phrase: Option<String>,
}

impl SearchQuery {
    pub(super) fn new(query: &str) -> Self {
        let folded = fold(query);
        let words: Vec<String> = folded
            .split_whitespace()
            .take(MAX_SEARCH_WORDS)
            .map(str::to_owned)
            .collect();
        let phrase = (words.len() > 1).then(|| words.join(" "));
        Self { words, phrase }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
}

/// The text of one action, ready to be searched on every key.
#[derive(Debug)]
pub(super) struct SearchText {
    name: String,
    tags: String,
    command: String,
    details: String,
    name_cost: i32,
    command_cost: i32,
}

impl SearchText {
    pub(super) fn of(action: &QuickAction) -> Self {
        let name = fold(&action.display_name);
        let command = fold(&command_text(&action.template));
        let mut details = action.description.clone();
        if !is_generated_id(&action.id) {
            details.push('\n');
            details.push_str(&action.id);
        }
        Self {
            name_cost: length_cost(&name),
            // A command is often long, and that says little about it.
            command_cost: length_cost(&command) / 2,
            name,
            tags: fold(&action.tags.join("\n")),
            command,
            details: fold(&details),
        }
    }

    /// How well the action matches, or `None` when a word is nowhere in it.
    pub(super) fn score(&self, query: &SearchQuery) -> Option<i32> {
        let words = query
            .words
            .iter()
            .map(|word| self.word_score(word))
            .sum::<Option<i32>>()?;
        let together = query.phrase.as_ref().is_some_and(|phrase| {
            self.name.contains(phrase.as_str()) || self.command.contains(phrase.as_str())
        });
        Some(if together { words + PHRASE } else { words })
    }

    fn word_score(&self, word: &str) -> Option<i32> {
        [
            (&self.name, self.name_cost),
            (&self.tags, IN_TAGS),
            (&self.command, IN_COMMAND + self.command_cost),
            (&self.details, IN_DETAILS),
        ]
        .into_iter()
        .filter_map(|(text, cost)| Some(in_a_row(word, text)? - cost))
        .max()
        .or_else(|| Some(scattered(word, &self.name)? - self.name_cost))
    }
}

/// Lowercase, and with one form of the Greek sigma, which depends on where in a
/// word it is and so would differ between a word and its start.
fn fold(text: &str) -> String {
    let lower = text.to_lowercase();
    if lower.contains('ς') {
        lower.replace('ς', "σ")
    } else {
        lower
    }
}

fn length_cost(text: &str) -> i32 {
    text.chars().take(LONG_TEXT).fold(0, |cost, _| cost + 1)
}

/// Whether the application made the identifier up. It says nothing to a person.
fn is_generated_id(id: &str) -> bool {
    id.strip_prefix("action-").is_some_and(|rest| {
        rest.bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
    })
}

/// What the action types, for searching only. The blanks are in it by name.
fn command_text(template: &ActionTemplate) -> String {
    let mut text = match template {
        ActionTemplate::TypedArgv {
            executable_id,
            arguments,
        } => {
            let mut text = executable_id.clone();
            for argument in arguments {
                let (ArgumentToken::Literal { value: word }
                | ArgumentToken::Placeholder { name: word }) = argument;
                text.push(' ');
                text.push_str(word);
            }
            text
        }
        ActionTemplate::RawInsertOnly { text, .. } => text.clone(),
        ActionTemplate::SshHost { remote_command, .. } => {
            format!("ssh {}", remote_command.as_deref().unwrap_or_default())
        }
        ActionTemplate::Workflow { steps, .. } => steps
            .iter()
            .map(|step| step.command.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
    };
    // The steps of a workflow together can be long; its start is what is known.
    let end = text.floor_char_boundary(MAX_STRING_BYTES);
    text.truncate(end);
    text
}

/// The best place where `word` is in `text` with its letters in a row.
fn in_a_row(word: &str, text: &str) -> Option<i32> {
    let mut best = None;
    for (at, found) in text.match_indices(word) {
        let ends = |next: Option<char>| next.is_none_or(|next| !next.is_alphanumeric());
        let starts = ends(text[..at].chars().next_back());
        let score = match (starts, ends(text[at + found.len()..].chars().next())) {
            (true, true) => return Some(WHOLE_WORD),
            (true, false) => START_OF_WORD,
            (false, _) => INSIDE_A_WORD,
        };
        best = best.max(Some(score));
    }
    best
}

/// How close together the letters of `word` are in `text`, and how many of them
/// start a word, when they are all there in order.
fn scattered(word: &str, text: &str) -> Option<i32> {
    const LETTER: i32 = 100;
    const STARTS_WORD: i32 = 30;
    const FAR: usize = 90;
    let mut score = 0i32;
    let mut letters = 0i32;
    let mut rest = text.chars();
    let mut previous: Option<char> = None;
    for wanted in word.chars() {
        let mut skipped = 0usize;
        loop {
            let found = rest.next()?;
            let before = previous.replace(found);
            if found == wanted {
                score += LETTER - i32::try_from(skipped.min(FAR)).unwrap_or(LETTER);
                if before.is_none_or(|before| !before.is_alphanumeric()) {
                    score += STARTS_WORD;
                }
                break;
            }
            skipped += 1;
        }
        letters += 1;
    }
    Some(score.checked_div(letters)? * SCATTERED / (LETTER + STARTS_WORD))
}
