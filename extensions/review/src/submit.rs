//! Writing a review and sending it.
//!
//! This is the one thing the screen changes on GitHub. It is sent only when
//! the person chose it, and only if what they read is still the newest.

use serde::{Deserialize, Serialize};

use crate::forge::{Error, Verb};
use crate::gh::Host;
use crate::inbox::is_repository;

/// What a review decides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Decision {
    /// The one that changes the least, so the cursor starts on it.
    #[default]
    Comment,
    Approve,
    RequestChanges,
}

impl Decision {
    pub const ALL: [Self; 3] = [Self::Comment, Self::Approve, Self::RequestChanges];

    pub fn label(self) -> &'static str {
        match self {
            Self::Comment => "Comment only",
            Self::Approve => "Approve",
            Self::RequestChanges => "Request changes",
        }
    }

    /// What the review did, to say after sending it.
    pub fn done(self) -> &'static str {
        match self {
            Self::Comment => "commented on",
            Self::Approve => "approved",
            Self::RequestChanges => "asked for changes to",
        }
    }

    /// GitHub takes an approval without words, and nothing else.
    pub fn needs_summary(self) -> bool {
        self != Self::Approve
    }

    fn event(self) -> &'static str {
        match self {
            Self::Comment => "COMMENT",
            Self::Approve => "APPROVE",
            Self::RequestChanges => "REQUEST_CHANGES",
        }
    }
}

/// A line of a change that a comment can be written on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub path: String,
    /// The file's name before the change, when it was renamed.
    pub renamed_from: Option<String>,
    pub line: u64,
    /// The line is numbered in the old file.
    pub old_side: bool,
    /// The number an unchanged line has in the old file too.
    pub old_line: Option<u64>,
    /// The line as it reads, with its sign.
    pub text: String,
}

/// The AI app a comment was drafted by, until the person sends or deletes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The drafted comment it came from.
    pub id: u64,
    /// The app, as it calls itself.
    pub by: String,
    /// The person has changed the words since.
    pub edited: bool,
}

/// A comment written on a line and not sent yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remark {
    pub on: Anchor,
    pub body: String,
    /// Set when the person did not write it themselves.
    pub from: Option<Origin>,
}

impl Remark {
    /// The app that drafted it, while the words are still the app's.
    pub fn drafted_by(&self) -> Option<&str> {
        self.from
            .as_ref()
            .filter(|origin| !origin.edited)
            .map(|origin| origin.by.as_str())
    }
}

/// A review not sent yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    pub summary: String,
    pub remarks: Vec<Remark>,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.summary.is_empty() && self.remarks.is_empty()
    }

    /// The remark written on the line at `on`.
    pub fn remark_at(&self, on: &Anchor) -> Option<usize> {
        self.remarks.iter().position(|remark| {
            remark.on.path == on.path
                && remark.on.line == on.line
                && remark.on.old_side == on.old_side
        })
    }

    /// Keep `body` as the remark on `on`; no words take it away.
    pub fn set_remark(&mut self, on: Anchor, body: &str) {
        let body = body.trim_end().to_owned();
        match (self.remark_at(&on), body.is_empty()) {
            (Some(at), true) => {
                self.remarks.remove(at);
            }
            (Some(at), false) => {
                if let Some(remark) = self.remarks.get_mut(at) {
                    if let Some(origin) = &mut remark.from {
                        origin.edited |= remark.body != body;
                    }
                    remark.body = body;
                }
            }
            (None, false) => self.remarks.push(Remark {
                on,
                body,
                from: None,
            }),
            (None, true) => {}
        }
    }
}

/// A review to send, of the commit that was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub commit: String,
    pub decision: Decision,
    pub draft: Draft,
}

#[derive(Serialize)]
struct Body<'a> {
    commit_id: &'a str,
    event: &'static str,
    body: &'a str,
    comments: Vec<Comment<'a>>,
}

#[derive(Serialize)]
struct Comment<'a> {
    path: &'a str,
    line: u64,
    side: &'static str,
    body: &'a str,
}

#[derive(Deserialize)]
struct Pull {
    head: Head,
}

#[derive(Deserialize)]
struct Head {
    sha: String,
}

/// Send `review`, unless commits have arrived since the one that was read.
pub fn send(
    host: &dyn Host,
    repository: &str,
    number: u64,
    review: &Review,
) -> Result<(), Error> {
    if !is_repository(repository) {
        return Err(Error::Unreadable("the repository"));
    }
    let path = format!("repos/{repository}/pulls/{number}");
    let pull: Pull = serde_json::from_slice(&host.get(&path, &[])?)
        .map_err(|_| Error::Unreadable("the pull request"))?;
    if pull.head.sha != review.commit {
        return Err(Error::Moved);
    }
    let comments = review
        .draft
        .remarks
        .iter()
        .map(|remark| Comment {
            path: &remark.on.path,
            line: remark.on.line,
            side: if remark.on.old_side { "LEFT" } else { "RIGHT" },
            body: &remark.body,
        })
        .collect();
    let body = serde_json::to_vec(&Body {
        commit_id: &review.commit,
        event: review.decision.event(),
        body: &review.draft.summary,
        comments,
    })
    .map_err(|_| Error::Unreadable("the review"))?;
    let path = format!("{path}/reviews");
    match host.send(Verb::Post, &path, Some(&body)) {
        Ok(_) => Ok(()),
        // It may have arrived, so sending it again is for the person to decide.
        Err(Error::TooSlow) => Err(Error::Unconfirmed),
        Err(error) => Err(error),
    }
}
