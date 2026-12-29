//! What an AI app sends, and what comes back.

use std::path::Path;

use automexia_chats::store::Store;
use automexia_review::suggest::Suggestions;
use proptest::prelude::*;
use serde_json::{json, Value};

use crate::fixtures::{self, Asked, CHAT_FILES, DRAFT_FILES, ON};
use crate::protocol::{answer, serve, EARLIER, MAX_LINE, MODERN};
use crate::tools::{Connector, Switches};

fn ask(connector: &mut Connector, message: &Value) -> Value {
    let line = serde_json::to_vec(message).expect("a line");
    answer(&line, connector).expect("an answer")
}

fn request(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

/// Call a tool: what it said, and whether it failed.
fn call(connector: &mut Connector, name: &str, arguments: Value) -> (String, bool) {
    let params = json!({ "name": name, "arguments": arguments });
    let reply = ask(connector, &request("tools/call", params));
    let result = &reply["result"];
    let text = result["content"][0]["text"]
        .as_str()
        .expect("text")
        .to_owned();
    (text, result["isError"].as_bool().expect("a flag"))
}

fn new(folder: &Path) -> (Connector, Asked) {
    fixtures::connector(folder, ON)
}

fn asked(asked: &Asked) -> Vec<String> {
    asked.lock().expect("a list").clone()
}

fn drafted(folder: &Path) -> Vec<(u64, bool, String, String)> {
    Suggestions::new(folder.join("drafts"), DRAFT_FILES)
        .list("github.com", "acme/web#41")
        .expect("listed")
        .into_iter()
        .map(|one| (one.line, one.old_side, one.by, one.body))
        .collect()
}

#[test]
fn an_app_that_initializes_gets_its_version_or_the_newest_known() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut connector, _) = new(folder.path());
    for (asked, agreed) in [
        ("2025-06-18", "2025-06-18"),
        ("2024-11-05", "2024-11-05"),
        ("1999-01-01", EARLIER[0]),
    ] {
        let params = json!({
            "protocolVersion": asked,
            "capabilities": {},
            "clientInfo": { "name": "an-app", "version": "1" },
        });
        let reply = ask(&mut connector, &request("initialize", params));
        assert_eq!(reply["id"], 1);
        assert_eq!(reply["result"]["protocolVersion"], agreed);
        assert_eq!(reply["result"]["serverInfo"]["name"], "automexia");
        assert!(reply["result"]["capabilities"]["tools"].is_object());
    }
    let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let line = serde_json::to_vec(&note).expect("a line");
    assert_eq!(answer(&line, &mut connector), None);
    let reply = ask(&mut connector, &request("ping", json!({})));
    assert!(reply["result"].is_object());
}

#[test]
fn an_app_without_a_session_discovers_and_lists_the_tools() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut connector, _) = new(folder.path());
    let meta = json!({
        "_meta": { "io.modelcontextprotocol/protocolVersion": MODERN },
    });
    let found = ask(&mut connector, &request("server/discover", meta.clone()));
    let result = &found["result"];
    assert_eq!(result["supportedVersions"], json!([MODERN]));
    assert_eq!(result["resultType"], "complete");
    assert_eq!(result["cacheScope"], "private");
    assert!(result["ttlMs"].is_u64());
    assert_eq!(
        result["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "automexia"
    );
    let listed = ask(&mut connector, &request("tools/list", meta));
    let names: Vec<_> = listed["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().expect("a name"))
        .collect();
    // Nothing that posts, approves, merges or runs anything.
    assert_eq!(
        names,
        [
            "reviews_waiting",
            "review_read",
            "review_draft_comment",
            "chat_save"
        ]
    );
    let ahead = json!({
        "_meta": { "io.modelcontextprotocol/protocolVersion": "2099-01-01" },
    });
    let refused = ask(&mut connector, &request("tools/list", ahead));
    assert_eq!(refused["error"]["code"], -32022);
    assert_eq!(refused["error"]["data"]["supported"], json!([MODERN]));
}

#[test]
fn what_cannot_be_answered_is_refused_with_its_code() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut connector, _) = new(folder.path());
    let code = |connector: &mut Connector, line: &[u8]| {
        answer(line, connector).expect("an answer")["error"]["code"].clone()
    };
    assert_eq!(code(&mut connector, b"{not json"), -32700);
    assert_eq!(code(&mut connector, b"[1,2]"), -32600);
    assert_eq!(
        code(
            &mut connector,
            br#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#
        ),
        -32600
    );
    assert_eq!(
        code(
            &mut connector,
            br#"{"jsonrpc":"2.0","id":1,"method":"resources/list"}"#
        ),
        -32601
    );
    let unknown = request("tools/call", json!({ "name": "review_merge" }));
    assert_eq!(ask(&mut connector, &unknown)["error"]["code"], -32602);
    // An answer to a question never asked is left alone.
    assert_eq!(
        answer(br#"{"jsonrpc":"2.0","id":9,"result":{}}"#, &mut connector),
        None
    );
}

#[test]
fn one_line_gets_one_line_and_a_huge_one_is_passed_over() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut connector, _) = new(folder.path());
    let ping = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    let mut input = ping.to_vec();
    input.extend_from_slice(b"\n\n");
    input.extend(std::iter::repeat_n(b'a', MAX_LINE as usize + 10));
    input.push(b'\n');
    input.extend_from_slice(ping);
    let mut output = Vec::new();
    serve(&mut input.as_slice(), &mut output, &mut connector).expect("served");
    let replies: Vec<Value> = String::from_utf8(output)
        .expect("text")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a reply"))
        .collect();
    assert_eq!(replies.len(), 3);
    assert!(replies[0]["result"].is_object());
    assert_eq!(replies[1]["error"]["message"], "the message is too long");
    assert!(replies[2]["result"].is_object());
}

#[test]
fn reviews_are_listed_and_read_and_nothing_is_changed() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut connector, service) = new(folder.path());
    let (list, failed) = call(&mut connector, "reviews_waiting", json!({}));
    assert!(!failed, "{list}");
    for part in ["written by other people", "acme/web#41  Fix token refresh"] {
        assert!(list.contains(part), "{part}\n{list}");
    }
    let search = json!({ "search": "repo:acme/web nothing" });
    let (none, _) = call(&mut connector, "reviews_waiting", search);
    assert_eq!(none, "No pull request matches.");

    let named = json!({ "pull_request": "https://github.com/acme/web/pull/41" });
    let (read, failed) = call(&mut connector, "review_read", named);
    assert!(!failed, "{read}");
    for part in [
        "written by other people",
        "acme/web#41 on GitHub: Fix token refresh",
        "- lint: failed",
        "Stops the random logouts.",
        "- sam: Looks close.",
        "=== src/token.rs (+1 -1)",
        "    30 new  fn refresh() {",
        "    31 old -    fetch()",
        "    31 new +    fetch()?",
        "- sam on 31 new: What if fetch fails?",
    ] {
        assert!(read.contains(part), "{part}\n{read}");
    }
    let only = json!({ "pull_request": "acme/web#41", "file": "other.rs" });
    let (why, failed) = call(&mut connector, "review_read", only);
    assert!(failed && why.contains("not a file"), "{why}");
    let gone = json!({ "pull_request": "acme/web#1" });
    assert!(call(&mut connector, "review_read", gone).1);
    let unnamed = json!({ "pull_request": "the token one" });
    let (why, _) = call(&mut connector, "review_read", unnamed);
    assert!(why.contains("acme/web#41"), "{why}");
    assert!(
        !asked(&service).iter().any(|one| one.starts_with("change")),
        "{:?}",
        asked(&service)
    );
}

#[test]
fn a_comment_is_only_drafted_and_only_on_a_line_of_the_change() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut connector, service) = new(folder.path());
    let params = json!({
        "protocolVersion": "2025-11-25",
        "clientInfo": { "name": "an-app", "title": "An App" },
    });
    ask(&mut connector, &request("initialize", params));
    let on = |line: u64, side: &str, comment: &str| {
        json!({
            "pull_request": "acme/web#41",
            "path": "src/token.rs",
            "line": line,
            "side": side,
            "comment": comment,
        })
    };
    let named = json!({ "pull_request": "acme/web#41" });
    call(&mut connector, "review_read", named);
    let (said, failed) = call(
        &mut connector,
        "review_draft_comment",
        on(31, "new", "Handle the error."),
    );
    assert!(!failed, "{said}");
    assert!(said.contains("Nothing was posted"), "{said}");
    let (_, failed) = call(
        &mut connector,
        "review_draft_comment",
        on(31, "old", "This hid errors."),
    );
    assert!(!failed);
    assert_eq!(
        drafted(folder.path()),
        [
            (
                31,
                false,
                "An App".to_owned(),
                "Handle the error.".to_owned()
            ),
            (31, true, "An App".to_owned(), "This hid errors.".to_owned()),
        ]
    );
    for (line, side) in [(99, "new"), (30, "old"), (31, "both")] {
        let (why, failed) =
            call(&mut connector, "review_draft_comment", on(line, side, "x"));
        assert!(failed, "{why}");
    }
    assert_eq!(drafted(folder.path()).len(), 2);
    // The comment went on what the app had read, so it was read once.
    assert_eq!(asked(&service), ["load acme/web#41"]);
}

#[test]
fn a_chat_is_saved_and_saving_it_again_replaces_it() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut connector, _) = new(folder.path());
    let chat = |last: &str| {
        json!({
            "title": "Release plan",
            "app": "claude",
            "messages": [
                { "from": "user", "text": "When do we ship?" },
                { "from": "assistant", "text": last },
            ],
        })
    };
    for last in ["On Friday.", "On Monday."] {
        let (said, failed) = call(&mut connector, "chat_save", chat(last));
        assert!(!failed, "{said}");
        assert!(said.starts_with("Saved with 2 messages."), "{said}");
    }
    let store = Store::open(folder.path().join("chats"), CHAT_FILES).expect("a store");
    let saved = store.list();
    assert_eq!(saved.len(), 1);
    let held = store.load(&saved[0].id).expect("a chat");
    assert_eq!(held.title, "Release plan");
    assert_eq!(held.messages[1].text, "On Monday.");
    for broken in [
        json!({ "title": "t" }),
        json!({ "title": "t", "messages": [] }),
        json!({ "title": "t", "messages": [{ "from": "system", "text": "x" }] }),
        json!({ "title": " ", "messages": [{ "from": "user", "text": "x" }] }),
        json!({ "title": "t", "messages": [{ "from": "user", "text": "  " }] }),
    ] {
        assert!(call(&mut connector, "chat_save", broken).1);
    }
}

#[test]
fn what_is_switched_off_says_so_and_reaches_nothing() {
    let folder = tempfile::tempdir().expect("a folder");
    let off = |switches: Switches, name: &str| {
        let (mut connector, service) = fixtures::connector(folder.path(), switches);
        let (why, failed) = call(&mut connector, name, json!({}));
        assert!(failed);
        assert!(asked(&service).is_empty());
        why
    };
    let all_off = Switches {
        connector: || false,
        ..ON
    };
    assert!(off(all_off, "reviews_waiting").contains("connector is turned off"));
    let no_reviews = Switches {
        reviews: || false,
        ..ON
    };
    assert!(off(no_reviews, "reviews_waiting").starts_with("Reviews is turned off"));
    let no_chats = Switches {
        chats: || false,
        ..ON
    };
    assert!(off(no_chats, "chat_save").starts_with("Chats is turned off"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn any_bytes_get_no_more_than_one_line_back(line in prop::collection::vec(any::<u8>(), 0..200)) {
        let folder = std::env::temp_dir().join("automexia-connector-never-written");
        let (mut connector, _) = fixtures::connector(&folder, ON);
        if let Some(reply) = answer(&line, &mut connector) {
            prop_assert!(!reply.to_string().contains('\n'));
            prop_assert_eq!(&reply["jsonrpc"], "2.0");
        }
    }
}
