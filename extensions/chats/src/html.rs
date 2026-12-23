//! Turning the web markup of a Gemini reply into plain text that keeps its
//! paragraphs, lists, code blocks and links.
//!
//! This is not a browser. Tags it does not know are dropped and their text is
//! kept, and nothing in the markup is run or fetched.

/// Longest tag that is read as a tag. Longer is text with a `<` in it.
const MAX_TAG_BYTES: usize = 4096;

/// Markup as text.
pub fn text(html: &str) -> String {
    let mut reader = Reader::default();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        let (before, tail) = rest.split_at(open);
        reader.words(before);
        match tag_end(tail) {
            Some(end) => {
                reader.tag(tail.get(1..end).unwrap_or_default());
                rest = tail.get(end + 1..).unwrap_or_default();
            }
            None => {
                reader.words("<");
                rest = tail.get(1..).unwrap_or_default();
            }
        }
    }
    reader.words(rest);
    reader.finish()
}

/// Where the tag starting at `tail` closes, when it is a tag.
fn tag_end(tail: &str) -> Option<usize> {
    let second = tail.chars().nth(1)?;
    if !(second.is_ascii_alphabetic() || second == '/' || second == '!') {
        return None;
    }
    tail.bytes()
        .take(MAX_TAG_BYTES)
        .position(|byte| byte == b'>')
}

#[derive(Default)]
struct Reader {
    out: String,
    /// Inside `<pre>`, where spaces and line breaks are kept.
    preformatted: bool,
    /// Inside `<script>` or `<style>`, whose text is not for reading.
    hidden: bool,
    /// The link being read: where it goes and where its text started.
    link: Option<(String, usize)>,
}

impl Reader {
    fn words(&mut self, raw: &str) {
        if self.hidden || raw.is_empty() {
            return;
        }
        let decoded = decode(raw);
        if self.preformatted {
            self.out.push_str(&decoded);
            return;
        }
        for character in decoded.chars() {
            if character.is_whitespace() && character != '\u{a0}' {
                if !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
                    self.out.push(' ');
                }
            } else {
                self.out.push(character);
            }
        }
    }

    /// End the current line, leaving `blank` empty lines after it.
    fn line_break(&mut self, blank: usize) {
        if self.out.is_empty() {
            return;
        }
        let trimmed = self.out.trim_end_matches(' ').len();
        self.out.truncate(trimmed);
        let have = self.out.len() - self.out.trim_end_matches('\n').len();
        for _ in have..=blank {
            self.out.push('\n');
        }
    }

    fn tag(&mut self, inside: &str) {
        let closing = inside.starts_with('/');
        let name: String = inside
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        match name.as_str() {
            "script" | "style" => self.hidden = !closing,
            _ if self.hidden => {}
            "br" => self.out.push('\n'),
            "p" | "div" | "ul" | "ol" | "table" | "blockquote" | "h1" | "h2" | "h3"
            | "h4" | "h5" | "h6" => self.line_break(1),
            "tr" => self.line_break(0),
            "td" | "th" if closing => self.words("  "),
            "li" if !closing => {
                self.line_break(0);
                self.out.push_str("- ");
            }
            "pre" => {
                self.line_break(if closing { 0 } else { 1 });
                self.out.push_str("```\n");
                self.preformatted = !closing;
            }
            "code" if !self.preformatted => self.out.push('`'),
            "a" if closing => self.close_link(),
            "a" => {
                self.link = attribute(inside, "href")
                    .map(|target| (decode(&target), self.out.len()));
            }
            _ => {}
        }
    }

    fn close_link(&mut self) {
        let Some((target, start)) = self.link.take() else {
            return;
        };
        let shown = self.out.get(start..).unwrap_or_default().trim();
        if !target.is_empty() && !target.starts_with('#') && shown != target {
            self.out.push_str(&format!(" ({target})"));
        }
    }

    fn finish(self) -> String {
        self.out.trim().to_owned()
    }
}

/// The quoted value of `name` in a tag.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find(&format!(" {name}="))? + name.len() + 2;
    let value = tag.get(at..)?;
    let quote = value.chars().next()?;
    if quote != '"' && quote != '\'' {
        return value.split_whitespace().next().map(str::to_owned);
    }
    let value = value.get(1..)?;
    value
        .find(quote)
        .and_then(|end| value.get(..end))
        .map(str::to_owned)
}

/// Replace `&amp;` and its kind. What is not recognised stays as written.
fn decode(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        let (before, tail) = rest.split_at(start);
        decoded.push_str(before);
        let entity = tail
            .bytes()
            .take(12)
            .position(|byte| byte == b';')
            .and_then(|end| Some((named(tail.get(1..end)?)?, end)));
        match entity {
            Some((character, end)) => {
                decoded.push(character);
                rest = tail.get(end + 1..).unwrap_or_default();
            }
            None => {
                decoded.push('&');
                rest = tail.get(1..).unwrap_or_default();
            }
        }
    }
    decoded.push_str(rest);
    decoded
}

fn named(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_lists_code_and_links_survive() {
        let html = "<p>Use <code>cargo test</code>:</p>\n<ul>\n <li>one &amp; two</li>\
                    <li>see <a href=\"https://example.com/a?b=1&amp;c=2\">the guide</a></li>\
                    </ul><pre><code>fn main() {\n    run();\n}\n</code></pre>\
                    <script>alert(1)</script><p>Done&#33;</p>";
        assert_eq!(
            text(html),
            "Use `cargo test`:\n\n- one & two\n- see the guide \
             (https://example.com/a?b=1&c=2)\n\n```\nfn main() {\n    run();\n}\n```\n\
             \nDone!"
        );
    }

    #[test]
    fn a_less_than_sign_and_unknown_entities_stay_text() {
        assert_eq!(
            text("if a < b && b &unknown; <"),
            "if a < b && b &unknown; <"
        );
        assert_eq!(text("<not closed"), "<not closed");
        assert_eq!(text("<a href='x'>x</a>"), "x");
    }
}
