//! Making text someone wrote for a web page readable in a terminal.
//!
//! GitHub renders a description, so it often holds HTML and comments that
//! are not meant to be read. Those are taken out. Code, in fences or
//! backticks, is left as written, and so is anything that is not a known
//! tag, such as `Vec<String>`.

/// The tags that are taken out, and the only ones.
const TAGS: &[&str] = &[
    "a",
    "b",
    "blockquote",
    "br",
    "code",
    "dd",
    "del",
    "details",
    "div",
    "dl",
    "dt",
    "em",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "ol",
    "p",
    "picture",
    "pre",
    "source",
    "span",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "th",
    "thead",
    "tr",
    "ul",
    "video",
];

const ENTITIES: &[(&str, char)] = &[
    ("&amp;", '&'),
    ("&lt;", '<'),
    ("&gt;", '>'),
    ("&quot;", '"'),
    ("&#39;", '\''),
    ("&nbsp;", ' '),
];

/// How far a tag's closing `>` is looked for, so that a line full of `<`
/// costs no more than its length.
const LONGEST_TAG: usize = 2048;

/// `text` as it should be read, never longer than it was.
pub fn readable(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut fenced = false;
    let mut hidden = false;
    for raw in text.lines() {
        let start = raw.trim_start();
        let fence = !hidden && (start.starts_with("```") || start.starts_with("~~~"));
        if fence || fenced {
            fenced ^= fence;
            lines.push(raw.to_owned());
            continue;
        }
        let line = strip(raw, &mut hidden);
        // What is left of a line of tags would only be a second blank one.
        let blank = line.trim().is_empty();
        if !blank || lines.last().is_some_and(|last| !last.trim().is_empty()) {
            lines.push(line);
        }
    }
    lines.join("\n").trim().to_owned()
}

/// One line outside a code fence. `hidden` is whether a comment is open.
fn strip(raw: &str, hidden: &mut bool) -> String {
    let mut line = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(next) = rest.chars().next() {
        if *hidden {
            let Some(end) = rest.find("-->") else { break };
            rest = &rest[end + 3..];
            *hidden = false;
        } else if let Some(after) = rest.strip_prefix("<!--") {
            rest = after;
            *hidden = true;
        } else if next == '`' {
            // A code span runs to the same number of backticks.
            let ticks = rest.len() - rest.trim_start_matches('`').len();
            let end = rest[ticks..]
                .find(&rest[..ticks])
                .map_or(ticks, |at| at + 2 * ticks);
            line.push_str(&rest[..end]);
            rest = &rest[end..];
        } else if let Some((length, stands_for)) = tag(rest) {
            line.push_str(stands_for);
            rest = &rest[length..];
        } else if let Some((entity, stands_for)) =
            ENTITIES.iter().find(|(entity, _)| rest.starts_with(entity))
        {
            line.push(*stands_for);
            rest = &rest[entity.len()..];
        } else {
            line.push(next);
            rest = &rest[next.len_utf8()..];
        }
    }
    line
}

/// The length of the tag `text` starts with, and what stands for it.
fn tag(text: &str) -> Option<(usize, &'static str)> {
    let inside = text.strip_prefix('<')?;
    let named = inside.strip_prefix('/').unwrap_or(inside);
    let closing = named.len() < inside.len();
    let length = named
        .find(|character: char| !character.is_ascii_alphanumeric())
        .unwrap_or(named.len());
    let (name, after) = named.split_at(length);
    if !after.starts_with(['>', ' ', '/'])
        || !TAGS.iter().any(|known| name.eq_ignore_ascii_case(known))
    {
        return None;
    }
    let end = text
        .bytes()
        .take(LONGEST_TAG)
        .position(|byte| byte == b'>')?;
    let item = !closing && name.eq_ignore_ascii_case("li");
    Some((end + 1, if item { "- " } else { "" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_written_for_the_web_reads_as_text() {
        let written = "<!-- template\nhint -->\nBumps a group.\n\n<details>\n\
                       <summary>Release notes</summary>\n<p><em>From <a \
                       href=\"https://example.test\">the releases</a>.</em></p>\n\
                       <ul>\n<li>Fix &quot;it&quot; &amp; more</li>\n</ul>\n\
                       </details>";
        assert_eq!(
            readable(written),
            "Bumps a group.\n\nRelease notes\nFrom the releases.\n\n\
             - Fix \"it\" & more"
        );
    }

    #[test]
    fn code_and_things_that_only_look_like_tags_are_kept() {
        for kept in [
            "Use `<div>` here",
            "Returns Vec<String> when a < b > c",
            "```html\n<p>&amp;</p>\n\n\n<!-- kept -->\n```",
            "An unfinished <a and a lone ` tick",
        ] {
            assert_eq!(readable(kept), kept);
        }
        // Decoded once, so what was written as text stays text.
        assert_eq!(readable("&lt;b&gt; &amp;lt;"), "<b> &lt;");
    }
}
