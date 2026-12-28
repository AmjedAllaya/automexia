//! Whatever GitHub sends, nothing reaches the terminal as a control character
//! and no name reaches a request that could change which address is asked.

use automexia_git_screen::screen::view::text;
use proptest::prelude::*;

use crate::inbox::{is_repository, State};
use crate::markup::readable;
use crate::pull::{ChangedFile, LineComment, PullRequest};
use crate::screen::content;
use crate::screen::model::{Mode, Model};
use crate::screen::view::render;

fn hostile(description: &str, patch: &str) -> PullRequest {
    PullRequest {
        kind: Default::default(),
        ci_project: None,
        alerts: Default::default(),
        earlier: Vec::new(),
        stack: Vec::new(),
        repository: "acme/web".to_owned(),
        number: 1,
        title: automexia_git_screen::text::printable(description.as_bytes()),
        author: "dana".to_owned(),
        draft: false,
        head: "a".to_owned(),
        base: "b".to_owned(),
        commit: "0a".to_owned(),
        state: State::Open,
        mergeable: "clean".to_owned(),
        branch_here: true,
        home: None,
        description: vec![automexia_git_screen::text::printable(
            description.as_bytes(),
        )],
        additions: 0,
        deletions: 0,
        changed: 1,
        files: vec![ChangedFile {
            path: "f".to_owned(),
            previous: None,
            added: false,
            removed: false,
            additions: 0,
            deletions: 0,
            patch: Some(patch.to_owned()),
        }],
        checks: Vec::new(),
        verdicts: Default::default(),
        threads: Default::default(),
        line_comments: vec![LineComment {
            suggested: None,
            id: 1,
            reply_to: None,
            author: "sam".to_owned(),
            body: Vec::new(),
            path: "f".to_owned(),
            line: Some(1),
            old_side: false,
        }],
        conversation: Vec::new(),
    }
}

proptest! {
    #[test]
    fn no_drawn_line_holds_a_control_character(
        description in ".{0,200}",
        patch in "(@@ -[0-9]{0,30} \\+[0-9]{0,30} @@|[+\\- ]?.{0,40})(\n.{0,40}){0,20}",
        columns in 1_usize..160,
        rows in 1_usize..40,
    ) {
        let pull = hostile(&description, &patch);
        let change = content::change(&pull, &pull.files[0], None, &Default::default(), columns);
        let mut model = Model::default();
        model.show_pull(pull);
        let mut lines: Vec<String> = change.iter().map(|(line, _)| text(line)).collect();
        for mode in [Mode::Brief, Mode::Reading] {
            model.mode = mode;
            let frame = render(&mut model, columns, rows, 0);
            prop_assert_eq!(frame.lines.len(), rows);
            lines.extend(frame.lines.iter().map(text));
        }
        for line in lines {
            prop_assert!(!line.chars().any(char::is_control), "{line:?}");
        }
    }

    #[test]
    fn taking_markup_out_never_adds_text(
        written in "(<!--|-->|</?li|</?a |>|<|`|```|&amp;|&lt;|\n| |é|x){0,60}|.{0,200}",
    ) {
        prop_assert!(readable(&written).len() <= written.len());
    }

    #[test]
    fn an_accepted_repository_stays_two_plain_parts(name in ".{0,40}") {
        if is_repository(&name) {
            prop_assert_eq!(name.split('/').count(), 2);
            prop_assert!(name.split('/').all(|part| part != ".." && part != "."));
            prop_assert!(!name.contains(['?', '#', '%', ' ', '\\']));
        }
    }
}
