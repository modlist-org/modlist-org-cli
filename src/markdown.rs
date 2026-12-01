//! Descriptions and changelogs are Markdown; show the common parts on a terminal.

use crate::style::{Tone, accent, bold, clean, muted, tone};

pub fn render(source: &str) -> String {
    let mut out = String::new();
    let mut in_code = false;
    let mut blank = true;
    for line in clean(source).lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push_str(&format!("    {}\n", muted(line)));
            blank = false;
            continue;
        }
        if trimmed.is_empty() {
            if !blank {
                out.push('\n');
            }
            blank = true;
            continue;
        }
        // Markup and badges say nothing here; a line of only those goes away
        let line = without_tags(line);
        let shown = block(&line, line.trim());
        if anstream::adapter::strip_str(&shown).to_string().trim().is_empty() {
            continue;
        }
        blank = false;
        out.push_str(&shown);
        out.push('\n');
    }
    out.truncate(out.trim_end().len());
    out
}

fn block(line: &str, trimmed: &str) -> String {
    let indent = " ".repeat(line.len() - line.trim_start().len());
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
        return bold(&plain(trimmed[hashes..].trim().trim_end_matches('#').trim()));
    }
    if trimmed.len() >= 3 && ['-', '*', '_'].iter().any(|r| trimmed.chars().all(|c| c == *r)) {
        return tone(Tone::Rule, "───");
    }
    if let Some(quote) = trimmed.strip_prefix('>') {
        let quote = quote.trim();
        // GitHub alerts: > [!NOTE]
        let alert = quote.strip_prefix("[!").and_then(|rest| rest.strip_suffix(']'));
        let body = alert.map_or_else(|| inline(quote), bold);
        return format!("{indent}{} {body}", tone(Tone::Rule, "│"));
    }
    for marker in ["- ", "* ", "+ "] {
        if let Some(item) = trimmed.strip_prefix(marker) {
            return format!("{indent}{} {}", accent("•"), inline(item));
        }
    }
    format!("{indent}{}", inline(trimmed))
}

const TAGS: [&str; 34] = [
    "a",
    "b",
    "blockquote",
    "br",
    "center",
    "code",
    "details",
    "div",
    "em",
    "font",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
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
    "u",
    "ul",
];

/// Drop the HTML tags Markdown files carry; any other `<…>` is the author's text.
fn without_tags(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let name: String = rest[1..].trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect();
        let is_tag = TAGS.contains(&name.to_ascii_lowercase().as_str());
        let end = match () {
            () if rest.starts_with("<!--") => rest.find("-->").map(|end| end + 3),
            () if is_tag => rest.find('>').map(|end| end + 1),
            () => None,
        };
        match end {
            Some(end) => rest = &rest[end..],
            None => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn plain(text: &str) -> String {
    text.replace("**", "").replace('`', "")
}

fn inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['*', '`', '[', '!']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (painted, used) = span(rest).unwrap_or_else(|| {
            let first = rest.chars().next().map_or(0, char::len_utf8);
            (rest[..first].to_string(), first)
        });
        out.push_str(&painted);
        rest = &rest[used..];
    }
    out.push_str(rest);
    out
}

/// A span at the start of `text`, painted, and how many bytes it took.
fn span(text: &str) -> Option<(String, usize)> {
    if let Some(body) = text.strip_prefix("**") {
        let end = body.find("**").filter(|end| *end > 0)?;
        return Some((bold(&plain(&body[..end])), end + 4));
    }
    if let Some(body) = text.strip_prefix('`') {
        let end = body.find('`').filter(|end| *end > 0)?;
        return Some((accent(&body[..end]), end + 2));
    }
    if let Some(image) = text.strip_prefix('!') {
        let (alt, _, used) = link(image)?;
        return Some((muted(&plain(alt)), used + 1));
    }
    if let Some(badge) = text.strip_prefix("[!") {
        // An image that is a link: [![alt](image)](target)
        if let Some((_, _, used)) = link(badge) {
            let target = badge[used..].strip_prefix("](")?;
            return Some((String::new(), 2 + used + 2 + target.find(')')? + 1));
        }
    }
    let (label, url, used) = link(text)?;
    let label = plain(label);
    let shown =
        if label.is_empty() || label == url { accent(url) } else { format!("{label} {}", muted(&format!("({url})"))) };
    Some((shown, used))
}

/// `[label](url)` at the start of `text`, and how many bytes it took.
fn link(text: &str) -> Option<(&str, &str, usize)> {
    let body = text.strip_prefix('[')?;
    let close = body.find("](")?;
    let target = &body[close + 2..];
    let end = target.find(')')?;
    Some((&body[..close], &target[..end], text.len() - target.len() + end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(source: &str) -> String {
        anstream::adapter::strip_str(&render(source)).to_string()
    }

    #[test]
    fn common_blocks() {
        assert_eq!(text("# Title\n\n\n- one\n  - two\n\n```\nlet x;\n```\n"), "Title\n\n• one\n  • two\n\n    let x;");
        assert_eq!(text("> quote"), "│ quote");
        assert_eq!(text("---"), "───");
    }

    #[test]
    fn spans() {
        assert_eq!(text("a **b** `c` [d](https://e) ![f](https://g)"), "a b c d (https://e) f");
        assert_eq!(text("[**a**](https://b) [https://c](https://c)"), "a (https://b) https://c");
        assert_eq!(text("2 * 3 ** [x] ! `"), "2 * 3 ** [x] ! `");
        assert_eq!(text("한글 **굵게** 끝"), "한글 굵게 끝");
    }

    #[test]
    fn markup_and_badges_are_dropped() {
        let source =
            "<div align=\"center\">\n[![L](https://i)](https://t)\n[![D](https://i)](https://t)\n</div>\n\nA<br/>b";
        assert_eq!(text(source), "Ab");
        assert_eq!(text("a < b, List<int>, <!-- c -->d"), "a < b, List<int>, d");
        assert_eq!(text("> [!NOTE]\n> x"), "│ NOTE\n│ x");
        assert_eq!(text("```\n<div>\n```"), "    <div>");
    }

    #[test]
    fn escapes_in_the_source_are_dropped() {
        assert!(!text("a\u{1b}]0;title\u{7}b").contains('\u{1b}'));
    }
}
