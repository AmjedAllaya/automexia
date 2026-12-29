//! What an AI app can ask for.
//!
//! Nothing here changes anything on a service: pull requests are only read,
//! and what is written stays on this computer. Keep it that way. A tool that
//! could post or merge would let text in a pull request act in the person's
//! name through the app that reads it.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use automexia_chats::model::{Chat, Message, Source as App, Speaker, MAX_MESSAGES};
use automexia_chats::store::{Files as ChatFiles, Store};
use automexia_review::forge::{Kind, Source};
use automexia_review::inbox::{self, Named};
use automexia_review::pull::PullRequest;
use automexia_review::screen::content::anchors;
use automexia_review::screen::model::Model;
use automexia_review::screen::{self, view};
use automexia_review::suggest::Suggestions;
use serde_json::{json, Value};

use crate::render;

/// Which of the extensions involved are turned on, asked at every call so that
/// switching one takes effect at once.
#[derive(Clone, Copy, Debug)]
pub struct Switches {
    pub connector: fn() -> bool,
    pub reviews: fn() -> bool,
    pub chats: fn() -> bool,
}

/// Most pull requests remembered between calls.
const KEPT: usize = 8;
/// Most characters of a search.
const LONGEST_SEARCH: usize = 200;

const HOW_TO_NAME: &str =
    "Name the pull request like acme/web#41 or group/project!12, or give its web \
     address.";

/// Finds the signed-in accounts.
pub type Connect = Box<dyn FnMut() -> Result<Vec<Source>, String>>;

pub struct Connector {
    switches: Switches,
    connect: Connect,
    /// Found at the first call that needs them.
    sources: Vec<Source>,
    /// Read last, newest last, so that a comment goes on what the app saw.
    read: Vec<(usize, PullRequest)>,
    drafts: Option<Suggestions>,
    chats: Option<(PathBuf, ChatFiles)>,
    /// What the app calls itself.
    client: String,
}

/// The tools, as `tools/list` gives them.
pub fn list() -> Value {
    json!([waiting_tool(), read_tool(), draft_tool(), save_tool()])
}

/// How an app should treat a tool that only reads.
fn reading() -> Value {
    json!({ "readOnlyHint": true, "openWorldHint": true })
}

/// How an app should treat a tool that only writes on this computer.
fn writing() -> Value {
    json!({
        "readOnlyHint": false,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": false,
    })
}

fn named() -> Value {
    json!({
        "type": "string",
        "description": "Such as acme/web#41, group/project!12, or its web address.",
    })
}

fn waiting_tool() -> Value {
    json!({
        "name": "reviews_waiting",
        "title": "Reviews waiting",
        "description": "List the pull requests and merge requests waiting for \
            the person's review, their own, and those they take part in, on \
            GitHub, GitLab and Azure DevOps. With `search`, find others.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "search": {
                    "type": "string",
                    "maxLength": LONGEST_SEARCH,
                    "description": "Words to search for, with where to look, \
                        such as `repo:acme/web token is:open`.",
                },
            },
            "additionalProperties": false,
        },
        "annotations": reading(),
    })
}

fn read_tool() -> Value {
    json!({
        "name": "review_read",
        "title": "Read a pull request",
        "description": "Read one pull request or merge request: what it is for, \
            its checks, reviews, discussion and changes with line numbers.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "pull_request": named(),
                "file": { "type": "string", "description": "Only this changed file." },
            },
            "required": ["pull_request"],
            "additionalProperties": false,
        },
        "annotations": reading(),
    })
}

fn draft_tool() -> Value {
    json!({
        "name": "review_draft_comment",
        "title": "Draft a review comment",
        "description": "Draft a comment on a changed line, for the person to \
            read, change, send or delete in Automexia. Nothing is posted. A \
            second draft on the same line replaces the first.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "pull_request": named(),
                "path": { "type": "string", "description": "The changed file." },
                "line": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "The line number that review_read shows.",
                },
                "side": {
                    "type": "string",
                    "enum": ["new", "old"],
                    "description": "`old` for a removed line; `new` otherwise.",
                },
                "comment": { "type": "string" },
            },
            "required": ["pull_request", "path", "line", "comment"],
            "additionalProperties": false,
        },
        "annotations": writing(),
    })
}

fn save_tool() -> Value {
    let message = json!({
        "type": "object",
        "properties": {
            "from": { "type": "string", "enum": ["user", "assistant"] },
            "text": { "type": "string" },
        },
        "required": ["from", "text"],
        "additionalProperties": false,
    });
    json!({
        "name": "chat_save",
        "title": "Save a chat to Automexia",
        "description": "Save this conversation into the person's saved chats in \
            Automexia, when they ask to. Saving with the same title again \
            replaces the copy.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "title": { "type": "string", "minLength": 1, "maxLength": 200 },
                "app": {
                    "type": "string",
                    "enum": ["chatgpt", "claude", "gemini", "other"],
                    "description": "Which assistant the chat is with.",
                },
                "messages": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_MESSAGES,
                    "items": message,
                },
            },
            "required": ["title", "messages"],
            "additionalProperties": false,
        },
        "annotations": writing(),
    })
}

fn text<'a>(arguments: &'a Value, name: &str) -> Result<&'a str, String> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("`{name}` is needed"))
}

/// Whether what is in hand is the pull request that was named.
fn is_it(pull: &PullRequest, host: &str, named: &Named) -> bool {
    // `name/name!12` is written the same on GitLab and Azure DevOps.
    let kind = pull.kind == named.kind
        || (named.host.is_none()
            && named.kind == Kind::GitLab
            && pull.kind == Kind::AzureDevOps);
    kind && pull.number == named.number
        && pull.repository.eq_ignore_ascii_case(&named.repository)
        && named
            .host
            .as_deref()
            .is_none_or(|wanted| host.eq_ignore_ascii_case(wanted))
}

impl Connector {
    pub fn new(
        switches: Switches,
        connect: Connect,
        drafts: Option<Suggestions>,
        chats: Option<(PathBuf, ChatFiles)>,
    ) -> Self {
        Self {
            switches,
            connect,
            sources: Vec::new(),
            read: Vec::new(),
            drafts,
            chats,
            client: "An AI app".to_owned(),
        }
    }

    pub(crate) fn called_by(&mut self, name: &str) {
        if !name.trim().is_empty() {
            name.clone_into(&mut self.client);
        }
    }

    /// Do what tool `name` does, or `None` when there is no such tool. A
    /// failure is text for the app to act on.
    pub(crate) fn call(
        &mut self,
        name: &str,
        arguments: &Value,
    ) -> Option<Result<String, String>> {
        if !matches!(
            name,
            "reviews_waiting" | "review_read" | "review_draft_comment" | "chat_save"
        ) {
            return None;
        }
        if !(self.switches.connector)() {
            return Some(Err(
                "The AI app connector is turned off. The person turns it on in \
                 Automexia: command palette, Extensions."
                    .to_owned(),
            ));
        }
        let needed = if name == "chat_save" {
            (!(self.switches.chats)()).then_some("Chats")
        } else {
            (!(self.switches.reviews)()).then_some("Reviews")
        };
        if let Some(extension) = needed {
            return Some(Err(format!(
                "{extension} is turned off. The person turns it on in Automexia: \
                 command palette, Extensions."
            )));
        }
        Some(match name {
            "reviews_waiting" => self.waiting(arguments),
            "review_read" => self.review(arguments),
            "review_draft_comment" => self.draft(arguments),
            _ => self.save(arguments),
        })
    }

    fn sources(&mut self) -> Result<&[Source], String> {
        if self.sources.is_empty() {
            self.sources = (self.connect)()?;
        }
        if self.sources.is_empty() {
            return Err(
                "No account is signed in. The person runs `gh auth login`, `glab \
                 auth login` or `az login`, then try again."
                    .to_owned(),
            );
        }
        Ok(&self.sources)
    }

    fn waiting(&mut self, arguments: &Value) -> Result<String, String> {
        let search = arguments
            .get("search")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|words| !words.is_empty());
        if search.is_some_and(|words| words.chars().count() > LONGEST_SEARCH) {
            return Err("the search is too long".to_owned());
        }
        let sources = self.sources()?;
        let found = match search {
            Some(words) => inbox::search(sources, words),
            None => inbox::load(sources),
        }
        .map_err(|error| error.to_string())?;
        if search.is_some() && found.items.is_empty() && found.problems.is_empty() {
            return Ok("No pull request matches.".to_owned());
        }
        let mut model = Model::default();
        model.show_inbox(found);
        Ok(format!(
            "{}{}",
            render::FROM_OTHERS,
            view::plain(&model, screen::now())
        ))
    }

    /// Where the named pull request is in `read`, reading it first unless
    /// `reuse` allows the copy read before.
    fn pull(&mut self, typed: &str, reuse: bool) -> Result<usize, String> {
        let named = inbox::reference(typed.trim()).ok_or(HOW_TO_NAME)?;
        if reuse {
            let held = self.read.iter().rposition(|(account, pull)| {
                self.sources
                    .get(*account)
                    .is_some_and(|source| is_it(pull, &source.host, &named))
            });
            if let Some(at) = held {
                return Ok(at);
            }
        }
        let (account, pull) = inbox::load_named(self.sources()?, &named)
            .map_err(|error| error.to_string())?;
        self.read.retain(|(held, old)| {
            *held != account || old.reference() != pull.reference()
        });
        if self.read.len() >= KEPT {
            self.read.remove(0);
        }
        self.read.push((account, pull));
        Ok(self.read.len() - 1)
    }

    fn review(&mut self, arguments: &Value) -> Result<String, String> {
        let file = arguments.get("file").and_then(Value::as_str);
        let at = self.pull(text(arguments, "pull_request")?, false)?;
        let (_, pull) = self.read.get(at).ok_or("read it again")?;
        render::pull(pull, file)
    }

    fn draft(&mut self, arguments: &Value) -> Result<String, String> {
        let path = text(arguments, "path")?;
        let body = text(arguments, "comment")?;
        let line = arguments
            .get("line")
            .and_then(Value::as_u64)
            .filter(|line| *line > 0)
            .ok_or("`line` is needed, a number from review_read")?;
        let side = arguments
            .get("side")
            .and_then(Value::as_str)
            .unwrap_or("new");
        let old = match side {
            "new" => false,
            "old" => true,
            _ => return Err("`side` is `new` or `old`".to_owned()),
        };
        let at = self.pull(text(arguments, "pull_request")?, true)?;
        let (account, pull) = self.read.get(at).ok_or("read it again")?;
        let source = self.sources.get(*account).ok_or("read it again")?;
        let anchor = anchors(pull, path)
            .into_iter()
            .find(|anchor| anchor.line == line && anchor.old_side == old)
            .ok_or_else(|| {
                format!(
                    "Line {line} ({side}) of {path} is not part of the change. \
                     Comments go on lines that review_read shows."
                )
            })?;
        let drafts = self
            .drafts
            .as_ref()
            .ok_or("there is no user folder to keep drafts in on this computer")?;
        let reference = pull.reference();
        let waiting =
            drafts.add(&source.host, &reference, &self.client, &anchor, body)?;
        Ok(format!(
            "Drafted on {path}:{line} of {reference}. Nothing was posted: it waits in \
             `automexia review` until the person sends or deletes it. {waiting} \
             drafted on this pull request."
        ))
    }

    fn save(&mut self, arguments: &Value) -> Result<String, String> {
        let title = text(arguments, "title")?.trim();
        let app = match arguments.get("app").and_then(Value::as_str) {
            Some("chatgpt") => App::ChatGpt,
            Some("claude") => App::Claude,
            Some("gemini") => App::Gemini,
            _ => App::Other,
        };
        let given = arguments
            .get("messages")
            .and_then(Value::as_array)
            .filter(|messages| !messages.is_empty())
            .ok_or("`messages` is needed")?;
        if given.len() > MAX_MESSAGES {
            return Err(format!("a chat holds at most {MAX_MESSAGES} messages"));
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
            .unwrap_or_default();
        let mut messages = Vec::with_capacity(given.len());
        for message in given {
            let speaker = match message.get("from").and_then(Value::as_str) {
                Some("user") => Speaker::You,
                Some("assistant") => Speaker::Assistant,
                _ => return Err("`from` is `user` or `assistant`".to_owned()),
            };
            let said = message
                .get("text")
                .and_then(Value::as_str)
                .ok_or("each message needs its `text`")?;
            messages.extend(Message::new(speaker, said, Some(now)));
        }
        if messages.is_empty() {
            return Err("the messages are empty".to_owned());
        }
        let kept = messages.len();
        let identity = format!("saved by an app: {}", title.to_lowercase());
        let chat = Chat::new(app, &identity, title, messages);
        let name = chat.id();
        let (folder, files) = self
            .chats
            .clone()
            .ok_or("there is no user folder to keep chats in on this computer")?;
        let mut store = Store::open(folder, files)?;
        store.save(chat, now)?;
        store.flush()?;
        Ok(format!(
            "Saved with {kept} messages. The person reads it with `automexia chat \
             show {}`.",
            name.get(..8).unwrap_or(&name)
        ))
    }
}
